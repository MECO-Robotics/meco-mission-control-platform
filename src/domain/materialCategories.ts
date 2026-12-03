export const MATERIAL_CATEGORIES = [
  "metal",
  "plastic",
  "filament",
  "electronics",
  "hardware",
  "consumable",
  "tool",
  "other",
] as const;

export type MaterialCategory = (typeof MATERIAL_CATEGORIES)[number];
