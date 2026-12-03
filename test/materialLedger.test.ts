import assert from "node:assert/strict";
import { test } from "node:test";
import { planCuts } from "../src/domain/linearStock";
import { withIntegrationApp } from "./helpers/appIntegrationHarness";

test("material routes record idempotent stock movements and reject direct balance edits", async () => {
  // Tightest-fit alone strands the final two-unit piece in this job.
  const bars = ["left", "right"].map(id => ({ id, mark: id, length: 10 }));
  const smallJob = [6, 5, 3, 2, 2, 2].map((length, index) => ({ label: String(index), length, quantity: 1 }));
  const cut = planCuts(bars, { job: "Chassis spacers", kerf: 0, parts: smallJob });
  assert.equal(cut.unplaced.length, 0);
  assert.deepEqual(cut.allocation.map(row => row.predicted), [0, 0]);
  assert.equal(planCuts(bars, { job: "Crossrail", kerf: 0.1, parts: [{ label: "rail", length: 12, quantity: 1 }] }).unplaced.length, 1);

  await withIntegrationApp(async ({ app, resetLimits }) => {
    const bootstrap = await app.inject({ method: "GET", url: "/api/bootstrap" });
    assert.equal(bootstrap.statusCode, 200, bootstrap.body);
    const material = bootstrap.json().materials.find((item: { onHandQuantity: number | null }) => item.onHandQuantity !== null && item.onHandQuantity > 2);
    assert.ok(material);
    const initialQuantity = material.onHandQuantity as number;
    const initialTransactionCount = bootstrap.json().materialTransactions.filter((item: { materialId: string }) => item.materialId === material.id).length;

    const receipt = await app.inject({
      method: "POST", url: `/api/materials/${material.id}/transactions`,
      payload: { operationId: "ledger-route-receipt", movementType: "receipt", quantity: 5, reason: "Restocked" },
    });
    assert.equal(receipt.statusCode, 201, receipt.body);
    assert.equal(receipt.json().item.onHandQuantity, initialQuantity + 5);
    assert.equal(receipt.json().transaction.actorMemberId, "ava");

    resetLimits();
    const forgedActor = await app.inject({
      method: "POST", url: `/api/materials/${material.id}/transactions`,
      payload: { operationId: "ledger-route-forged-actor", movementType: "receipt", quantity: 1, reason: "Spoof attempt", actorMemberId: "member-forged" },
    });
    assert.equal(forgedActor.statusCode, 400);

    resetLimits();
    const insufficient = await app.inject({
      method: "POST", url: `/api/materials/${material.id}/transactions`,
      payload: { operationId: "ledger-route-too-much", movementType: "consumption", quantity: initialQuantity + 6, reason: "Rejected consumption" },
    });
    assert.equal(insufficient.statusCode, 409);

    resetLimits();
    const consumption = await app.inject({
      method: "POST", url: `/api/materials/${material.id}/transactions`,
      payload: { operationId: "ledger-route-consumption", movementType: "consumption", quantity: 2, reason: "Build use" },
    });
    assert.equal(consumption.statusCode, 201, consumption.body);
    assert.equal(consumption.json().item.onHandQuantity, initialQuantity + 3);

    resetLimits();
    const reclassify = await app.inject({ method: "PATCH", url: `/api/materials/${material.id}`, payload: { category: "tool" } });
    assert.equal(reclassify.statusCode, 200, reclassify.body);
    const replay = await app.inject({
      method: "POST", url: `/api/materials/${material.id}/transactions`,
      payload: { operationId: "ledger-route-consumption", movementType: "consumption", quantity: 2, reason: "Build use" },
    });
    assert.equal(replay.statusCode, 200, replay.body);
    assert.equal(replay.json().replayed, true);
    const newConsumption = await app.inject({ method: "POST", url: `/api/materials/${material.id}/transactions`,
      payload: { operationId: "new-tool-consumption", movementType: "consumption", quantity: 2, reason: "Build use" } });
    assert.equal(newConsumption.statusCode, 400);

    resetLimits();
    const directEdit = await app.inject({ method: "PATCH", url: `/api/materials/${material.id}`, payload: { onHandQuantity: 99 } });
    assert.equal(directEdit.statusCode, 400);

    resetLimits();
    const history = await app.inject({ method: "GET", url: `/api/materials/${material.id}/transactions` });
    assert.equal(history.statusCode, 200, history.body);
    assert.equal(history.json().items.length, initialTransactionCount + 2);
    const latest = await app.inject({ method: "GET", url: "/api/bootstrap" });
    assert.equal(latest.json().materials.find((item: { id: string }) => item.id === material.id).onHandQuantity, initialQuantity + 3);

    const issue = { operationId: "issue-pit-tool", materialId: material.id, team: 157, quantity: 2, disposition: "loan", due: null };
    const issueTool = () => app.inject({ method: "POST", url: "/api/pit-loans", payload: issue });
    const issued = await issueTool();
    assert.equal(issued.statusCode, 200, issued.body);
    assert.deepEqual((await issueTool()).json(), issued.json());
    const returnTool = (operationId: string, quantity: number) => app.inject({
      method: "POST", url: "/api/pit-loans/issue-pit-tool/returns", payload: { operationId, quantity },
    });
    const partial = await returnTool("partial-tool-return", 1);
    assert.equal(partial.statusCode, 200, partial.body);
    assert.deepEqual((await returnTool("partial-tool-return", 1)).json(), partial.json());
    assert.equal((await returnTool("excess-tool-return", 2)).statusCode, 409);
    const afterReturn = (await app.inject({ url: "/api/bootstrap" })).json();
    assert.equal(afterReturn.materials.find((item: { id: string }) => item.id === material.id).onHandQuantity, initialQuantity + 2);
  }, { env: { API_RATE_LIMIT_MAX_REQUESTS: "100" } });
});
