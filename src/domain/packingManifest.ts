import { z } from "zod";

const count = z.number().int().min(0).max(100_000);
const line = z.object({
  id: z.string().min(1).max(100),
  container: z.string().trim().min(1).max(120),
  item: z.string().trim().min(1).max(160),
  planned: count.min(1),
  packed: count,
  returned: count,
  consumed: count,
}).strict().refine(value => value.packed <= value.planned, "Packed quantity exceeds the plan.")
  .refine(value => value.returned + value.consumed <= value.packed, "Returned and consumed quantities exceed the packed quantity.");

const lines = z.array(line).max(500).refine(rows => new Set(rows.map(row => row.id)).size === rows.length, "Packing line IDs must be unique.");
export const packingUpdate = z.object({ revision: z.number().int().nonnegative(), lines }).strict();
export const packingRecord = packingUpdate.extend({ id: z.string().min(1) });
export type PackingManifest = z.infer<typeof packingRecord>;

export function isPackingMilestone(type: string) {
  return ["competition", "practice", "demo"].includes(type);
}

export function preservesPackedItems(current: PackingManifest["lines"], next: PackingManifest["lines"]) {
  const byId = new Map(next.map(line => [line.id, line]));
  return current.every(line => {
    if (!line.packed) return true;
    const updated = byId.get(line.id);
    return updated?.item === line.item && updated.container === line.container;
  });
}
