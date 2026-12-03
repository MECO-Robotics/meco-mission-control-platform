import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import type { PlatformSnapshot } from "../../src/domain/types";
import { getSnapshot, readSponsorDesk, updateSponsorDesk } from "../../src/data/store";
import { canSignSponsorAgreement, sponsorDesk, type SponsorAgreement } from "../../src/domain/sponsorAgreement";

const project = "project-outreach-2026";
const id = () => "local-" + randomUUID().replaceAll("-", "");
export function exerciseSponsorRenewal() {
  const [original, successor] = getSnapshot().members.filter(m => m.seasonId === getSnapshot().projects.find(p => p.id === project)!.seasonId && m.role === "student");
  const recordId = id();
  const sign = (revision: number, command: SponsorAgreement["history"][number]["command"], actor = original.id, operationId = id()) =>
    updateSponsorDesk(project, { id: recordId, operationId, revision, command }, actor, false);
  const leads = readSponsorDesk(project, original.id).targets.find(t => t.id === project)!.leads;
  assert.ok(leads.every(lead => canSignSponsorAgreement(getSnapshot().members.find(m => m.id === lead.id)!.role)));
  assert.equal(canSignSponsorAgreement("external"), false);
  assert.equal(canSignSponsorAgreement("unknown"), false);
  sign(0, { kind: "open", sponsor: "Field Supply", agreement: "Fall term", renewal: "2026-12-31", leadId: original.id });
  const demo = { id: id(), title: "Robot demonstration", due: "2026-11-15", party: "team" as const };
  const banner = { id: id(), title: "Banner artwork", due: "2026-12-31", party: "sponsor" as const };
  sign(1, { kind: "promise", commitment: demo });
  sign(2, { kind: "promise", commitment: banner });
  sign(3, { kind: "handoff", leadId: successor.id, note: "Moving to drive team" });
  assert.throws(() => sign(4, {kind: "accept", note: "Wrong signer"}), /incoming lead/);
  sign(4, { kind: "accept", note: "Received commitments" }, successor.id);
  const finish = { kind: "complete" as const, id: demo.id, completed: "2021-11-10", evidence: "School demo attendance sheet" };
  assert.throws(() => sign(5, finish), /current agreement lead/);
  sign(5, finish, successor.id);
  sign(6, { kind: "handoff", leadId: original.id, note: "Consider next season" }, successor.id);
  const renew = { kind: "renew" as const, nextId: id(), projectId: project, agreement: "Spring term", renewal: "2027-12-31", leadId: successor.id };
  assert.throws(() => sign(7, renew, successor.id), /handoff/);
  sign(7, { kind: "withdraw", note: "Current owner continuing" }, successor.id);
  assert.throws(() => sign(8, { ...renew, projectId: "project-robot-2026" }, successor.id), /Choose a project/);
  const operation = id();
  sign(8, renew, successor.id, operation);
  sign(8, renew, successor.id, operation);
}
export function confirmSponsorRenewal() {
  const state: PlatformSnapshot = JSON.parse(JSON.stringify(getSnapshot()));
  const rows = state.sponsorAgreements ?? [];
  const original = rows.find(row => row.period.agreement === "Fall term")!;
  const successor = rows.find(row => row.period.previous?.id === original.id)!;
  assert.equal(rows.filter(row => row.period.previous?.id === original.id).length, 1);
  assert.deepEqual(successor.period.commitments.map(c => c.title), ["Banner artwork"]);
  assert.equal(original.history[4].command.kind, "accept");
  assert.equal(original.history[5].signer.id, successor.period.lead.id);
  assert.equal(original.history[5].command.kind, "complete");
  const source = state.projects.find(row => row.id === project)!;
  const nextProject = { ...source, id: "next-outreach", seasonId: "next-season" };
  const newLead = { ...state.members[0], id: "spring-lead", seasonId: nextProject.seasonId, activeSeasonIds: [] };
  const prior = { ...original, history: original.history.map(entry => entry.command.kind === "renew"
    ? { ...entry, command: { ...entry.command, projectId: nextProject.id } } : entry) };
  const next = { ...successor, period: { ...successor.period, projectId: nextProject.id } };
  const nextState = { ...state, projects: [...state.projects, nextProject], members: [...state.members, newLead], sponsorAgreements: [prior, next] };
  assert.throws(() => sponsorDesk(nextState, project, newLead.id), /membership/);
  const [term] = sponsorDesk(nextState, nextProject.id, newLead.id).records;
  assert.equal(term.predecessor?.commitments.find(row => row.title === "Robot demonstration")?.evidence, "School demo attendance sheet");
  assert.deepEqual(term.predecessor?.history, prior.history);
}
