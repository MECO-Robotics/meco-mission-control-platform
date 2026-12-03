import type { ReadonlyData } from "./types";
import { z } from "zod";
import { isDeepStrictEqual } from "node:util";

const id = z.string().trim().min(1).max(150);
const label = z.string().trim().min(1).max(80);
const note = z.string().trim().min(1).max(500);
const base = z.object({ operationId: id });
const action = base.extend({ packId: id, previousId: id });
export const batteryCommand = z.discriminatedUnion("kind", [
  base.extend({ kind: z.literal("register"), label }).strict(),
  action.extend({ kind: z.literal("checkout"), robot: label, eventId: id.optional() }).strict(),
  action.extend({ kind: z.literal("return") }).strict(),
  action.extend({ kind: z.literal("charging") }).strict(),
  action.extend({ kind: z.literal("charged") }).strict(),
  action.extend({ kind: z.literal("hold"), note }).strict(),
  action.extend({ kind: z.literal("clear"), note }).strict(),
  action.extend({ kind: z.literal("observe"), note, voltage: z.number().finite().nonnegative().optional() }).strict(),
]);
const entry = z.object({ actorId: id, actorName: z.string(), projectId: id, eventTitle: z.string().optional(), recordedAt: z.string().datetime(), command: batteryCommand }).strict();
export const packRecord = z.object({ id, teamId: id, label, history: z.array(entry).min(1) }).strict();
export type Pack = z.infer<typeof packRecord>;
export type BatteryCommand = z.infer<typeof batteryCommand>;

export function packState(pack: ReadonlyData<Pack>) {
  let charge: "unconfirmed" | "charging" | "charged" = "unconfirmed";
  let robot: string | null = null;
  let hold: string | null = null;
  for (const { command } of pack.history) {
    switch (command.kind) {
      case "charging": case "charged": charge = command.kind; break;
      case "checkout": robot = command.robot; charge = "unconfirmed"; break;
      case "return": robot = null; break;
      case "hold": hold = command.note; break;
      case "clear": hold = null; break;
    }
  }
  return { charge, robot, hold };
}
function conflict(message: string): never { throw Object.assign(new Error(message), { statusCode: 409 }); }

export function recordPackCommand(packs: Pack[], project: { id: string; teamId: string }, command: BatteryCommand,
  actor: { id: string; name: string }, canClear: boolean, recordedAt: string, events: readonly { id: string; title: string }[]) {
  const team = packs.filter(pack => pack.teamId === project.teamId);
  for (const pack of team) {
    const previous = pack.history.find(row => row.command.operationId === command.operationId);
    if (previous) {
      if (previous.actorId === actor.id && previous.projectId === project.id && isDeepStrictEqual(previous.command, command)) return packs;
      conflict("That operation was already used for another battery record.");
    }
  }
  const event = command.kind === "checkout" && command.eventId ? events.find(item => item.id === command.eventId) : undefined;
  if (command.kind === "checkout" && command.eventId && !event) conflict("Choose an event in this robot project.");
  const entry = { ...(event ? { eventTitle: event.title } : {}), actorId: actor.id, actorName: actor.name, projectId: project.id, recordedAt, command };
  if (command.kind === "register") {
    if (team.some(pack => pack.label.toLowerCase() === command.label.toLowerCase())) conflict("That pack label is already registered.");
    return [...packs, { id: command.operationId, teamId: project.teamId, label: command.label, history: [entry] }];
  }
  const pack = team.find(item => item.id === command.packId);
  if (!pack) throw Object.assign(new Error("Pack not found."), { statusCode: 404 });
  if (pack.history.at(-1)?.command.operationId !== command.previousId) conflict("This pack changed. Refresh the fleet first.");
  const state = packState(pack);
  if (command.kind === "checkout" && (state.hold || state.robot || state.charge !== "charged")) conflict("Only a charged, available pack can be checked out.");
  if (command.kind === "return" && !state.robot) conflict("This pack is already back.");
  if ((command.kind === "charged" || command.kind === "charging") && (state.robot || state.charge === command.kind)) conflict("Return the pack first or refresh its charge status.");
  if (command.kind === "hold" && state.hold) conflict("This pack already has a hold.");
  if (command.kind === "clear") {
    if (!canClear) throw Object.assign(new Error("A roster-linked mentor or administrator must clear a hold."), { statusCode: 403 });
    if (!state.hold) conflict("This pack has no hold.");
  }
  return packs.map(item => item === pack ? { ...pack, history: [...pack.history, entry] } : item);
}
