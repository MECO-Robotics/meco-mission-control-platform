import { z } from "zod";

const key = z.string().trim().min(1).max(120);
const quantity = z.number().finite().min(0).max(1_000_000_000).refine(n => Number(n.toFixed(12)) === n, "Use at most twelve decimal places.");
export const countObservation = z.object({
  operationId: key, previousMovementId: z.string().min(1).nullable(), previousCountId: key.nullable(),
  location: z.string(), unit: z.string(), countedQuantity: quantity, note: z.string().trim().max(500).default(""),
}).strict();
export const physicalCountRecord = z.object({
  id: key, materialId: z.string().min(1), observation: countObservation, expectedQuantity: z.number().finite().nullable(),
  observedAt: z.iso.datetime(), counterId: z.string().min(1), approval: z.object({ at: z.iso.datetime(), reviewerId: z.string() }).nullable(),
}).strict();
export type PhysicalCount = z.infer<typeof physicalCountRecord>;
export type CountObservation = z.infer<typeof countObservation>;
