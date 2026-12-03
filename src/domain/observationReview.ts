import { metricId, sourceMeasurements } from "./scoutingForm";
import { scoutingObservationId } from "./scoutingSheet";
import { matchKey } from "./scoutingMatch";
import { createHash } from "node:crypto";
import { isDeepStrictEqual } from "node:util";
import { z } from "zod";
import { type ScoutingSheet } from "./scoutingSheet";
import type { ReadonlyData } from "./types";

const id = z.string().trim().min(1).max(150);
const note = z.string().trim().min(1).max(600);
const base = z.object({ groupId: id, operationId: id, previousId: id.nullable(), sourceDigest: id });
const finding = z.object({
  videoUrl: z.url({ protocol: /^https?$/ }).max(2048), seconds: z.number().int().min(0).max(86400),
  status: z.enum(["observed", "missed", "no-show"]), cycles: z.number().int().min(0).max(999).nullable(), note, metrics:z.record(metricId,z.number().finite().min(-1e9).max(1e9)).optional(),
}).strict().refine(row => row.status === "observed" || (row.cycles === null && !Object.keys(row.metrics ?? {}).length), "Only observed teams can have a cycle count.");
export const reviewCommand = z.discriminatedUnion("kind", [
  base.extend({ kind: z.literal("assign"), assigneeId: id, note }).strict(),
  base.extend({ kind: z.literal("review"), finding }).strict(),
  base.extend({ kind: z.literal("accept"), note }).strict(),
]);
const signature = z.object({
  command: reviewCommand, sourceIds: z.array(id).min(1), actorId: id, actorName: z.string(), at: z.iso.datetime(), assignedName: z.string().optional(),
}).strict();
export const reviewRecord = z.object({ id, eventId: id, history: z.array(signature).min(1) }).strict();
export type Review = z.infer<typeof reviewRecord>;
export type ReviewCommand = z.infer<typeof reviewCommand>;
const digest = (value: unknown) => createHash("sha256").update(JSON.stringify(value)).digest("hex");

export function reviewGroups(sheets: readonly ReadonlyData<ScoutingSheet>[], reviews: readonly ReadonlyData<Review>[], eventId: string) {
  type Source = { id: string; scoutName: string; scoutId: string; status: string; cycles: number | null; note: string; measures:ReturnType<typeof sourceMeasurements> };
  const groups = new Map<string, { id: string; match: string; team: number; sources: Source[] }>();
  for (const sheet of sheets) {
    if (sheet.eventId !== eventId) continue;
    for (const { data } of sheet.entries) {
      const groupId = digest([eventId, matchKey(data.match), data.team]);
      let group = groups.get(groupId);
      if (!group) { group = { id: groupId, match: data.match, team: data.team, sources: [] }; groups.set(groupId, group); }
      group.sources.push({ id: scoutingObservationId(sheet.id, data.id), scoutId: sheet.scoutId, scoutName: sheet.scoutName, status: data.status, cycles: data.cycles, note: data.note, measures:sourceMeasurements(sheet.form,data.metrics) });
    }
  }
  const history = new Map(reviews.filter(row => row.eventId === eventId).map(row => [row.id, row.history]));
  return [...groups.values()].map(group => {
    const entries = history.get(group.id) ?? [];
    const sourceDigest = digest(group.sources.map(source => source.id).sort());
    const last = entries.at(-1)?.command;
    const changed = Boolean(last && last.sourceDigest !== sourceDigest);
    const statuses = new Set(group.sources.map(source => source.status));
    const measured = new Set(group.sources.flatMap(source => source.cycles === null ? [] : [source.cycles]));
    const measures = new Map<string,{measure: Omit<Source["measures"][number],"value">;values:Set<number>}>();
    for (const source of group.sources) {
      for (const {value,...measure} of source.measures) {
        const entry=measures.get(measure.id) ?? {measure,values:new Set<number>()};
        entry.values.add(value); measures.set(measure.id,entry);
      }
    }
    const disagreement = statuses.size > 1 || measured.size > 1 || [...measures.values()].some(entry=>entry.values.size>1);
    return { ...group, measures:[...measures.values()].map(entry=>entry.measure), sourceDigest, changed, disagreement, history: entries };
  });
}

export function applyReview(sheets: ScoutingSheet[], records: Review[], eventId: string, command: ReviewCommand,
  actor: { id: string; name: string }, crew: { id: string; name: string }[], canManage: boolean) {
  const conflict = (message: string): never => { throw Object.assign(new Error(message), { statusCode: 409 }); };
  const prior = records.find(row => row.history.some(entry => entry.command.operationId === command.operationId));
  if (prior) {
    const entry = prior.history.find(item => item.command.operationId === command.operationId)!;
    if (prior.eventId === eventId && entry.actorId === actor.id && isDeepStrictEqual(entry.command, command)) return records;
    return conflict("This operation was used for a different review.");
  }
  const group = reviewGroups(sheets, records, eventId).find(item => item.id === command.groupId);
  if (!group) throw Object.assign(new Error("Choose an observed match and team."), { statusCode: 404 });
  const last = group.history.at(-1)?.command;
  if ((last?.operationId ?? null) !== command.previousId || group.sourceDigest !== command.sourceDigest) {
    return conflict("Scouting evidence or its review changed. Refresh before signing.");
  }
  const assignee = command.kind === "assign" ? crew.find(person => person.id === command.assigneeId) : undefined;
  if (command.kind === "review") {
    if (last?.kind !== "assign" || last.assigneeId !== actor.id) throw Object.assign(new Error("The assigned scout must submit this video review."), { statusCode: 403 });
    for (const [id,value] of Object.entries(command.finding.metrics??{})) {
      const measure=group.measures.find(m=>m.id===id);
      if (!measure || (measure.kind==="count" && (!Number.isInteger(value) || value<0))) return conflict("Choose a recorded measure and use its published units and type.");
    }
    if (group.changed) return conflict("New observations arrived. A lead must renew the assignment after reviewing them.");
  } else {
    if (!canManage) throw Object.assign(new Error("A scouting lead, mentor or administrator must assign or accept reviews."), { statusCode: 403 });
    if (command.kind === "assign" && !assignee) return conflict("Choose a current competition scout.");
    if (command.kind === "accept" && (last?.kind !== "review" || group.changed)) return conflict("Review current evidence and submit a video finding before accepting.");
  }
  const entry = { command, sourceIds: group.sources.map(row => row.id), actorId: actor.id, actorName: actor.name, at: new Date().toISOString(), ...(assignee ? { assignedName: assignee.name } : {}) };
  const existing = records.find(row => row.id === group.id);
  const updated = { id: group.id, eventId, history: [...(existing?.history ?? []), entry] };
  return existing ? records.map(row => row === existing ? updated : row) : [...records, updated];
}
