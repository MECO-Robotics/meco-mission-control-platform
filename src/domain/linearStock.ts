import { z } from "zod";

// Store six decimal places in the material's catalog unit. Arithmetic uses integer ticks.
const scale = 1_000_000;
const ticks = (value: number) => Math.round(value * scale);
export const lengthValue = z.number().nonnegative().max(1_000_000).refine(value => ticks(value) / scale === value);
const positiveLength = lengthValue.refine(value => value > 0);
const mark = z.string().trim().min(1).max(60);
const key = z.string().regex(/^[a-zA-Z0-9_-]{8,100}$/);
const anchor = z.object({ movementId: z.string().nullable(), lastOperationId: key.nullable(), available: z.number().nullable().optional(), unit: z.string(), location: z.string() }).strict();
const base = z.object({ operationId: key, anchor }).strict();
const cutList = z.object({
  job: z.string().trim().min(1).max(100), kerf: lengthValue,
  parts: z.array(z.object({ label: mark, length: positiveLength, quantity: z.number().int().min(1).max(100) }).strict()).min(1).max(30),
}).strict().refine(list => list.parts.reduce((n, row) => n + row.quantity, 0) <= 200, "Plan up to 200 pieces at a time.");
export const layoutRequest = z.object({ anchor, list: cutList }).strict();
export const cutCommand = z.discriminatedUnion("type", [
  base.extend({ type: z.literal("measure"), mark, length: positiveLength }),
  base.extend({ type: z.literal("untrack"), pieceId: key, reason: z.string().trim().min(1).max(200) }),
  base.extend({ type: z.literal("cut"), list: cutList, measurementNote: z.string().trim().max(250).default(""), offcuts: z.array(z.object({ pieceId: key, length: lengthValue }).strict()).min(1).max(200) }),
]);
const stockPiece = z.object({ id: key, mark, length: positiveLength }).strict();
const cutPart = z.object({ label: mark, length: positiveLength }).strict();
const assignment = z.object({ piece: stockPiece, parts: z.array(cutPart), predicted: lengthValue }).strict();
export const linearStockRecord = z.object({
  id: key, materialId: z.string(), actorId: z.string(), at: z.iso.datetime(), command: cutCommand, allocation: z.array(assignment),
}).strict();
export type CutRecord = z.infer<typeof linearStockRecord>;
export type CutCommand = z.infer<typeof cutCommand>;
export type CutList = z.infer<typeof cutList>;
export type Piece = z.infer<typeof stockPiece>;

export function supportsLinearStock(unit: string) {
  return /^(mm|millimet(?:er|re)s?|cm|centimet(?:er|re)s?|m|met(?:er|re)s?|in|inch(?:es)?|ft|foot|feet)$/i.test(unit.trim());
}

export function availablePieces(history: readonly CutRecord[]) {
  const pieces = new Map<string, Piece>();
  for (const row of history) {
    const command = row.command;
    if (command.type === "measure") pieces.set(row.id, { id: row.id, mark: command.mark, length: command.length });
    else if (command.type === "untrack") pieces.delete(command.pieceId);
    else for (const offcut of command.offcuts) {
      const source = pieces.get(offcut.pieceId);
      if (source && offcut.length > 0) pieces.set(source.id, { ...source, length: offcut.length });
      else pieces.delete(offcut.pieceId);
    }
  }
  return [...pieces.values()];
}

// Cutting a whole remnant to length requires no separation or kerf.
export function planCuts(pieces: readonly Piece[], list: CutList, available = Infinity) {
  const parts = list.parts.flatMap(part => Array.from({ length: part.quantity }, () => ({ label: part.label, length: part.length })))
    .sort((a, b) => b.length - a.length);
  const kerf = ticks(list.kerf);
  const newBins = () => pieces.map(piece => ({ piece, remaining: ticks(piece.length), parts: [] as z.infer<typeof cutPart>[] }));
  type Bin = ReturnType<typeof newBins>[number];
  const cost = (bin: Bin, length: number) => bin.remaining === length ? length : length + kerf;
  function fitting(bins: Bin[], length: number) {
    return bins.filter(bin => bin.remaining >= cost(bin, length)).sort((a, b) => a.remaining - b.remaining);
  }
  function allocation(bins: Bin[]) {
    return bins.filter(bin => bin.parts.length).map(bin => ({ piece: bin.piece, parts: bin.parts, predicted: bin.remaining / scale }));
  }
  const greedy = newBins();
  const unplaced = [];
  for (const part of parts) {
    const length = ticks(part.length);
    const best = fitting(greedy, length)[0];
    if (!best) unplaced.push(part);
    else {
      best.remaining -= cost(best, length);
      best.parts.push(part);
    }
  }
  const budget = ticks(available);
  const greedyUse = greedy.reduce((sum, bin) => sum + ticks(bin.piece.length) - bin.remaining, 0);
  if (!unplaced.length && greedyUse <= budget) return { allocation: allocation(greedy), unplaced, searchLimited: false };
  // A bounded search recovers ordinary shop layouts where the tightest-fit choice strands a later part.
  const alternate = newBins();
  let remainingNodes = 25_000;
  function place(index: number, used: number): boolean {
    if (index === parts.length) return true;
    if (--remainingNodes <= 0) return false;
    const part = parts[index], length = ticks(part.length);
    const tried = new Set<number>();
    for (const bin of fitting(alternate, length)) {
      const before = bin.remaining;
      const nextUse = used + cost(bin, length);
      if (nextUse > budget || tried.has(before)) continue;
      tried.add(before);
      bin.remaining -= cost(bin, length);
      bin.parts.push(part);
      if (place(index + 1, nextUse)) return true;
      bin.parts.pop();
      bin.remaining = before;
      if (remainingNodes <= 0) break;
    }
    return false;
  }
  const smallList = parts.length <= 32 && alternate.length <= 24;
  if (smallList && place(0, 0)) return { allocation: allocation(alternate), unplaced: [], searchLimited: false };
  return { allocation: allocation(greedy), unplaced, searchLimited: !smallList || remainingNodes <= 0 };
}
