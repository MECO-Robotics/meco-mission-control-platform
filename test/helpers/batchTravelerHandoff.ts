import assert from "node:assert/strict";
import type { FastifyInstance } from "fastify";

export async function verifyBatchTravelerHandoff(app: FastifyInstance, other: FastifyInstance, mentor: { authorization: string }, student: { authorization: string }) {
  const url = "/api/tasks/manufacture-guard-cnc/traveler";
  const post = (payload: object, headers = mentor, server = app) => server.inject({ method: "POST", url, headers, payload });
  const start = { kind: "start", quantity: 4, stages: ["Machine", "Deburr"], operationId: "start-1" };
  assert.equal((await post(start, student)).statusCode, 403);
  const started = await post(start);
  assert.equal(started.statusCode, 200, started.body);
  assert.equal((await post(start)).statusCode, 200);
  const move = { kind: "move", version: 0, stage: 0, source: "waiting", advance: 2, rework: 1, scrap: 1, note: "Burr and bent blank", operationId: "shift-1" };
  const writes = await Promise.all([post(move), post(move, mentor, other)]);
  assert.deepEqual(writes.map(result => result.statusCode), [200, 200]);
  assert.equal((await post(move)).json().item.history.length, 1);
  assert.equal((await post({ ...move, operationId: "other" })).statusCode, 409);
  assert.equal((await post({ ...move, advance: 1 })).statusCode, 409);
  assert.equal((await post({ ...move, operationId: "shift-2", version: 1, source: "rework", advance: 2, rework: 0, scrap: 0 })).statusCode, 409);
  assert.equal((await post({ ...move, operationId: "shift-2", version: 1, source: "rework", advance: 1, rework: 0, scrap: 0 })).statusCode, 200);
  assert.equal((await post({ ...move, operationId: "shift-3", version: 2, stage: 1, advance: 3, rework: 0, scrap: 0 })).statusCode, 200);
  const response = await other.inject({ method: "GET", url, headers: mentor });
  const { item } = response.json();
  assert.deepEqual(item.stages, [{ name: "Machine", waiting: 0, rework: 0 }, { name: "Deburr", waiting: 0, rework: 0 }]);
  assert.equal(item.finished, 3);
  assert.equal(item.scrapped, 1);
  assert.equal(item.history.length, 3);
}
