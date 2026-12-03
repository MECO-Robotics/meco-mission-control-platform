import { z } from "zod";
import type { ReadonlyData } from "./types";

const id = z.string().trim().min(1).max(120);
const units = z.number().finite().positive().max(1_000_000).refine(value => Number(value.toFixed(12)) === value);
const change = z.object({ operationId: id, quantity: units });
export const spareCommand = z.discriminatedUnion("kind", [
  change.extend({ kind: z.literal("reserve"), eventId: id, expiresOn: z.iso.date() }).strict(),
  change.extend({ kind: z.enum(["release", "consume"]), reservationId: id, previousId: id }).strict(),
]);
export type SpareCommand = z.infer<typeof spareCommand>;
export const spareRecord = z.object({
  id, materialId: id, unit: z.string(), eventId: id, eventTitle: z.string(), expiresOn: z.iso.date(),
  history: z.array(z.object({ actorId: id, actorName: z.string(), recordedAt: z.iso.datetime(), command: spareCommand }).strict()).min(1),
}).strict();
export type SpareRecord = z.infer<typeof spareRecord>;

export function remainingSpare(record: ReadonlyData<SpareRecord>) {
  return Number(record.history.reduce((sum, { command }) => sum + (command.kind === "reserve" ? command.quantity : -command.quantity), 0).toFixed(12));
}

export function heldSpares(records: readonly ReadonlyData<SpareRecord>[], materialId: string, today: string) {
  const sum = records.reduce((total, record) => total + (record.materialId === materialId && record.expiresOn >= today ? remainingSpare(record) : 0), 0);
  return Number(sum.toFixed(12));
}
