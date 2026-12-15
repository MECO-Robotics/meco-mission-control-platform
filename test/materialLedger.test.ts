import assert from "node:assert/strict";
import { test } from "node:test";
import { planCuts } from "../src/domain/linearStock";
import { createWorkflowAuthHeaders, withWorkflowAuthApp } from "./helpers/workflowAuth";
import { restoreMaterialBalances } from "../src/domain/materialLedger";
import type { Material, MaterialTransaction } from "../src/domain/types";

test("material inventory rejects direct edits and reconciles signed counts against current ledger movements", async () => {
  // Tightest-fit alone strands the final two-unit piece in this job.
  const bars = ["left", "right"].map(id => ({ id, mark: id, length: 10 }));
  const smallJob = [6, 5, 3, 2, 2, 2].map((length, index) => ({ label: String(index), length, quantity: 1 }));
  const cut = planCuts(bars, { job: "Chassis spacers", kerf: 0, parts: smallJob });
  assert.equal(cut.unplaced.length, 0);
  assert.deepEqual(cut.allocation.map(row => row.predicted), [0, 0]);
  assert.equal(planCuts(bars, { job: "Crossrail", kerf: 0.1, parts: [{ label: "rail", length: 12, quantity: 1 }] }).unplaced.length, 1);

  const constrained = planCuts([{ ...bars[0], length: 6 }, bars[1]], { job: "Intake rails", kerf: 1,
    parts: [5, 4].map(length => ({ label: "rail", length, quantity: 1 })) }, 10);
  assert.deepEqual(constrained.allocation.map(row => [row.piece.id, row.predicted]), [["right", 0]]);

  await withWorkflowAuthApp(async ({ app, resetLimits }) => {
    const student = await createWorkflowAuthHeaders("student");
    const mentor = await createWorkflowAuthHeaders("mentor");
    const bootstrap = await app.inject({ headers: student, method: "GET", url: "/api/bootstrap" });
    assert.equal(bootstrap.statusCode, 200, bootstrap.body);
    const material: Material = bootstrap.json().materials.find((item: { onHandQuantity: number | null }) => item.onHandQuantity !== null && item.onHandQuantity > 2);
    assert.ok(material);
    const initialQuantity = material.onHandQuantity as number;
    const initialTransactionCount = bootstrap.json().materialTransactions.filter((item: { materialId: string }) => item.materialId === material.id).length;

    const receipt = await app.inject({ headers: student,
      method: "POST", url: `/api/materials/${material.id}/transactions`,
      payload: { operationId: "ledger-route-receipt", movementType: "receipt", quantity: 5, reason: "Restocked" },
    });
    assert.equal(receipt.statusCode, 201, receipt.body);
    assert.equal(receipt.json().item.onHandQuantity, initialQuantity + 5);
    assert.equal(receipt.json().transaction.actorMemberId, "ava");

    resetLimits();
    const forgedActor = await app.inject({ headers: student,
      method: "POST", url: `/api/materials/${material.id}/transactions`,
      payload: { operationId: "ledger-route-forged-actor", movementType: "receipt", quantity: 1, reason: "Spoof attempt", actorMemberId: "member-forged" },
    });
    assert.equal(forgedActor.statusCode, 400);

    resetLimits();
    const insufficient = await app.inject({ headers: student,
      method: "POST", url: `/api/materials/${material.id}/transactions`,
      payload: { operationId: "ledger-route-too-much", movementType: "consumption", quantity: initialQuantity + 6, reason: "Rejected consumption" },
    });
    assert.equal(insufficient.statusCode, 409);

    resetLimits();
    const consumption = await app.inject({ headers: student,
      method: "POST", url: `/api/materials/${material.id}/transactions`,
      payload: { operationId: "ledger-route-consumption", movementType: "consumption", quantity: 2, reason: "Build use" },
    });
    assert.equal(consumption.statusCode, 201, consumption.body);
    assert.equal(consumption.json().item.onHandQuantity, initialQuantity + 3);

    resetLimits();
    const reclassify = await app.inject({ headers: student, method: "PATCH", url: `/api/materials/${material.id}`, payload: { category: "tool" } });
    assert.equal(reclassify.statusCode, 200, reclassify.body);
    const replay = await app.inject({ headers: student,
      method: "POST", url: `/api/materials/${material.id}/transactions`,
      payload: { operationId: "ledger-route-consumption", movementType: "consumption", quantity: 2, reason: "Build use" },
    });
    assert.equal(replay.statusCode, 200, replay.body);
    assert.equal(replay.json().replayed, true);
    const newConsumption = await app.inject({ headers: student, method: "POST", url: `/api/materials/${material.id}/transactions`,
      payload: { operationId: "new-tool-consumption", movementType: "consumption", quantity: 2, reason: "Build use" } });
    assert.equal(newConsumption.statusCode, 400);

    resetLimits();
    const directEdit = await app.inject({ headers: student, method: "PATCH", url: `/api/materials/${material.id}`, payload: { onHandQuantity: 99 } });
    assert.equal(directEdit.statusCode, 400);

    resetLimits();
    const history = await app.inject({ headers: student, method: "GET", url: `/api/materials/${material.id}/transactions` });
    assert.equal(history.statusCode, 200, history.body);
    assert.equal(history.json().items.length, initialTransactionCount + 2);
    const latest = await app.inject({ headers: student, method: "GET", url: "/api/bootstrap" });
    assert.equal(latest.json().materials.find((item: { id: string }) => item.id === material.id).onHandQuantity, initialQuantity + 3);

    const issue = { operationId: "issue-pit-tool", materialId: material.id, team: 157, quantity: 2, disposition: "loan", due: null };
    const issueTool = () => app.inject({ headers: student, method: "POST", url: "/api/pit-loans", payload: issue });
    const issued = await issueTool();
    assert.equal(issued.statusCode, 200, issued.body);
    assert.deepEqual((await issueTool()).json(), issued.json());
    const returnTool = (operationId: string, quantity: number) => app.inject({ headers: student,
      method: "POST", url: "/api/pit-loans/issue-pit-tool/returns", payload: { operationId, quantity },
    });
    const partial = await returnTool("partial-tool-return", 1);
    assert.equal(partial.statusCode, 200, partial.body);
    assert.deepEqual((await returnTool("partial-tool-return", 1)).json(), partial.json());
    assert.equal((await returnTool("excess-tool-return", 2)).statusCode, 409);
    const afterReturn = (await app.inject({ headers: student, url: "/api/bootstrap" })).json();
    assert.equal(afterReturn.materials.find((item: { id: string }) => item.id === material.id).onHandQuantity, initialQuantity + 2);

    const url = "/api/materials/" + material.id + "/counts";
    const read = async () => (await app.inject({ method: "GET", url, headers: student })).json();
    const initial = await read();
    assert.equal(initial.canCount, true);
    assert.equal(initial.canApprove, false);
    const first = { previousCountId: initial.previousCountId, previousMovementId: initial.previousMovementId, operationId: "count-bin-a",
      unit: material.unit, location: material.location, countedQuantity: 0 };
    const submit = (body: typeof first & { note?: string }) => app.inject({ method: "POST", url, headers: student, payload: body });
    assert.equal((await submit(first)).json().item.counterId, "ava");
    assert.equal((await submit(first)).json().item.id, first.operationId);
    const receive = await app.inject({ method: "POST", url: "/api/materials/" + material.id + "/transactions", headers: student,
      payload: { movementType: "receipt", quantity: 2, reason: "Delivery while counting", operationId: "count-count-bin-b" } });
    assert.equal(receive.statusCode, 201, receive.body);
    const approve = (id: string, headers = mentor) => app.inject({ method: "POST", url: url + "/" + id + "/approve", headers });
    assert.equal((await approve(first.operationId)).statusCode, 409);
    assert.equal((await submit({ ...first, operationId: "late-observation" })).statusCode, 409);
    const current = await read();
    const recount = { ...first, previousCountId: current.previousCountId, previousMovementId: current.previousMovementId,
      operationId: "count-bin-b", countedQuantity: 2, note: "Two pieces in receiving bin" };
    assert.equal((await submit(recount)).statusCode, 200);
    assert.equal((await approve(recount.operationId, student)).statusCode, 403);
    const approved = await approve(recount.operationId);
    assert.equal(approved.json().item.approval.reviewerId, "jordan", approved.body);
    assert.deepEqual((await approve(recount.operationId)).json(), approved.json());
    const reconciled = await read();
    assert.equal(reconciled.material.onHandQuantity, 2);
    assert.equal(reconciled.history.length, 2);
    const changedUnit = await app.inject({ method: "PATCH", url: "/api/materials/" + material.id, headers: mentor, payload: { unit: "bundle" } });
    assert.equal(changedUnit.statusCode, 409);
    const movements = (await app.inject({ method: "GET", url: "/api/materials/" + material.id + "/transactions", headers: student })).json().items as MaterialTransaction[];
    const absolute = movements.filter(row => row.movementType === "physical-count");
    assert.equal(absolute.length, 1);
    assert.equal(absolute[0].countedQuantity, 2);
    assert.equal(new Set(movements.map(row => row.operationId)).size, movements.length);
    const unknown = { ...absolute[0], movementType: "opening-balance" as const, countedQuantity: undefined, quantityDelta: null };
    const used = { ...unknown, movementType: "consumption" as const, quantityDelta: -1 };
    assert.equal(restoreMaterialBalances([material], [unknown, ...absolute, used])[0].onHandQuantity, 1);
  }, { env: { API_RATE_LIMIT_MAX_REQUESTS: "100" } });
});
