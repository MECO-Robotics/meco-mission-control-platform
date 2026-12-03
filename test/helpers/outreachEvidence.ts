import assert from "node:assert/strict";
import { snapshot } from "../../src/data/mockData";
import { freezePacket, outreachRegister, revisedEvidence } from "../../src/domain/outreachEvidence";

export function checkOutreachSnapshotOwnership() {
  const state = structuredClone(snapshot);
  const project = state.projects.find(row => row.projectType === "outreach")!;
  const otherProject = { ...project, id: "second-outreach" };
  state.projects.push(otherProject);
  const event = state.milestones.find(row => row.projectIds.includes(project.id))!;
  event.projectIds.push(otherProject.id);
  const source = state.artifacts.find(row => row.projectId === project.id)!;
  state.artifacts.push({ ...source, id: "second-source", projectId: otherProject.id });
  const counts = { revision: 0, date: "2026-11-30", sourceId: source.id, visits: 40, volunteers: 6 };
  const first = revisedEvidence(state, project.id, event.id, counts);
  state.outreachEvidence = [first];
  assert.equal(revisedEvidence(state, project.id, event.id, counts), first);
  assert.throws(() => revisedEvidence(state, project.id, event.id, { ...counts, visits: 41 }), /changed/);
  assert.deepEqual(outreachRegister(state, otherProject.id).evidence, []);
  assert.throws(() => revisedEvidence(state, otherProject.id, event.id, { ...counts, sourceId: "second-source" }), /another outreach project/);
  const request = { id: "local-" + "1".repeat(32), title: "Fall activities", from: "2026-11-01", through: "2026-11-30", revisions: { [event.id]: 1 } };
  assert.throws(() => freezePacket(state, project.id, { ...request, revisions: {} }), /evidence changed/);
  const packet = freezePacket(state, project.id, request);
  state.awardPackets = [packet];
  state.outreachEvidence = [revisedEvidence(state, project.id, event.id, { ...counts, revision: 1, visits: 55 })];
  assert.equal(freezePacket(state, project.id, request), packet);
  assert.throws(() => freezePacket(state, project.id, { ...request, revisions: { [event.id]: 2 } }), /different reporting request/);
  event.projectIds = [otherProject.id];
  assert.deepEqual(outreachRegister(state, project.id).evidence, []);
  assert.deepEqual(outreachRegister(state, otherProject.id).evidence, []);
  const newRecord = revisedEvidence(state, otherProject.id, event.id, { ...counts, sourceId: "second-source" });
  assert.equal(newRecord.projectId, otherProject.id);
  assert.equal(packet.evidence[0].visits, 40);
  assert.equal(packet.evidence[0].sourceUri, source.uri);
}
