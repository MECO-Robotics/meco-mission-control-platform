import assert from "node:assert/strict";
import type { FastifyInstance } from "fastify";

export async function verifyShopAppointments(app: FastifyInstance, second: FastifyInstance, headers: { authorization: string }, millPairingId: string, mill: string, drill: string) {
  const firstTask = "manufacture-guard-cnc", secondTask = "manufacture-limelight-mount-plate-cnc";
  const path = (taskId: string) => "/api/tasks/" + taskId + "/shop-appointments";
  const post = (server: FastifyInstance, url: string, payload: object) => server.inject({ method: "POST", url, headers, payload });
  const sign = async (member: string, level: string, machineId = drill) => {
    const answer = await post(app, "/api/members/" + member + "/machine-qualifications", { machineId, operationId: "shop-sign-" + machineId + "-" + member, level, previousId: null, evidence: "Observed shop booking fixture" });
    assert.equal(answer.statusCode, 200, answer.body);
    return answer.json().item.id;
  };
  const supervisorSignoff = await sign("riley", "independent");
  const operatorSignoff = await sign("ethan", "supervised");
  const paired = await post(app, "/api/tasks/" + secondTask + "/machine-pairing", { machineId: drill, operatorId: "ethan", supervisorId: "riley", previousId: null,
    supervisorSignoff, operatorSignoff, operationId: "shop-pair-drill" });
  assert.equal(paired.statusCode, 200, paired.body);
  const ids = [firstTask, secondTask], pairs = [millPairingId, paired.json().item.id];
  const book = (i: number) => ({ kind: "book", pairingId: pairs[i], operationId: "shop-window-" + i, start: "2099-06-01T15:00:00.000Z", end: "2099-06-01T15:45:00.000Z" });
  const results = await Promise.all([post(app, path(firstTask), book(0)), post(second, path(secondTask), book(1))]);
  assert.deepEqual(results.map(r => r.statusCode).sort(), [200, 409]);
  const winner = results.findIndex(r => r.statusCode === 200), loser = 1 - winner;
  assert.equal((await post(second, path(ids[winner]), book(winner))).statusCode, 200);
  const deleted = await second.inject({ method: "DELETE", url: "/api/tasks/" + ids[winner], headers });
  assert.equal(deleted.statusCode, 409, deleted.body);
  assert.match(deleted.body, /shop appointments/);
  const blocked = (await second.inject({ url: path(ids[loser]), headers })).json();
  assert.equal(blocked.slots.length, 1);
  const adjacent = { ...book(loser), operationId: "shop-adjacent", start: book(winner).end, end: "2099-06-01T16:30:00.000Z" };
  assert.equal((await post(app, path(ids[loser]), adjacent)).statusCode, 200);
  const cancellation = { kind: "withdraw", appointmentId: book(winner).operationId, operationId: "shop-withdrawn", reason: "Pit repair has priority" };
  assert.equal((await post(app, path(ids[winner]), cancellation)).statusCode, 200);
  assert.equal((await post(second, path(ids[winner]), cancellation)).statusCode, 200);
  assert.equal((await post(second, path(ids[loser]), book(loser))).statusCode, 200);

  const thirdTask = "manufacture-pit-board-frame-fab";
  const thirdPair = await post(app, "/api/tasks/" + thirdTask + "/machine-pairing", { machineId: mill, operatorId: "sofia", supervisorId: "marco", previousId: null,
    supervisorSignoff: await sign("marco", "independent", mill), operatorSignoff: await sign("sofia", "supervised", mill), operationId: "shop-pair-pit-board" });
  assert.equal(thirdPair.statusCode, 200, thirdPair.body);
  const evening = { ...book(0), operationId: "shop-mill-evening", start: "2099-06-01T17:00:00.000Z", end: "2099-06-01T17:30:00.000Z" };
  assert.equal((await post(app, path(firstTask), evening)).statusCode, 200);
  const occupiedMill = await post(second, path(thirdTask), { ...evening, pairingId: thirdPair.json().item.id, operationId: "other-mill-crew" });
  assert.equal(occupiedMill.statusCode, 409, occupiedMill.body);
}
