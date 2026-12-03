import type { ReadonlyData } from "./types";
import { z } from "zod";

const whole = z.number().int().min(0).max(Number.MAX_SAFE_INTEGER);
const identity = z.string().trim().min(1).max(120);
const start = z.object({
  kind: z.literal("start"), operationId: identity, quantity: whole.positive(),
  stages: z.array(z.string().trim().min(1).max(80)).min(1).max(16),
}).strict();
const movement = z.object({
  kind: z.literal("move"), operationId: identity, version: whole, stage: whole,
  source: z.enum(["waiting", "rework"]), advance: whole, rework: whole, scrap: whole,
  note: z.string().trim().max(300),
}).strict();
export const travelerCommand = z.discriminatedUnion("kind", [start, movement]);
type Command = z.infer<typeof travelerCommand>;
export const batchTravelerRecord = start.extend({
  history: z.array(movement.extend({ recordedAt: z.string().datetime(), actor: z.string().nullable() })),
});
export type BatchTraveler = z.infer<typeof batchTravelerRecord>;

export function travelerBalances(traveler: ReadonlyData<BatchTraveler>) {
  const stages = traveler.stages.map((name, i) => ({ name, waiting: i === 0 ? traveler.quantity : 0, rework: 0 }));
  let finished = 0;
  let scrapped = 0;
  for (const entry of traveler.history) {
    const station = stages[entry.stage];
    station[entry.source] -= entry.advance + entry.rework + entry.scrap;
    station.rework += entry.rework;
    scrapped += entry.scrap;
    if (entry.stage + 1 === stages.length) finished += entry.advance;
    else stages[entry.stage + 1].waiting += entry.advance;
  }
  return { stages, finished, scrapped };
}

function conflict(message: string): never {
  throw Object.assign(new Error(message), { statusCode: 409 });
}

export function applyTravelerCommand(current: BatchTraveler | undefined, command: Command, actor: string | null, quantity: number): BatchTraveler {
  if (command.kind === "start") {
    if (current) {
      if (current.operationId === command.operationId && current.quantity === command.quantity &&
          current.stages.length === command.stages.length && current.stages.every((name, i) => name === command.stages[i])) return current;
      return conflict("A traveler already exists for this task.");
    }
    if (command.quantity !== quantity) return conflict("The manufacturing batch quantity changed. Reload the task.");
    return { ...command, history: [] };
  }
  if (!current) return conflict("Start the batch traveler before moving parts.");
  const previous = current.history.find(entry => entry.operationId === command.operationId);
  if (previous) {
    if (previous.stage === command.stage && previous.version === command.version && previous.source === command.source &&
        previous.advance === command.advance && previous.rework === command.rework && previous.scrap === command.scrap && previous.note === command.note) return current;
    return conflict("This operation ID was already used for a different movement.");
  }
  if (command.operationId === current.operationId || current.history.length !== command.version) return conflict("The traveler changed. Refresh it before recording this movement.");
  const station = travelerBalances(current).stages[command.stage];
  const total = command.advance + command.rework + command.scrap;
  if (!station || !Number.isSafeInteger(total) || total < 1 || total > station[command.source]) return conflict("The movement exceeds the available pieces or is empty.");
  if (command.source === "rework" && command.rework > 0) return conflict("Reworked pieces can advance or be scrapped.");
  if ((command.rework || command.scrap) && !command.note) return conflict("Record why these pieces need rework or scrap.");
  return { ...current, history: [...current.history, { ...command, recordedAt: new Date().toISOString(), actor }] };
}
