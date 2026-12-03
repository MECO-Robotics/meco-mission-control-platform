import { isDeepStrictEqual } from "node:util";
import { z } from "zod";
import type { SnapshotView } from "./types";
import { isPackingMilestone } from "./packingManifest";
import { isActiveInSeason } from "./seasonMembership";

const id = z.string().trim().min(1).max(150);
const note = z.string().trim().min(1).max(600);
const command = z.object({ operationId: id });
const action = command.extend({ actionId: id, previousId: id });
export const retrospectiveCommand = z.discriminatedUnion("kind", [
  command
    .extend({
      kind: z.literal("open"),
      eventId: id,
      nextEventId: id,
      workLogId: id,
      logContext: z.string().trim().max(600),
      ownerId: id,
      issue: note,
      change: note,
      check: note,
    })
    .strict(),
  action
    .extend({
      kind: z.literal("implement"),
      evidence: note,
      lineId: id.nullable(),
      manifestRevision: z.number().int().nonnegative().nullable(),
    })
    .strict(),
  action
    .extend({
      kind: z.literal("verify"),
      outcome: z.enum(["effective", "recurred", "inconclusive"]),
      evidence: note,
    })
    .strict(),
  action
    .extend({
      kind: z.literal("reschedule"),
      reason: note,
      nextEventId: id,
      ownerId: id,
      change: note,
      check: note,
    })
    .strict(),
  action
    .extend({
      kind: z.literal("revise"),
      nextEventId: id,
      ownerId: id,
      change: note,
      check: note,
    })
    .strict(),
]);
export type RetroCommand = z.infer<typeof retrospectiveCommand>;
const eventRef = z
  .object({ id, title: z.string(), date: z.iso.date(), startAt: z.iso.datetime({offset:true,local:true}).nullable().optional() })
  .strict();
const manifestLine = z
  .object({
    id,
    container: z.string(),
    item: z.string(),
    planned: z.number(),
    packed: z.number(),
    revision: z.number(),
  })
  .strict();
const entry = z
  .object({
    command: retrospectiveCommand,
    actorId: id,
    actorName: z.string(),
    recordedAt: z.iso.datetime(),
    ownerName: z.string().optional(),
    target: eventRef.optional(),
    manifestLine: manifestLine.nullable().optional(),
  })
  .strict();
export const retrospectiveRecord = z
  .object({
    id,
    projectId: id,
    source: eventRef,
    workLog: z
      .object({
        id,
        taskTitle: z.string(),
        notes: z.string(),
        date: z.string().nullable(),
      })
      .strict(),
    history: z.array(entry).min(1),
  })
  .strict();
export type Retro = z.infer<typeof retrospectiveRecord>;

export function retrospectiveSheet(snapshot: SnapshotView, projectId: string) {
  const project = snapshot.projects.find((row) => row.id === projectId);
  if (!project)
    throw Object.assign(new Error("Project not found."), { statusCode: 404 });
  const crew = snapshot.members
    .filter(
      (row) =>
        isActiveInSeason(row, project.seasonId) &&
        ["student", "lead", "mentor", "admin"].includes(row.role),
    )
    .map(({ id, name }) => ({ id, name }));
  const tasks = new Map(
    snapshot.tasks
      .filter((row) => row.projectId === projectId)
      .map((row) => [row.id, row.title]),
  );
  const workLogs = snapshot.workLogs
    .filter(
      (row) => tasks.has(row.taskId) && row.recordType !== "reconstructed",
    )
    .map((row) => ({
      id: row.id,
      taskTitle: tasks.get(row.taskId)!,
      date: row.date,
      notes: row.notes,
    }));
  const events = snapshot.milestones
    .flatMap((row) => {
      const date = row.startAt?.slice(0, 10) ?? row.date;
      if (
        !date ||
        !/^\d{4}-\d{2}-\d{2}$/.test(date) ||
        !isPackingMilestone(row.type)
      )
        return [];
      if (
        !(row.projectIds.length
          ? row.projectIds.includes(projectId)
          : row.seasonId === project.seasonId)
      )
        return [];
      const manifest = snapshot.packingManifests?.find(
        (record) => record.id === row.id,
      );
      return [
        {
          id: row.id,
          title: row.title,
          date,
          startAt: row.startAt,
          endDate: row.endAt?.slice(0, 10) ?? date,
          revision: manifest?.revision ?? 0,
          lines: (manifest?.lines ?? []).map(
            ({ id, container, item, planned, packed }) => ({
              id,
              container,
              item,
              planned,
              packed,
            }),
          ),
        },
      ];
    })
    .sort((a, b) => a.date.localeCompare(b.date));
  return {
    crew,
    workLogs,
    events,
    seasonId: project.seasonId,
    actions: (snapshot.retrospectiveActions ?? []).filter(
      (row) => row.projectId === projectId,
    ),
  };
}

