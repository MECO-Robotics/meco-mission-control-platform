import assert from "node:assert/strict";
import type { FastifyInstance } from "fastify";
import { getSnapshot } from "../../src/data/store";
import { heldSpares } from "../../src/domain/eventSpares";

export async function verifyEventSpares(first: FastifyInstance, second: FastifyInstance, headers: { authorization: string }) {
  const material = "mat-m3-hardware";
  const url = "/api/materials/" + material + "/event-spares";
  const events = getSnapshot().milestones.filter(row => row.status !== "complete" && ["competition", "practice", "demo"].includes(row.type));
  const post = (app: FastifyInstance, payload: object, path = url) => app.inject({ method: "POST", url: path, headers, payload });
  const date = "2099-12-31";
  const reserve = (index: number) => ({ operationId: "spare-" + index, kind: "reserve", eventId: events[index].id, expiresOn: date, quantity: 5 });
  const responses = await Promise.all([post(first, reserve(0)), post(second, reserve(1))]);
  assert.deepEqual(responses.map(reply => reply.statusCode).sort(), [200, 409]);
  const winner = responses.findIndex(reply => reply.statusCode === 200);
  const reservation = reserve(winner);
  assert.equal((await post(second, reservation)).statusCode, 200);
  for (const payload of [{ unit: "box" }, { category: "tool" }]) {
    const edited = await second.inject({ method: "PATCH", url: "/api/materials/" + material, headers, payload });
    assert.equal(edited.statusCode, 409, edited.body);
  }
  const loan = await post(second, { operationId: "spare-loan-test", materialId: material, disposition: "loan", team: 2530, quantity: 2, due: null }, "/api/pit-loans");
  assert.equal(loan.statusCode, 409, loan.body);
  const withdrawal = await post(first, { operationId: "shared-stock-withdrawal", movementType: "consumption", quantity: 2, reason: "Practice rebuild" }, "/api/materials/" + material + "/transactions");
  assert.equal(withdrawal.statusCode, 409, withdrawal.body);
  const consume = { kind: "consume", operationId: "use-spare", quantity: 2, reservationId: reservation.operationId, previousId: reservation.operationId };
  const used = await post(second, consume);
  assert.equal(used.statusCode, 200, used.body);
  assert.equal(used.json().onHand, 4);
  assert.equal((await post(first, consume)).json().onHand, 4);
  const release = { ...consume, kind: "release", quantity: 1, operationId: "release-spare" };
  assert.equal((await post(first, release)).statusCode, 409);
  const released = await post(first, { ...release, previousId: consume.operationId });
  assert.equal(released.statusCode, 200, released.body);
  const sheet = released.json();
  assert.equal(sheet.held, 2);
  assert.equal(sheet.available, 2);
  assert.equal(heldSpares(sheet.records, material, "2100-01-01"), 0);
  const counted = await post(first, { operationId: "spare-shelf-count", movementType: "adjustment", adjustmentDirection: "decrease", quantity: 1, reason: "Correct one prior stock entry" }, "/api/materials/" + material + "/transactions");
  assert.equal(counted.statusCode, 201, counted.body);
  const countPath = "/api/materials/" + material + "/counts";
  const evidence = (await first.inject({ method: "GET", url: countPath, headers })).json();
  const observation = await post(first, { operationId: "independent-held-count", previousCountId: evidence.previousCountId,
    previousMovementId: evidence.previousMovementId, location: evidence.material.location, unit: evidence.material.unit,
    countedQuantity: 1, note: "One kit physically present under the event hold" }, countPath);
  assert.equal(observation.statusCode, 200, observation.body);
  const reviewed = await second.inject({ method: "POST", url: countPath + "/independent-held-count/approve", headers });
  assert.equal(reviewed.statusCode, 200, reviewed.body);
  const short = (await second.inject({ method: "GET", url, headers })).json();
  assert.equal(short.onHand, 1);
  assert.equal(short.held, 2);
  assert.equal(short.available, 0);
  assert.equal((await post(second, { ...consume, previousId: "release-spare", operationId: "try-missing", quantity: 1 })).statusCode, 409);
  const replanned = await post(second, { ...release, previousId: "release-spare", operationId: "shortage-release", quantity: 1 });
  assert.equal(replanned.statusCode, 200);
  assert.equal(replanned.json().held, 1);
}
