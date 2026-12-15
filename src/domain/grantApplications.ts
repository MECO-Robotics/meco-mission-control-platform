import { isDeepStrictEqual } from "node:util";
import { z } from "zod";
import { isActiveInSeason } from "./seasonMembership";
import type { PlatformSnapshot } from "./types";

const key = z.string().regex(/^local-[a-f0-9]{32}$/);
const name = z.string().trim().min(1).max(160);
const note = z.string().trim().min(1).max(600);
const money = z.number().int().positive().max(10_000_000_000);
const obligation = z.object({ id: key, title: name, due: z.iso.date(), leadId: z.string().min(1) }).strict();
const audit = z.object({ at: z.iso.datetime(), actor: z.string().min(1), actorName: z.string().min(1) }).strict();
export const grantCommand = z.discriminatedUnion("kind", [
  z.object({ kind: z.literal("open"), funder: name, title: name, deadline: z.iso.date(), leadId: name, requestedCents: money }).strict(),
  z.object({ kind: z.literal("screen"), eligible: z.boolean(), criteria: note }).strict(),
  z.object({ kind: z.literal("submit"), packetId: name, reference: note, submitted: z.iso.date() }).strict(),
  z.object({ kind: z.literal("decision"), outcome: z.enum(["awarded", "declined"]), awardedCents: z.number().int().min(0).max(10_000_000_000), reference: note, reports: z.array(obligation).max(30) }).strict(),
  z.object({ kind: z.literal("report"), reportId: key, submitted: z.iso.date(), reference: note }).strict(),
]);
export const grantRequest = z.object({ id: key, revision: z.number().int().nonnegative(), operationId: key, command: grantCommand }).strict();
const packetSummary = z.object({ id: key, title: name, from: z.iso.date(), through: z.iso.date(), activities: z.number().int(), visits: z.number().int() }).strict();
const signed = audit.extend({ operationId: key, command: grantCommand, packet: packetSummary.optional() });
export const grantRecord = z.object({ id: key, projectId: z.string().min(1), entries: z.array(signed).min(1) }).strict();
export type GrantApplication = z.infer<typeof grantRecord>;
type Request = z.infer<typeof grantRequest>;

function reject(message: string, statusCode = 409): never { throw Object.assign(new Error(message), { statusCode }); }
export function grantDesk(state: PlatformSnapshot, projectId: string) {
  const project = state.projects.find(p => p.id === projectId && p.projectType !== "robot");
  if (!project) reject("Select a non-robot project.", 404);
  const related = new Set(state.projects.filter(p => p.teamId === project.teamId && p.seasonId === project.seasonId).map(p => p.id));
  return {
    grants: (state.grantApplications ?? []).filter(g => g.projectId === projectId),
    packets: (state.awardPackets ?? []).filter(p => related.has(p.projectId)).map(({ id, title, from, through, evidence }) =>
      ({ id, title, from, through, activities: evidence.length, visits: evidence.reduce((n, row) => n + row.visits, 0) })),
    members: state.members.filter(m => isActiveInSeason(m, project.seasonId)).map(({ id, name }) => ({ id, name })),
  };
}

export function recordGrantCommand(state: PlatformSnapshot, projectId: string, input: Request, actor: string, canDecide: boolean): GrantApplication {
  const desk = grantDesk(state, projectId);
  const { command, operationId, revision, id } = input;
  if (command.kind === "decision" && !canDecide) reject("A mentor or admin must record the funding decision.", 403);
  const existing = state.grantApplications?.find(g => g.id === id);
  if (existing && existing.projectId !== projectId) reject("Grant belongs to another project.");
  const entries = existing?.entries ?? [];
  const prior = entries.findIndex(e => e.operationId === operationId);
  if (prior >= 0) {
    const { actor: by, command: recorded } = entries[prior];
    if (prior === revision && by === actor && isDeepStrictEqual(recorded, command)) return existing!;
    reject("That request already identifies another grant action.");
  }
  if (revision !== entries.length) reject("This application changed. Refresh the grant desk before continuing.");
  const leadExists = (leadId: string) => desk.members.some(member => member.id === leadId);
  const signer = desk.members.find(member => member.id === actor);
  if (!signer) reject("A current project-season member must sign the grant record.", 403);
  const commands = entries.map(e => e.command);
  const opened = commands.find(e => e.kind === "open");
  const screening = commands.find(e => e.kind === "screen");
  const actualDate = new Date().toISOString().slice(0, 10);
  const submitted = commands.find(e => e.kind === "submit");
  const decision = commands.find(e => e.kind === "decision");
  switch (command.kind) {
    case "open":
      if (existing || !leadExists(command.leadId)) reject("Choose a current project-season lead for a new application.");
      break;
    case "screen":
      if (!opened || screening) reject("Only an unscreened application can receive an eligibility decision.");
      if (actor !== opened.leadId && !canDecide) reject("The assigned application lead or a mentor must check eligibility.", 403);
      break;
    case "submit":
      if (!opened || !screening?.eligible) reject("Record eligibility before submitting.");
      if (actor !== opened.leadId && !canDecide) reject("The assigned application lead or a mentor must sign submission.", 403);
      if (command.submitted > actualDate) reject("An actual submission cannot be dated in the future.", 400);
      if (!existing || submitted || !desk.packets.some(p => p.id === command.packetId)) reject("Choose an available frozen outreach snapshot for this draft.");
      break;
    case "decision":
      if (!submitted || decision) reject("Only a submitted application can receive a funding decision.");
      if (command.outcome === "declined" ? command.awardedCents !== 0 || command.reports.length > 0 : command.awardedCents === 0) reject("Enter the funded amount and only the reports required by the award.", 400);
      if (new Set(command.reports.map(r => r.id)).size !== command.reports.length || command.reports.some(r => !leadExists(r.leadId))) reject("Every report needs a distinct ID and a current project-season lead.", 400);
      break;
    case "report":
      if (!decision?.reports.some(r => r.id === command.reportId) || commands.some(e => e.kind === "report" && e.reportId === command.reportId)) reject("Select an outstanding report on this grant.");
      if (!submitted || command.submitted < submitted.submitted || command.submitted > actualDate) reject("Enter an actual report date on or after application submission.", 400);
      if (decision.reports.find(r => r.id === command.reportId)?.leadId !== actor && !canDecide) reject("The report lead or a mentor must sign submission.", 403);
      break;
  }
  const packet = command.kind === "submit" ? desk.packets.find(p => p.id === command.packetId) : undefined;
  return { id, projectId, entries: [...entries, { command, operationId, at: new Date().toISOString(), actor, actorName: signer.name, ...(packet && { packet }) }] };
}