export function applyRetrospective(
  snapshot: SnapshotView,
  projectId: string,
  cmd: RetroCommand,
  actor: { id: string; name: string },
  lead: boolean,
): Retro {
  const fail = (message: string, statusCode = 409): never => {
    throw Object.assign(new Error(message), { statusCode });
  };
  const sheet = retrospectiveSheet(snapshot, projectId),
    all = snapshot.retrospectiveActions ?? [];
  const duplicate = all.find((row) =>
    row.history.some((item) => item.command.operationId === cmd.operationId),
  );
  if (duplicate) {
    const signed = duplicate.history.find(
      (row) => row.command.operationId === cmd.operationId,
    )!;
    if (
      duplicate.projectId === projectId &&
      signed.actorId === actor.id &&
      isDeepStrictEqual(signed.command, cmd)
    )
      return structuredClone(duplicate) as Retro;
    return fail("That operation was signed for a different action.");
  }
  const signed: z.infer<typeof entry> = {
    command: cmd,
    actorId: actor.id,
    actorName: actor.name,
    recordedAt: new Date().toISOString(),
  };
  const hasStarted = (event: (typeof sheet.events)[number]) =>
    event.startAt
      ? Date.parse(event.startAt) <= Date.parse(signed.recordedAt)
      : event.date <= signed.recordedAt.slice(0, 10);
  const reference = (event: (typeof sheet.events)[number]) => ({
    id: event.id,
    title: event.title,
    date: event.date,
    startAt: event.startAt,
  });
  function later(next: z.infer<typeof eventRef>, after: z.infer<typeof eventRef>) {
    return next.id !== after.id && (next.startAt && after.startAt
      ? Date.parse(next.startAt)>Date.parse(after.startAt)
      : next.date>after.date);
  }
  function plan(ownerId: string, nextEventId: string, after: z.infer<typeof eventRef>) {
    const next = sheet.events.find((row) => row.id === nextEventId),
      owner = sheet.crew.find((row) => row.id === ownerId);
    if (!next || !later(next,after) || !owner)
      return fail("Choose a later project event and an active season owner.");
    signed.ownerName = owner.name;
    signed.target = reference(next);
  }
  if (cmd.kind === "open") {
    const event = sheet.events.find((row) => row.id === cmd.eventId),
      log = sheet.workLogs.find((row) => row.id === cmd.workLogId);
    if (!event || !log || !hasStarted(event))
      return fail(
        "Choose a completed or underway event and an actual project work log.",
      );
    if (
      (!log.date || log.date < event.date || log.date > event.endDate) &&
      !cmd.logContext
    )
      return fail(
        "Explain how this background work log relates to the event observation.",
      );
    plan(cmd.ownerId, cmd.nextEventId, event);
    return {
      id: cmd.operationId,
      projectId,
      source: reference(event),
      workLog: log,
      history: [signed],
    };
  }
  const prior = sheet.actions.find((row) => row.id === cmd.actionId);
  if (!prior)
    return fail("Retrospective action not found in this project.", 404);
  const last = prior.history.at(-1)!;
  if (last.command.operationId !== cmd.previousId)
    return fail("The action changed. Refresh before signing.");
  const currentPlan = [...prior.history]
    .reverse()
    .find(
      (row) =>
        row.command.kind === "open" ||
        row.command.kind === "revise" ||
        row.command.kind === "reschedule",
    )!;
  const owner = currentPlan.command;
  if (
    owner.kind !== "open" &&
    owner.kind !== "revise" &&
    owner.kind !== "reschedule"
  )
    return fail("This action has no verification plan.");
  const target = sheet.events.find((row) => row.id === owner.nextEventId);
  const earliest =
    [...prior.history].reverse().find((row) => row.command.kind === "verify")
      ?.target ?? prior.source;
  if (cmd.kind === "reschedule") {
    if (last.command.kind === "verify")
      return fail(
        "Use the recorded verification outcome to plan the next check.",
      );
    if (actor.id !== owner.ownerId && !lead)
      return fail(
        "The owner or a lead must change the verification plan.",
        403,
      );
    if (
      owner.nextEventId === cmd.nextEventId &&
      owner.ownerId === cmd.ownerId &&
      owner.change === cmd.change &&
      owner.check === cmd.check
    )
      return fail("Change the event, owner, action or verification criterion.");
    plan(cmd.ownerId, cmd.nextEventId, earliest);
  } else if (cmd.kind === "revise") {
    if (last.command.kind !== "verify" || last.command.outcome === "effective")
      return fail("Revise a recurring or inconclusive result.");
    if (actor.id !== owner.ownerId && !lead)
      return fail(
        "The assigned owner or a team lead must revise this plan.",
        403,
      );
    plan(
      cmd.ownerId,
      cmd.nextEventId,
      last.target ?? currentPlan.target!,
    );
  } else if (!target || !later(target,earliest))
    return fail(
      "The verification event changed. Assign a new verification plan before signing.",
    );
  else if (cmd.kind === "implement") {
    if (
      last.command.kind !== "open" &&
      last.command.kind !== "revise" &&
      last.command.kind !== "reschedule"
    )
      return fail("Record implementation against an open plan.");
    if (actor.id !== owner.ownerId && !lead)
      return fail(
        "The assigned owner or a team lead must sign implementation.",
        403,
      );
    if (cmd.lineId !== null) {
      const line = target.lines.find((row) => row.id === cmd.lineId);
      if (!line || target.revision !== cmd.manifestRevision)
        return fail(
          "The target manifest changed. Refresh and check the packing line.",
        );
      signed.manifestLine = { ...line, revision: target.revision };
    } else if (cmd.manifestRevision !== null)
      return fail("Choose a manifest line or omit its revision.");
  } else if (cmd.kind === "verify") {
    if (last.command.kind !== "implement" || !hasStarted(target))
      return fail(
        "Verify an implemented change once its target event has begun.",
      );
    signed.target = reference(target);
    if (last.manifestLine) {
      const source = last.manifestLine,
        line = target.lines.find(
          (row) =>
            row.id === source.id &&
            row.item === source.item &&
            row.container === source.container,
        );
      if (
        cmd.outcome === "effective" &&
        (!line || line.packed < source.planned)
      )
        return fail(
          "The linked packing line has not reached its implementation quantity.",
        );
      signed.manifestLine = line
        ? { ...line, revision: target.revision }
        : null;
    }
  }
  return {
    ...(structuredClone(prior) as Retro),
    history: [...(structuredClone(prior.history) as Retro["history"]), signed],
  };
}
