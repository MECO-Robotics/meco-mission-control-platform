import { isDeepStrictEqual } from "node:util";
import { z } from "zod";
import type { ReadonlyData } from "./types";

const identifier = z.string().trim().min(1).max(150);
const team = z.number().int().positive().max(99999);
const role = z.string().trim().min(1).max(80);
const note = z.string().trim().min(1).max(400);
const revision = z.object({
  operationId: identifier,
  previousId: identifier.nullable(),
});
export const selectionCommand = z.discriminatedUnion("kind", [
  revision
    .extend({
      kind: z.literal("rank"),
      team,
      role,
      position: z.number().int().positive().max(1000),
      reason: note,
    })
    .strict(),
  revision
    .extend({ kind: z.literal("remove"), team, role, reason: note })
    .strict(),
  revision.extend({ kind: z.literal("focus"), role, reason: note }).strict(),
  revision
    .extend({
      kind: z.literal("invitation"),
      team,
      outcome: z.enum([
        "joinedUs",
        "joinedOther",
        "declinedUs",
        "declinedOther",
        "potentialCaptain",
        "captain",
      ]),
      alliance: z.string().trim().max(80),
      reason: note,
    })
    .strict(),
  revision
    .extend({ kind: z.literal("undo"), targetId: identifier, reason: note })
    .strict(),
]);
export type SelectionCommand = z.infer<typeof selectionCommand>;
export const selectionRecord = z
  .object({
    id: identifier,
    eventId: identifier,
    actorId: identifier,
    actorName: z.string(),
    at: z.iso.datetime(),
    command: selectionCommand,
  })
  .strict();
export type SelectionEntry = z.infer<typeof selectionRecord>;

export function selectionBoard(
  entries: readonly ReadonlyData<SelectionEntry>[],
  eventId: string,
) {
  const history = entries.filter((row) => row.eventId === eventId);
  const lists = new Map<string, { team: number; reason: string }[]>();
  const invitations = new Map<
    number,
    Extract<SelectionCommand, { kind: "invitation" }>
  >();
  const undone = new Set(
    history.flatMap(({ command }) =>
      command.kind === "undo" ? [command.targetId] : [],
    ),
  );
  let focus = "";
  for (const { command } of history) {
    if (command.kind === "rank" || command.kind === "remove") {
      const key = command.role.toLowerCase();
      const list = (lists.get(key) ?? []).filter(
        (row) => row.team !== command.team,
      );
      if (command.kind === "rank")
        list.splice(command.position - 1, 0, {
          team: command.team,
          reason: command.reason,
        });
      if (list.length) lists.set(key, list);
      else {
        lists.delete(key);
        if (focus === key) focus = "";
      }
    }
    if (command.kind === "focus") focus = command.role.toLowerCase();
    if (command.kind === "invitation" && !undone.has(command.operationId))
      invitations.set(command.team, command);
  }
  return {
    history,
    roles: Array.from(lists, ([role, ranked]) => ({ role, ranked })),
    invitations: [...invitations.values()],
    focus,
    previousId: history.at(-1)?.command.operationId ?? null,
  };
}

export function applySelection(
  entries: SelectionEntry[],
  eventId: string,
  command: SelectionCommand,
  actor: { id: string; name: string },
) {
  function fail(message: string): never {
    throw Object.assign(new Error(message), { statusCode: 409 });
  }
  const prior = entries.find(
    (row) => row.command.operationId === command.operationId,
  );
  if (prior) {
    if (
      prior.eventId === eventId &&
      prior.actorId === actor.id &&
      isDeepStrictEqual(prior.command, command)
    )
      return entries;
    fail("This action ID belongs to another selection decision.");
  }
  const board = selectionBoard(entries, eventId);
  if (command.previousId !== board.previousId)
    fail("The board changed. Refresh before recording this decision.");
  const list =
    "role" in command
      ? board.roles.find((row) => row.role === command.role.toLowerCase())
          ?.ranked
      : undefined;
  if (
    command.kind === "rank" &&
    command.position >
      (list ?? []).filter((row) => row.team !== command.team).length + 1
  )
    fail("Choose a position within this role list.");
  if (
    command.kind === "remove" &&
    !list?.some((row) => row.team === command.team)
  )
    fail("This team is absent from that role list.");
  if (command.kind === "focus" && !list?.length)
    fail("Rank a team for this role before selecting it.");
  if (command.kind === "invitation") {
    const current = board.invitations.find((row) => row.team === command.team);
    if (
      current &&
      current.outcome !== "potentialCaptain" &&
      !(
        ["declinedUs", "declinedOther"].includes(current.outcome) &&
        command.outcome === "captain"
      )
    )
      fail(
        "Correct the previous decision before recording another invitation for this team.",
      );
    if (
      ["joinedOther", "declinedOther"].includes(command.outcome) &&
      !command.alliance
    )
      fail("Identify the alliance that extended the invitation.");
  }
  if (
    command.kind === "undo" &&
    !board.invitations.some((row) => row.operationId === command.targetId)
  )
    fail("Only a team's current invitation outcome can be corrected.");
  return [
    ...entries,
    {
      id: command.operationId,
      eventId,
      actorId: actor.id,
      actorName: actor.name,
      at: new Date().toISOString(),
      command,
    },
  ];
}
