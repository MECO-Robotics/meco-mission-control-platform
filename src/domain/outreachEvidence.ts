import { z } from "zod";
import type { PlatformSnapshot } from "./types";

const count = z.number().int().min(0).max(1_000_000);
export const evidenceInput = z.object({
  revision: z.number().int().nonnegative(), date: z.iso.date(),
  visits: count, volunteers: count, sourceId: z.string().min(1),
}).strict();
export const evidenceRow = evidenceInput.extend({
  id: z.string(), projectId: z.string(), activity: z.string(), source: z.string(), sourceUri: z.string(),
});
export const packetInput = z.object({
  revisions: z.record(z.string(), z.number().int().positive()),
  id: z.string().regex(/^local-[a-f0-9]{32}$/), title: z.string().trim().min(1).max(160), from: z.iso.date(), through: z.iso.date(),
}).strict().refine(input => input.from <= input.through, "The end of the period precedes its start.");
export const packetRow = z.object({
  id: z.string().regex(/^local-[a-f0-9]{32}$/), projectId: z.string(), title: z.string(), from: z.iso.date(), through: z.iso.date(),
  createdAt: z.iso.datetime(), evidence: z.array(evidenceRow).min(1),
});
export type OutreachEvidence = z.infer<typeof evidenceRow>;
export type AwardPacket = z.infer<typeof packetRow>;

function fail(message: string, statusCode: number): never {
  throw Object.assign(new Error(message), { statusCode });
}

export function outreachRegister(state: PlatformSnapshot, projectId: string) {
  if (!state.projects.some(project => project.id === projectId && project.projectType === "outreach")) {
    fail("Choose an outreach project.", 404);
  }
  const events = state.milestones.filter(event => event.projectIds.includes(projectId));
  const ids = new Set(events.map(event => event.id));
  const revisions = new Map(state.outreachEvidence?.map(row => [row.id, row.revision]));
  return {
    events: events.map(event => ({ id: event.id, title: event.title, revision: revisions.get(event.id) ?? 0 })),
    sources: state.artifacts.filter(source => source.projectId === projectId).map(source => ({ id: source.id, title: source.title })),
    evidence: (state.outreachEvidence ?? []).filter(row => row.projectId === projectId && ids.has(row.id)),
    packets: (state.awardPackets ?? []).filter(packet => packet.projectId === projectId),
  };
}

export function revisedEvidence(state: PlatformSnapshot, projectId: string, id: string, input: z.infer<typeof evidenceInput>) {
  outreachRegister(state, projectId);
  const event = state.milestones.find(row => row.id === id);
  const source = state.artifacts.find(row => row.projectId === projectId && row.id === input.sourceId);
  if (!event?.projectIds.includes(projectId) || !source) fail("Choose an activity and source in this outreach project.", 400);
  const prior = state.outreachEvidence?.find(row => row.id === id);
  const owner = prior?.projectId;
  if (owner && owner !== projectId && event.projectIds.includes(owner)) fail("This shared activity is recorded in another outreach project.", 409);
  const next = { ...input, id, projectId, revision: input.revision + 1, activity: event.title, source: source.title, sourceUri: source.uri };
  if ((prior?.revision ?? 0) !== input.revision) {
    if (prior && Object.entries(next).every(([key, value]) => prior[key as keyof OutreachEvidence] === value)) return prior;
    fail("Activity evidence changed. Reopen the register before editing.", 409);
  }
  return next;
}

function sameRevisions(rows: OutreachEvidence[], revisions: Record<string, number>) {
  return Object.keys(revisions).length === rows.length && rows.every(row => revisions[row.id] === row.revision);
}

export function freezePacket(state: PlatformSnapshot, projectId: string, input: z.infer<typeof packetInput>) {
  const register = outreachRegister(state, projectId);
  const prior = state.awardPackets?.find(row => row.id === input.id);
  if (prior) {
    if (prior.projectId === projectId && prior.title === input.title && prior.from === input.from && prior.through === input.through && sameRevisions(prior.evidence, input.revisions)) return prior;
    fail("This snapshot ID already belongs to a different reporting request.", 409);
  }
  const evidence = register.evidence.filter(row => row.date >= input.from && row.date <= input.through)
    .sort((a, b) => a.date.localeCompare(b.date) || a.id.localeCompare(b.id));
  if (!evidence.length) fail("No recorded outreach activities fall in this reporting period.", 400);
  if (!sameRevisions(evidence, input.revisions)) {
    fail("The evidence changed. Reload the register and review the reporting period again.", 409);
  }
  return { id: input.id, title: input.title, from: input.from, through: input.through, projectId, createdAt: new Date().toISOString(), evidence: evidence.map(row => ({ ...row })) };
}
