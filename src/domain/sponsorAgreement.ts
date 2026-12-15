import { isDeepStrictEqual } from "node:util";
import { z } from "zod";
import { isActiveInSeason } from "./seasonMembership";
import type { Member, PlatformSnapshot } from "./types";

const key = z.string().regex(/^local-[a-f0-9]{32}$/);
const label = z.string().trim().min(1).max(160);
const note = z.string().trim().min(1).max(600);
const commitment = z.object({ id: key, title: label, due: z.iso.date(), party: z.enum(["team", "sponsor"]) }).strict();
export const canSignSponsorAgreement = (role: string) => ["student", "lead", "mentor", "admin"].includes(role);
const lead = z.object({ id: z.string().min(1), name: z.string().min(1) }).strict();
const period = z.object({
  projectId: z.string().min(1), sponsor: label, agreement: label, renewal: z.iso.date(), lead, commitments: z.array(commitment).max(80),
  previous: z.object({ id: key, projectId: z.string().min(1), agreement: label }).optional(),
  signedBy: lead, signedAt: z.iso.datetime(),
}).strict();
const cmd = z.discriminatedUnion("kind", [
  z.object({ kind: z.literal("open"), sponsor: label, agreement: label, renewal: z.iso.date(), leadId: label }).strict(),
  z.object({ kind: z.literal("promise"), commitment }).strict(),
  z.object({ kind: z.literal("complete"), id: key, completed: z.iso.date(), evidence: note }).strict(),
  z.object({ kind: z.literal("handoff"), leadId: label, note }).strict(),
  z.object({ kind: z.literal("accept"), note }).strict(),
  z.object({ kind: z.literal("withdraw"), note }).strict(),
  z.object({ kind: z.literal("renew"), nextId: key, projectId: label, agreement: label, renewal: z.iso.date(), leadId: label }).strict(),
]);
export const sponsorRequest = z.object({ id: key, operationId: key, revision: z.number().int().nonnegative(), command: cmd }).strict();
const entry = z.object({ operationId: key, command: cmd, signer: lead, at: z.iso.datetime(), incoming: lead.optional() }).strict();
export const sponsorRecord = z.object({ id: key, period, history: z.array(entry) }).strict();
export type SponsorAgreement = z.infer<typeof sponsorRecord>;
type Request = z.infer<typeof sponsorRequest>;
function reject(message: string, statusCode = 409): never { throw Object.assign(new Error(message), { statusCode }); }
const identity = ({id, name}: Pick<Member, "id" | "name">) => ({id, name});
export function sponsorState(record: SponsorAgreement) {
  let owner = record.period.lead;
  let incoming: typeof owner | undefined;
  let renewed = "";
  const commitments = record.period.commitments.map(c => ({ ...c, completed: "", evidence: "" }));
  for (const row of record.history) {
    const c = row.command;
    if (c.kind === "promise") commitments.push({ ...c.commitment, completed: "", evidence: "" });
    if (c.kind === "complete") {
      const item = commitments.find(item => item.id === c.id);
      if (item) Object.assign(item, { completed: c.completed, evidence: c.evidence });
    }
    if (c.kind === "handoff") incoming = row.incoming;
    if (c.kind === "accept" && incoming) { owner = incoming; incoming = undefined; }
    if (c.kind === "withdraw") incoming = undefined;
    if (c.kind === "renew") renewed = c.nextId;
  }
  return { owner, incoming, renewed, commitments };
}
export function sponsorDesk(state: PlatformSnapshot, projectId: string, actorId: string) {
  const project = state.projects.find(p => p.id === projectId && p.projectType !== "robot");
  if (!project) reject("Choose a non-robot project.", 404);
  const member = state.members.find(m => m.id === actorId && canSignSponsorAgreement(m.role) && isActiveInSeason(m, project.seasonId));
  if (!member) reject("Sign in with a roster membership for this project season.", 403);
  const destinations = state.projects.filter(p => p.teamId === project.teamId && p.projectType !== "robot" &&
    (p.id === projectId || (p.seasonId !== project.seasonId && isActiveInSeason(member, p.seasonId) &&
      (state.seasons.find(s => s.id === p.seasonId)?.startDate ?? "") > (state.seasons.find(s => s.id === project.seasonId)?.startDate ?? ""))));
  const agreements = state.sponsorAgreements ?? [];
  const summarize = (record: SponsorAgreement) => ({ ...record, ...sponsorState(record) });
  return {
    actor: member.id,
    targets: destinations.map(p => ({ id: p.id, name: p.name, leads: state.members.filter(m => canSignSponsorAgreement(m.role) && isActiveInSeason(m, p.seasonId)).map(identity) })),
    records: agreements.filter(record => record.period.projectId === projectId).map(record => {
      const previous = record.period.previous;
      const prior = previous && agreements.find(row => row.id === previous.id && row.period.projectId === previous.projectId &&
        row.history.some(entry => entry.command.kind === "renew" && entry.command.nextId === record.id && entry.command.projectId === projectId));
      return { ...summarize(record), ...(prior && { predecessor: summarize(prior) }) };
    }),
  };
}
export function applySponsorCommand(state: PlatformSnapshot, projectId: string, request: Request, actorId: string, mentor: boolean): SponsorAgreement[] {
  const desk = sponsorDesk(state, projectId, actorId);
  const signer = desk.targets.find(p => p.id === projectId)!.leads.find(m => m.id === actorId)!;
  const rows = state.sponsorAgreements ?? [];
  const {id, operationId, revision, command} = request;
  const record = rows.find(r => r.id === id);
  if (record && record.period.projectId !== projectId) reject("This agreement belongs to another project.");
  const history = record?.history ?? [];
  const prior = history.findIndex(e => e.operationId === operationId);
  if (prior >= 0) {
    const e = history[prior];
    if (e.signer.id === actorId && prior === revision && isDeepStrictEqual(e.command, command)) return rows;
    reject("That operation ID was already used for another action.");
  }
  if (history.length !== revision) reject("This agreement changed. Refresh before signing.");
  const signature = { operationId, command, signer, at: new Date().toISOString() };
  const findLead = (destination: string, member: string) => {
    const found = desk.targets.find(p => p.id === destination)?.leads.find(m => m.id === member);
    if (!found) reject("Choose a project and a lead from its season.");
    return found;
  };
  if (command.kind === "open") {
    if (record) reject("Agreement already exists.");
    const { sponsor, agreement, renewal, leadId } = command;
    return [...rows, {id, period: {projectId, sponsor, agreement, renewal, lead: findLead(projectId, leadId), commitments: [], signedBy: signer, signedAt: signature.at}, history: [signature]}];
  }
  if (!record) reject("Agreement was not found.", 404);
  const { owner, incoming, commitments, renewed } = sponsorState(record);
  if (renewed) reject("Use the renewed agreement to record new work.");
  let targetLead: typeof signer | undefined;
  let next: SponsorAgreement | undefined;
  if (command.kind === "accept") {
    if (incoming?.id !== actorId) reject("Only the incoming lead can accept this handoff.", 403);
  } else if (owner.id !== actorId && !mentor) reject("The current agreement lead or a mentor must sign.", 403);
  switch (command.kind) {
    case "withdraw":
      if (!incoming) reject("There is no pending handoff to withdraw.");
      break;
    case "promise":
      if (commitments.some(c => c.id === command.commitment.id) || commitments.length >= 80) reject("Choose a new commitment within the agreement limit.");
      break;
    case "complete":
      if (!commitments.some(c => c.id === command.id && !c.completed)) reject("This commitment is no longer outstanding.");
      if (command.completed > signature.at.slice(0, 10)) reject("Enter an actual completion date.", 400);
      break;
    case "handoff":
      targetLead = findLead(projectId, command.leadId);
      if (targetLead.id === owner.id) reject("Choose a different incoming lead.");
      break;
    case "renew": {
      if (incoming) reject("Complete the lead handoff before renewal.");
      if (command.renewal <= record.period.renewal || rows.some(r => r.id === command.nextId)) reject("Choose a later renewal date and a new agreement identity.");
      const carried = commitments.filter(c => !c.completed).map(({ id, title, due, party }) => ({ id, title, due, party }));
      next = { id: command.nextId, period: { projectId: command.projectId, sponsor: record.period.sponsor, agreement: command.agreement, renewal: command.renewal,
        lead: findLead(command.projectId, command.leadId), previous: { id, projectId, agreement: record.period.agreement }, signedBy: signer, signedAt: signature.at, commitments: carried }, history: [] };
      break;
    }
  }
  const updated = { ...record, history: [...history, { ...signature, ...(targetLead && { incoming: targetLead }) }] };
  return [...rows.map(r => r.id === id ? updated : r), ...(next ? [next] : [])];
}
