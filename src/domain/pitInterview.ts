import { sourceMeasurements, metricDefinition } from "./scoutingForm";
import { isDeepStrictEqual } from "node:util";
import { scoutingObservationId } from "./scoutingSheet";
import { z } from "zod";
import type { ReadonlyData } from "./types";
import type { ScoutingSheet } from "./scoutingSheet";

const id = z.string().trim().min(1).max(150);
const text = z.string().trim().min(1).max(600);
const teamNumber = z.number().int().min(1).max(99999);
const action = z.object({ visitId: id, operationId: id, previousId: id });
const comparisonFields = { sourceId: id, comparison: z.enum(["conflicts", "supports", "inconclusive"]), rationale: text };
export const interviewCommand = z.discriminatedUnion("kind", [
  z.object({ kind: z.literal("schedule"), team: teamNumber, assigneeId: id, question: text, meetup: text, operationId: id }).strict(),
  action.extend({ kind: z.literal("reassign"), assigneeId: id, meetup: text }).strict(),
  action.extend({ kind: z.literal("report"), claim: text }).strict(),
  action.extend({ kind: z.literal("unavailable"), reason: text }).strict(),
  action.extend({ kind: z.literal("followup"), assigneeId: id, question: text, meetup: text, ...comparisonFields }).strict(),
  action.extend({ kind: z.literal("resolve"), ...comparisonFields }).strict(),
  action.extend({ kind: z.literal("finish"), reason: text }).strict(),
]);
export type InterviewCommand = z.infer<typeof interviewCommand>;
const sourceRecord = z.object({ id, match: id, team: teamNumber, status: z.string(), cycles: z.number().nullable(), note: z.string(), scoutName: z.string(), measures:z.array(metricDefinition.extend({value:z.number()})).optional() }).strict();
export const interviewRecord = z.object({
  id, eventId: id, team: teamNumber, history: z.array(z.object({ command: interviewCommand, at: z.iso.datetime(),
    actorId: id, actorName: z.string(), assignedName: z.string().optional(), source: sourceRecord.optional() }).strict()).min(1),
}).strict();
export type Interview = z.infer<typeof interviewRecord>;

export function interviewSources(sheets: readonly ReadonlyData<ScoutingSheet>[], eventId: string) {
  return sheets.filter(sheet => sheet.eventId === eventId).flatMap(sheet => sheet.entries.map(({data}) => ({
    id: scoutingObservationId(sheet.id, data.id), match: data.match, team: data.team,
    status: data.status, cycles: data.cycles, note: data.note, scoutName: sheet.scoutName, measures:sourceMeasurements(sheet.form,data.metrics),
  })));
}

export function interviewState(visit: ReadonlyData<Interview>) {
  let assignedId = "", assignedName = "", phase: "scheduled" | "reported" | "followup" | "unavailable" | "closed" = "scheduled";
  let followingUp = false;
  for (const entry of visit.history) {
    const command = entry.command;
    if ("assigneeId" in command) { assignedId = command.assigneeId; assignedName = entry.assignedName ?? ""; }
    if (command.kind === "report") phase = "reported";
    if (command.kind === "followup") { phase = "followup"; followingUp = true; }
    if (command.kind === "finish" || command.kind === "resolve") phase = "closed";
    if (command.kind === "unavailable") phase = "unavailable";
    if (command.kind === "reassign" && phase === "unavailable") phase = followingUp ? "followup" : "scheduled";
  }
  return { assignedId, assignedName, phase };
}

export function applyInterview(visits: Interview[], sheets: ScoutingSheet[], eventId: string, command: InterviewCommand,
  actor: { id: string; name: string }, crew: { id: string; name: string }[], canManage: boolean) {
  const fail = (message: string, statusCode = 409): never => { throw Object.assign(new Error(message), { statusCode }); };
  const prior = visits.find(visit => visit.history.some(entry => entry.command.operationId === command.operationId));
  if (prior) {
    const entry = prior.history.find(row => row.command.operationId === command.operationId)!;
    if (prior.eventId === eventId && entry.actorId === actor.id && isDeepStrictEqual(entry.command, command)) return visits;
    return fail("This operation belongs to a different interview entry.");
  }
  const reporting = command.kind === "report" || command.kind === "unavailable";
  if (!reporting && !canManage) return fail("A strategy lead, mentor or administrator must schedule or close visits.", 403);
  const assignee = "assigneeId" in command ? crew.find(person => person.id === command.assigneeId) : undefined;
  if ("assigneeId" in command && !assignee) return fail("Choose an active competition scout.");
  const visit = command.kind === "schedule" ? undefined : visits.find(row => row.id === command.visitId && row.eventId === eventId);
  let source: z.infer<typeof sourceRecord> | undefined;
  if (command.kind !== "schedule") {
    if (!visit) return fail("Pit interview not found.", 404);
    if (visit.history.at(-1)?.command.operationId !== command.previousId) return fail("This visit changed. Refresh before signing.");
    const { phase, assignedId } = interviewState(visit);
    if (phase === "closed") return fail("This interview is closed.");
    if (reporting && (actor.id !== assignedId || !["scheduled", "followup"].includes(phase))) return fail("The assigned scout must report an outstanding visit.", 403);
    if (command.kind === "reassign" && phase === "reported") return fail("Compare the recorded claim before scheduling another visit.");
    if (command.kind === "followup" || command.kind === "resolve") {
      if (phase !== "reported") return fail("Record the team's answer before comparing match evidence.");
      source = interviewSources(sheets, eventId).find(row => row.team === visit.team && row.id === command.sourceId);
      if (!source) return fail("Choose an observation of this team at this event.");
      if (source.status === "missed" && command.comparison !== "inconclusive") return fail("A missed observation can only be marked inconclusive.");
    }
  }
  const entry = { command, actorId: actor.id, actorName: actor.name, at: new Date().toISOString(),
    ...(assignee ? { assignedName: assignee.name } : {}), ...(source ? { source } : {}) };
  if (command.kind === "schedule") {
    if (visits.some(row => row.eventId === eventId && row.team === command.team && interviewState(row).phase !== "closed")) return fail("An open visit already exists for this team.");
    return [...visits, { id: command.operationId, eventId, team: command.team, history: [entry] }];
  }
  return visits.map(row => row === visit ? { ...row, history: [...row.history, entry] } : row);
}
