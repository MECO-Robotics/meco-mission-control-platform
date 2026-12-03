import { z } from "zod";
import type { ReadonlyData, Milestone, SnapshotView } from "./types";
import { isActiveInSeason } from "./seasonMembership";

const id = z.string().trim().min(1).max(150);
const label = z.string().trim().min(1).max(120);
const note = z.string().trim().min(1).max(600);
const start = z.object({
  kind: z.literal("start"), operationId: id, match: label,
  checks: z.array(label).min(1).max(40).refine(values => new Set(values.map(value => value.toLowerCase())).size === values.length, "Use distinct check names."),
}).strict();
const action = z.object({
  kind: z.enum(["pass", "fail", "reassign", "repair", "verify", "reject"]), operationId: id,
  matchId: id, check: z.number().int().min(0).max(39), previousId: id.nullable(),
  note: note.optional(), assigneeId: id.optional(),
}).strict();
export const turnaroundCommand = z.union([start, action]);
const signature = { actorId: id, actorName: z.string(), recordedAt: z.string().datetime() };
const entry = action.extend({ ...signature, assigneeName: z.string().optional() });
const round = start.extend({ ...signature, history: z.array(entry) });
export const turnaroundRecord = z.object({ id, rounds: z.array(round) }).strict();
export type Turnaround = z.infer<typeof turnaroundRecord>;
type Command = z.infer<typeof turnaroundCommand>;
type Crew = { id: string; name: string };

export function turnaroundCrew(snapshot: SnapshotView, milestoneId: string) {
  const event = snapshot.milestones.find(item => item.id === milestoneId);
  if (!event) throw Object.assign(new Error("Competition milestone not found."), { statusCode: 404 });
  if (!isRobotCompetition(snapshot, event)) throw Object.assign(new Error("Choose a robot competition milestone."), { statusCode: 400 });
  const seasonId = event.seasonId ?? snapshot.projects.find(item => event.projectIds.includes(item.id))?.seasonId;
  return snapshot.members.filter(member => seasonId && isActiveInSeason(member, seasonId) &&
    ["student", "lead", "mentor", "admin"].includes(member.role)).map(({ id, name }) => ({ id, name }));
}

export function isRobotCompetition(snapshot: SnapshotView, event: Pick<ReadonlyData<Milestone>, "type" | "seasonId" | "projectIds">) {
  return event.type === "competition" && snapshot.projects.some(project => project.projectType === "robot" &&
    (event.projectIds.length ? event.projectIds.includes(project.id) : project.seasonId === event.seasonId));
}

function conflict(message: string): never {
  throw Object.assign(new Error(message), { statusCode: 409 });
}

export function applyTurnaround(record: Turnaround, command: Command, actor: Crew, crew: Crew[], time: string): Turnaround {
  const signature = { actorId: actor.id, actorName: actor.name, recordedAt: time };
  for (const round of record.rounds) {
    const prior = round.operationId === command.operationId ? round : round.history.find(row => row.operationId === command.operationId);
    if (!prior) continue;
    if (prior.actorId === actor.id && Object.keys(command).every(key => JSON.stringify(Reflect.get(command, key)) === JSON.stringify(Reflect.get(prior, key))) &&
        ("note" in command || !("note" in prior)) && ("assigneeId" in command || !("assigneeId" in prior))) return record;
    return conflict("This operation already recorded a different inspection action.");
  }
  if (command.kind === "start") {
    if (record.rounds.some(round => round.match.toLowerCase() === command.match.toLowerCase())) return conflict("That match already has an inspection.");
    return { ...record, rounds: [...record.rounds, { ...command, ...signature, history: [] }] };
  }
  const round = record.rounds.find(item => item.operationId === command.matchId);
  if (!round?.checks[command.check]) return conflict("This check is unavailable. Refresh the inspection.");
  if (command.kind === "pass") {
    const name = round.checks[command.check].toLowerCase();
    const unresolved = record.rounds.find(other => {
      if (other.operationId === round.operationId) return false;
      const index = other.checks.findIndex(label => label.toLowerCase() === name);
      if (index < 0) return false;
      const last = other.history.filter(entry => entry.check === index).at(-1);
      return last && !["pass", "verify"].includes(last.kind);
    });
    if (unresolved) return conflict("Resolve the open defect in " + unresolved.match + " before signing this check.");
  }
  const previous = round.history.filter(item => item.check === command.check).at(-1);
  if ((previous?.operationId ?? null) !== command.previousId) return conflict("Another crew member updated this check. Refresh it first.");
  const failed = previous && ["fail", "reassign", "reject"].includes(previous.kind);
  const allows = command.kind === "pass" ? !previous :
    command.kind === "fail" ? !previous || previous.kind === "pass" || previous.kind === "verify" :
    command.kind === "reassign" || command.kind === "repair" ? Boolean(failed) : previous?.kind === "repair";
  if (!allows) return conflict("This action does not follow the current inspection state.");
  if (command.kind === "repair" && previous?.assigneeId !== actor.id) return conflict("The assigned crew member must record the repair.");
  if ((command.kind === "verify" || command.kind === "reject") && previous?.actorId === actor.id) return conflict("Another crew member must recheck the repair.");
  const needsAssignment = ["fail", "reassign", "reject"].includes(command.kind);
  const assignee = crew.find(member => member.id === command.assigneeId);
  if (needsAssignment !== Boolean(command.assigneeId) || (needsAssignment && !assignee)) return conflict("Assign failed checks to a current competition crew member.");
  if (command.kind !== "pass" && !command.note) return conflict("Record the observation or work performed.");
  const signed = { ...command, ...signature, ...(assignee ? { assigneeName: assignee.name } : {}) };
  return { ...record, rounds: record.rounds.map(item => item !== round ? item : { ...round, history: [...round.history, signed] }) };
}
