import { matchKey } from "./scoutingMatch";
import { frozenForm, metricId, validateMetricValues } from "./scoutingForm";
import { createHash } from "node:crypto";
import { isDeepStrictEqual } from "node:util";
import { z } from "zod";

const key = z.string().trim().min(1).max(120);
export const sheetKey = z.string().regex(/^[a-f0-9]{64}$/);
export const scoutStation = z.enum(["Red 1", "Red 2", "Red 3", "Blue 1", "Blue 2", "Blue 3"]);
export const scoutObservation = z.object({
  id: key, match: z.string().trim().min(1).max(50), team: z.number().int().min(1).max(99999),
  station: scoutStation.optional(), status: z.enum(["observed", "missed", "no-show"]), cycles: z.number().int().min(0).max(999).nullable(),
  note: z.string().trim().max(500),
  metrics: z.record(metricId,z.number().finite().min(-1e9).max(1e9)).optional(),
}).strict().refine(row => row.status === "observed" ? row.cycles !== null || Boolean(row.note) || Object.keys(row.metrics ?? {}).length > 0 : row.cycles === null,
  "Record cycles or notes for observed teams. Missed observations and no-shows have no cycle count.");
export const sheetImport = z.object({
  version: z.literal(1), eventId: key, token: sheetKey, observations: z.array(scoutObservation).min(1).max(200),
}).strict();
const stored = z.object({ data: scoutObservation, receivedAt: z.iso.datetime(), uploaderId: key, uploaderName: z.string() }).strict();
export const scoutingSheetRecord = z.object({
  id: key, eventId: key, scoutId: key, scoutName: z.string(), openedAt: z.iso.datetime(), form:frozenForm.optional(), entries: z.array(stored),
}).strict();
export type ScoutingSheet = z.infer<typeof scoutingSheetRecord>;
export type ScoutImport = z.infer<typeof sheetImport>;
export const scoutingObservationId = (sheet: string, row: string) => createHash("sha256").update(JSON.stringify([sheet, row])).digest("hex");
export const sheetId = (token: string) => createHash("sha256").update(token).digest("hex");



export function importScoutEntries(sheets: ScoutingSheet[], eventId: string, input: ScoutImport, uploader: { id: string; name: string }) {
  const sheet = sheets.find(row => row.id === sheetId(input.token) && row.eventId === eventId);
  if (input.eventId !== eventId || !sheet) throw Object.assign(new Error("This worksheet belongs to another event or workspace."), { statusCode: 400 });
  const entries = [...sheet.entries];
  const receivedAt = new Date().toISOString();
  const byId = new Map(entries.map(row => [row.data.id, row.data]));
  const observed = new Set<string>();
  const identity = (row: ScoutImport["observations"][number]) => row.team + ":" + matchKey(row.match);
  for (const other of sheets) {
    if (other.scoutId === sheet.scoutId && other.eventId === eventId) {
      for (const entry of other.entries) observed.add(identity(entry.data));
    }
  }
  for (const data of input.observations) {
    validateMetricValues(sheet.form,data.status,data.metrics);
    const prior = byId.get(data.id);
    if (prior && isDeepStrictEqual(prior, data)) continue;
    const key = identity(data);
    if (prior || observed.has(key)) {
      throw Object.assign(new Error("A different entry already exists for " + data.match + ", team " + data.team +
        ". No entries were imported. Correct or omit that row in the worksheet and export again."), { statusCode: 409 });
    }
    observed.add(key);
    byId.set(data.id, data);
    entries.push({ data, receivedAt, uploaderId: uploader.id, uploaderName: uploader.name });
  }
  return { saved: entries.length - sheet.entries.length, sheets: entries.length === sheet.entries.length ? sheets : sheets.map(row => row === sheet ? { ...sheet, entries } : row) };
}
