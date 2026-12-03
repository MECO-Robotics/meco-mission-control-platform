import assert from "node:assert/strict";
import { getSnapshot } from "../../src/data/store";
import { MobileSessionService } from "../../src/auth/mobileSessionService";
import type { MobileSessionStore } from "../../src/auth/mobileSessionStoreTypes";
import type { FastifyInstance } from "fastify";

export async function verifyMachinePairing(app: FastifyInstance, second: FastifyInstance, headers: { authorization: string }, reviewer: string, sessions: MobileSessionStore) {
  const materials = { category: "tool", unit: "machine", location: "Shop", reorderPoint: null, preferredVendorId: null, notes: "" };
  async function createMachine(name: string) {
    const reply = await app.inject({ method: "POST", url: "/api/materials", headers, payload: { ...materials, name } });
    assert.equal(reply.statusCode, 201, reply.body);
    return reply.json().item.id as string;
  }
  const member = getSnapshot().members.find(person => person.id === "lucas")!;
  const student = await new MobileSessionService(sessions).create({ accountId: member.id, authProvider: "email", email: member.email, name: member.name, picture: null, hostedDomain: "mecorobotics.org", role: "student", taskSubteamIds: [] }, "student-qualification-test", "Tests");
  const mill = await createMachine("Mill A");
  const denied = await second.inject({ method: "POST", url: "/api/members/riley/machine-qualifications", headers: { authorization: "Bearer " + student.token }, payload: { machineId: mill, operationId: "forged", level: "independent", evidence: "Test", previousId: null } });
  assert.equal(denied.statusCode, 403);
  const drill = await createMachine("Drill B");
  const memberPath = (member: string) => "/api/members/" + member + "/machine-qualifications";
  const sign = (member: string, machineId: string, level: string, operationId: string, previousId: string | null = null) =>
    app.inject({ method: "POST", url: memberPath(member), headers, payload: { machineId, level, operationId, evidence: "Observed demonstration", previousId } });
  assert.equal((await sign(reviewer, mill, "independent", "self")).statusCode, 403);
  const exposure = await sign("lucas", mill, "exposure", "intro");
  assert.equal(exposure.statusCode, 200, exposure.body);
  const millSupervisor = await sign("riley", mill, "independent", "trainer");
  assert.equal(millSupervisor.statusCode, 200, millSupervisor.body);
  const drillSignoff = await sign("lucas", drill, "independent", "drill");
  assert.equal(drillSignoff.statusCode, 200);
  const url = "/api/tasks/manufacture-guard-cnc/machine-pairing";
  const pair = (operatorSignoff: string, supervisorSignoff: string | null, operationId: string) =>
    second.inject({ method: "POST", url, headers, payload: { machineId: mill, previousId: null, operatorId: "lucas", supervisorId: supervisorSignoff ? "riley" : null, operatorSignoff, supervisorSignoff, operationId } });
  assert.equal((await pair(drillSignoff.json().item.id, null, "wrong-machine")).statusCode, 409);
  assert.equal((await pair(exposure.json().item.id, millSupervisor.json().item.id, "too-soon")).statusCode, 409);
  const observed = await sign("lucas", mill, "supervised", "practice", exposure.json().item.id);
  assert.equal(observed.statusCode, 200);
  assert.equal((await pair(observed.json().item.id, null, "unsupervised")).statusCode, 409);
  const paired = await pair(observed.json().item.id, millSupervisor.json().item.id, "paired");
  assert.equal(paired.statusCode, 200, paired.body);
  assert.equal((await pair(observed.json().item.id, millSupervisor.json().item.id, "paired")).json().item.id, paired.json().item.id);
  const { verifyShopAppointments } = await import("./shopAppointmentHandoff");
  await verifyShopAppointments(app, second, headers, paired.json().item.id, mill, drill);
  const active = await app.inject({ method: "GET", url, headers });
  assert.equal(active.json().issue, null);
  assert.equal((await sign("riley", mill, "revoked", "revocation", millSupervisor.json().item.id)).statusCode, 200);
  const flagged = (await second.inject({ method: "GET", url, headers })).json();
  assert.match(flagged.issue, /supervisor/i);
  assert.equal(flagged.items.length, 1);
  assert.equal(flagged.items[0].actorId, reviewer);
  const retired = await app.inject({ method: "DELETE", url: "/api/materials/" + mill, headers });
  assert.equal(retired.statusCode, 200, retired.body);
  const replacement = await createMachine("Mill A");
  assert.notEqual(replacement, mill);
  const afterReplacement = (await second.inject({ method: "GET", url, headers })).json();
  assert.match(afterReplacement.issue, /unavailable/i);
  assert.equal(afterReplacement.items[0].machineId, mill);
}
