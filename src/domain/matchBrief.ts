import { isDeepStrictEqual } from "node:util";
import { z } from "zod";
import { matchKey } from "./scoutingSheet";
import type { ReadonlyData } from "./types";

const id = z.string().trim().min(1).max(150);
const note = z.string().trim().min(1).max(500);
const team = z.number().int().min(1).max(99999);
const base = z.object({ operationId: id, briefId: id, previousId: id });
export const briefCommand = z.discriminatedUnion("kind", [
  z
    .object({
      kind: z.literal("start"),
      operationId: id,
      match: id,
      alliance: z.enum(["Red", "Blue"]),
      teams: z.tuple([team, team, team]),
      positions: z.tuple([note, note, note]),
    })
    .strict(),
  base
    .extend({
      kind: z.literal("propose"),
      team,
      start: z.number().int().min(0).max(2),
      opening: note,
      role: note,
      contingency: note,
    })
    .strict(),
  base
    .extend({ kind: z.literal("confirm"), team, contact: note, method: note })
    .strict(),
  base.extend({ kind: z.literal("issue"), queueNote: note }).strict(),
  base
    .extend({
      kind: z.literal("replace"),
      team,
      replacement: team,
      reason: note,
    })
    .strict(),
  base.extend({ kind: z.literal("reopen"), reason: note }).strict(),
]);
export type BriefCommand = z.infer<typeof briefCommand>;
const entry = z
  .object({
    command: briefCommand,
    actorId: id,
    actorName: z.string(),
    at: z.iso.datetime(),
  })
  .strict();
export const briefRecord = z
  .object({
    id,
    eventId: id,
    match: id,
    alliance: z.enum(["Red", "Blue"]),
    history: z.array(entry).min(1),
  })
  .strict();
export type MatchBrief = z.infer<typeof briefRecord>;

export function briefState(brief: ReadonlyData<MatchBrief>, through?: string) {
  const plans = new Map<number, Extract<BriefCommand, { kind: "propose" }>>();
  const confirmations = new Map<
    number,
    {
      team: number;
      contact: string;
      method: string;
      actorName: string;
      at: string;
    }
  >();
  let positions: string[] = [];
  let teams: number[] = [],
    issuedId: string | null = null,
    queueNote = "";
  for (const row of brief.history) {
    const cmd = row.command;
    if (cmd.kind === "start") {
      teams = [...cmd.teams];
      positions = [...cmd.positions];
    }
    if (cmd.kind === "propose") {
      plans.set(cmd.team, cmd);
      confirmations.clear();
    }
    if (cmd.kind === "confirm")
      confirmations.set(cmd.team, {
        team: cmd.team,
        contact: cmd.contact,
        method: cmd.method,
        actorName: row.actorName,
        at: row.at,
      });
    if (cmd.kind === "issue") {
      issuedId = cmd.operationId;
      queueNote = cmd.queueNote;
    }
    if (cmd.kind === "replace" || cmd.kind === "reopen") {
      issuedId = null;
      queueNote = "";
      confirmations.clear();
      if (cmd.kind === "replace") {
        teams = teams.map((n) => (n === cmd.team ? cmd.replacement : n));
        plans.delete(cmd.team);
      }
    }
    if (cmd.operationId === through) break;
  }
  const locations = new Map<number, number[]>();
  for (const plan of plans.values()) {
    const key = plan.start;
    const same = locations.get(key) ?? [];
    same.push(plan.team);
    locations.set(key, same);
  }
  return {
    teams,
    positions,
    plans: [...plans.values()],
    confirmations: [...confirmations.values()],
    conflicts: [...locations.values()].filter((row) => row.length > 1),
    issuedId,
    queueNote,
  };
}

export function applyBrief(
  briefs: MatchBrief[],
  eventId: string,
  cmd: BriefCommand,
  actor: { id: string; name: string },
  lead: boolean,
) {
  function fail(message: string, statusCode = 409): never {
    throw Object.assign(new Error(message), { statusCode });
  }
  const replay = briefs.find((b) =>
    b.history.some((row) => row.command.operationId === cmd.operationId),
  );
  if (replay) {
    const row = replay.history.find(
      (e) => e.command.operationId === cmd.operationId,
    )!;
    if (
      replay.eventId === eventId &&
      row.actorId === actor.id &&
      isDeepStrictEqual(row.command, cmd)
    )
      return briefs;
    fail("This operation belongs to another match brief entry.");
  }
  if (!lead && !["propose", "confirm"].includes(cmd.kind))
    fail(
      "A drive lead, mentor or administrator must set the lineup or issue a brief.",
      403,
    );
  const signed = {
    command: cmd,
    actorId: actor.id,
    actorName: actor.name,
    at: new Date().toISOString(),
  };
  if (cmd.kind === "start") {
    if (
      new Set(
        cmd.positions.map((pos) => pos.toLowerCase().replace(/\s+/g, " ")),
      ).size !== 3
    )
      fail("Name three distinct shared starting positions.");
    if (new Set(cmd.teams).size !== 3) fail("Choose three distinct teams.");
    if (
      briefs.some(
        (b) =>
          b.eventId === eventId &&
          matchKey(b.match) === matchKey(cmd.match) &&
          b.alliance === cmd.alliance,
      )
    )
      fail("This match and alliance already have a brief.");
    return [
      ...briefs,
      {
        id: cmd.operationId,
        eventId,
        match: cmd.match,
        alliance: cmd.alliance,
        history: [signed],
      },
    ];
  }
  const brief = briefs.find(
    (b) => b.id === cmd.briefId && b.eventId === eventId,
  );
  if (!brief) return fail("Match brief not found.", 404);
  if (brief.history.at(-1)?.command.operationId !== cmd.previousId)
    fail("The plan changed. Refresh before signing.");
  const state = briefState(brief);
  if ("team" in cmd && !state.teams.includes(cmd.team))
    fail("Choose a team in this lineup.");
  if (state.issuedId && !["replace", "reopen"].includes(cmd.kind))
    fail("Reopen the issued brief before changing the plan.");
  if (cmd.kind === "replace" && state.teams.includes(cmd.replacement))
    fail("Replacement must be a different team outside this lineup.");
  if (cmd.kind === "reopen" && !state.issuedId)
    fail("This brief is already open.");
  if (cmd.kind === "confirm") {
    if (state.plans.length !== 3 || state.conflicts.length)
      fail(
        "Record three distinct starts before collecting team confirmations.",
      );
    if (state.confirmations.some((c) => c.team === cmd.team))
      fail("This team's current agreement is already recorded.");
  }
  if (
    cmd.kind === "issue" &&
    (state.confirmations.length !== 3 || state.conflicts.length)
  )
    fail(
      "Resolve starting conflicts and record agreement from each team before issuing.",
    );
  return briefs.map((b) =>
    b === brief ? { ...b, history: [...b.history, signed] } : b,
  );
}
