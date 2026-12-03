import { matchKey } from "./scoutingMatch";
import { z } from "zod";
import { isDeepStrictEqual } from "node:util";
import type { ReadonlyData } from "./types";
import { scoutStation, type ScoutingSheet } from "./scoutingSheet";

const key = z.string().trim().min(1).max(120);
const match = z.number().int().min(1).max(250);
export const coverageChange = z.object({
  operationId: key, previousId: key.nullable(), station: scoutStation, first: match, last: match,
  fromScout: key.nullable(), toScout: key.nullable(),
}).strict().refine(c => c.first <= c.last && c.fromScout !== c.toScout, "Choose a valid match range and different scouts.");
export const coverageRecord = z.object({
  id: key, eventId: key, actorId: key, actorName: z.string(), recordedAt: z.iso.datetime(), command: coverageChange,
  matches: z.array(match).min(1), toName: z.string().nullable(),
}).strict();
export type CoverageChange = z.infer<typeof coverageChange>;
export type Coverage = z.infer<typeof coverageRecord>;
type Slot = { station: z.infer<typeof scoutStation>; match: number; scoutId: string | null; scoutName: string | null;
  reports: { scoutId: string; scoutName: string; team: number; status: string }[] };

function slotKey(station: string, match: number) { return station + ":" + match; }

export function coverageView(history: readonly ReadonlyData<Coverage>[], sheets: readonly ReadonlyData<ScoutingSheet>[], eventId: string) {
  const changes = history.filter(change => change.eventId === eventId);
  const slots = new Map<string, Slot>();
  const assigned = new Map<string, Set<string>>();
  for (const { command, matches, toName } of changes) {
    for (const match of matches) {
      const key = slotKey(command.station, match);
      slots.set(key, { station: command.station, match, scoutId: command.toScout, scoutName: toName, reports: [] });
      if (command.toScout) {
        if (!assigned.has(key)) assigned.set(key, new Set());
        assigned.get(key)!.add(command.toScout);
      }
    }
  }
  for (const sheet of sheets) {
    if (sheet.eventId !== eventId) continue;
    for (const { data } of sheet.entries) {
      const match = /^q(\d+)$/.exec(matchKey(data.match));
      if (!data.station || !match) continue;
      const key = slotKey(data.station, Number(match[1]));
      if (assigned.get(key)?.has(sheet.scoutId)) {
        slots.get(key)!.reports.push({ scoutId: sheet.scoutId, scoutName: sheet.scoutName, team: data.team, status: data.status });
      }
    }
  }
  return { previousId: changes.at(-1)?.id ?? null, slots: [...slots.values()].map(slot => ({
    ...slot, complete: slot.reports.some(report => report.status === "observed" || report.status === "no-show"),
  })), changes };
}
export function changeCoverage(history: Coverage[], sheets: ScoutingSheet[], eventId: string, command: CoverageChange,
  crew: { id: string; name: string }[], actor: { id: string; name: string }, recordedAt: string) {
  const fail = (message: string): never => { throw Object.assign(new Error(message), { statusCode: 409 }); };
  const replay = history.find(change => change.id === command.operationId);
  if (replay) {
    if (replay.eventId === eventId && replay.actorId === actor.id && isDeepStrictEqual(replay.command, command)) return history;
    fail("This handoff ID already belongs to a different change.");
  }
  const view = coverageView(history, sheets, eventId);
  if (command.previousId !== view.previousId) fail("Coverage changed. Refresh and review the shift.");
  const to = crew.find(member => member.id === command.toScout);
  if (command.toScout && !to) fail("Choose an active event scout.");
  const matches: number[] = [];
  for (let match = command.first; match <= command.last; match++) {
    const slot = view.slots.find(row => row.match === match && row.station === command.station);
    if (slot?.complete) continue;
    if ((slot?.scoutId ?? null) !== command.fromScout) fail("The scout at " + command.station + " Q" + match + " differs from the selected handoff.");
    if (to && view.slots.some(row => row.match === match && row.station !== command.station && row.scoutId === to.id)) {
      fail(to.name + " is already covering another station in Q" + match + ".");
    }
    matches.push(match);
  }
  if (!matches.length) fail("All matches in this range already have reports.");
  return [...history, { id: command.operationId, eventId, actorId: actor.id, actorName: actor.name, recordedAt, command, matches, toName: to?.name ?? null }];
}
