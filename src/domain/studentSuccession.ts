import { isDeepStrictEqual } from "node:util";
import { z } from "zod";
import { isActiveInSeason } from "./seasonMembership";
import type { SnapshotView } from "./types";

const id = z.string().trim().min(1).max(150);
const note = z.string().trim().min(1).max(600);
const open = z.object({ operationId: id });
const update = open.extend({ handoffId: id, previousId: id });
export const successionCommand = z.discriminatedUnion("kind", [
  open
    .extend({
      kind: z.literal("plan"),
      fromSeasonId: id,
      outgoingId: id,
      successorId: id,
      duty: note,
      procedure: note,
      criterion: note,
      exception: z.string().trim().max(600),
    })
    .strict(),
  update
    .extend({
      kind: z.literal("demonstrate"),
      proof: z.enum(["observed", "stock-count", "work-log"]),
      sourceId: id.nullable(),
      evidence: note,
    })
    .strict(),
  update
    .extend({
      kind: z.literal("assess"),
      outcome: z.enum(["practice", "transfer"]),
      observation: note,
    })
    .strict(),
  update
    .extend({ kind: z.literal("replace"), successorId: id, reason: note })
    .strict(),
  update.extend({ kind: z.literal("cancel"), reason: note }).strict(),
  update.extend({ kind: z.literal("resolve"), resolution: note }).strict(),
]);
export type SuccessionCommand = z.infer<typeof successionCommand>;
const signer = z.object({ id, name: z.string() });
const entry = z.object({
  command: successionCommand,
  actor: signer,
  at: z.iso.datetime(),
  successor: signer.optional(),
  proofLabel: z.string().optional(),
});
export const successionRecord = z
  .object({
    id,
    seasonId: id,
    fromSeasonId: id,
    outgoing: signer,
    duty: note,
    history: z.array(entry).min(1),
  })
  .strict();
export type Succession = z.infer<typeof successionRecord>;
type Handoff = NonNullable<SnapshotView["studentHandoffs"]>[number];
const studentRoles = ["lead", "student"];
const staff = ["admin", "mentor", "lead", "student"];
export function successionState(row: Handoff) {
  const plan = row.history[0].command;
  if (plan.kind !== "plan") throw new Error("Handoff has no plan.");
  const last = row.history.at(-1)!.command;
  const successor = [...row.history]
    .reverse()
    .find((e) => e.successor)?.successor;
  if (!successor) throw new Error("Handoff needs a student successor.");
  const transferred = row.history.some(
    (e) => e.command.kind === "assess" && e.command.outcome === "transfer",
  );
  const canceled = last.kind === "cancel";
  const pendingException =
    Boolean(plan.exception) &&
    !row.history.some((e) => e.command.kind === "resolve");
  return {
    successor,
    transferred,
    canceled,
    pendingException,
    awaitingAssessment: last.kind === "demonstrate",
  };
}
export function successionSheet(snapshot: SnapshotView, seasonId: string) {
  if (!snapshot.seasons.some((s) => s.id === seasonId))
    throw Object.assign(new Error("Receiving season unavailable."), {
      statusCode: 404,
    });
  const crew = snapshot.members.filter(
    (m) => staff.includes(m.role) && isActiveInSeason(m, seasonId),
  );
  const previousSeasons = snapshot.seasons.filter((s) => {
    const target = snapshot.seasons.find((t) => t.id === seasonId)!;
    return (
      s.id === target.id ||
      Boolean(
        s.startDate && target.startDate && s.startDate <= target.startDate,
      )
    );
  });
  const former = snapshot.members
    .filter((m) => staff.includes(m.role))
    .map((m) => ({
      id: m.id,
      name: m.name,
      seasons: previousSeasons
        .filter((s) => isActiveInSeason(m, s.id))
        .map((s) => s.id),
    }));
  const projects = new Set(
    snapshot.projects.filter((p) => p.seasonId === seasonId).map((p) => p.id),
  );
  const tasks = new Map(
    snapshot.tasks
      .filter((t) => projects.has(t.projectId))
      .map((t) => [t.id, t.title]),
  );
  const proofs = [
    ...snapshot.workLogs
      .filter(
        (l) =>
          l.recordType !== "reconstructed" && l.date && tasks.has(l.taskId),
      )
      .map((l) => ({
        kind: "work-log",
        id: l.id,
        label: tasks.get(l.taskId) + " · " + l.date + " · " + l.notes,
        date: l.date!,
        people: l.participantIds,
      })),
    ...(snapshot.physicalCounts ?? [])
      .filter((c) => c.approval)
      .map((c) => ({
        kind: "stock-count",
        id: c.id,
        label:
          (snapshot.materials.find((m) => m.id === c.materialId)?.name ??
            c.materialId) +
          " · counted " +
          c.observation.countedQuantity +
          " " +
          c.observation.unit +
          " · " +
          c.observation.location +
          " · approved " +
          c.approval!.at,
        date: c.observedAt,
        people: [c.counterId],
      })),
  ];
  return {
    crew,
    former,
    previousSeasons,
    proofs,
    handoffs: (snapshot.studentHandoffs ?? []).filter(
      (r) => r.seasonId === seasonId,
    ),
  };
}

export function applySuccession(
  snapshot: SnapshotView,
  seasonId: string,
  cmd: SuccessionCommand,
  actor: { id: string; name: string },
  manager: boolean,
): Succession {
  function fail(message: string, statusCode = 409): never {
    throw Object.assign(new Error(message), { statusCode });
  }
  const sheet = successionSheet(snapshot, seasonId);
  const all = snapshot.studentHandoffs ?? [];
  const replay = all.find((r) =>
    r.history.some((e) => e.command.operationId === cmd.operationId),
  );
  if (replay) {
    const prior = replay.history.find(
      (e) => e.command.operationId === cmd.operationId,
    )!;
    if (
      replay.seasonId === seasonId &&
      prior.actor.id === actor.id &&
      isDeepStrictEqual(prior.command, cmd)
    )
      return structuredClone(replay) as Succession;
    return fail("This signature already identifies a different handoff entry.");
  }
  const signed: z.infer<typeof entry> = {
    command: cmd,
    actor,
    at: new Date().toISOString(),
  };
  function successor(id: string, outgoing: string) {
    const member = sheet.crew.find(
      (m) => m.id === id && studentRoles.includes(m.role),
    );
    if (!member || member.id === outgoing)
      return fail("Choose a different student active in the receiving season.");
    return { id: member.id, name: member.name };
  }
  if (cmd.kind === "plan") {
    if (!manager)
      return fail(
        "A receiving-season lead or mentor must open this handoff.",
        403,
      );
    const outgoing = sheet.former.find(
      (m) => m.id === cmd.outgoingId && m.seasons.includes(cmd.fromSeasonId),
    );
    if (!outgoing)
      return fail("Choose a responsibility holder from the source season.");
    const dutyKey = (v: string) => v.trim().replace(/\s+/g, " ").toLowerCase();
    const previous = [...all]
      .reverse()
      .find(
        (h) =>
          (h.seasonId===seasonId || h.seasonId===cmd.fromSeasonId || h.fromSeasonId===cmd.fromSeasonId) &&
          dutyKey(h.duty) === dutyKey(cmd.duty) && !successionState(h).canceled,
      );
    if (previous) {
      const state = successionState(previous);
      if (!state.transferred)
        return fail(
          "Finish or cancel the current nomination for this responsibility.",
        );
      if (state.successor.id !== outgoing.id || cmd.fromSeasonId !== previous.seasonId)
        return fail(
          "Start the next handoff from the duty’s current holder and their receiving season.",
        );
      if (state.pendingException)
        return fail(
          "Resolve the carried exception before beginning a further transfer.",
        );
    }
    signed.successor = successor(cmd.successorId, outgoing.id);
    return {
      id: cmd.operationId,
      seasonId,
      fromSeasonId: cmd.fromSeasonId,
      outgoing: { id: outgoing.id, name: outgoing.name },
      duty: cmd.duty,
      history: [signed],
    };
  }
  const row = sheet.handoffs.find((r) => r.id === cmd.handoffId);
  if (!row || row.history.at(-1)?.command.operationId !== cmd.previousId)
    return fail("The duty changed. Refresh before signing.");
  const state = successionState(row);
  if (state.canceled) return fail("This handoff was canceled.");
  if (state.transferred && cmd.kind !== "resolve")
    return fail("The responsibility already transferred.");
  if (cmd.kind === "replace" || cmd.kind === "cancel") {
    if (!manager)
      return fail(
        "A receiving-season lead or mentor must change the nomination.",
        403,
      );
    if (cmd.kind === "replace") {
      if (cmd.successorId === state.successor.id)
        return fail("Choose a new nominee.");
      signed.successor = successor(cmd.successorId, row.outgoing.id);
    }
  } else if (cmd.kind === "demonstrate") {
    if (
      actor.id !== state.successor.id ||
      !sheet.crew.some(
        (m) => m.id === actor.id && studentRoles.includes(m.role),
      )
    )
      return fail(
        "The nominated student must sign their own demonstration.",
        403,
      );
    if (state.awaitingAssessment)
      return fail("A witness must assess the previous demonstration.");
    if (cmd.proof === "observed") {
      if (cmd.sourceId !== null)
        return fail("An observed demonstration is signed in person.");
    } else {
      const proof = sheet.proofs.find(
        (p) =>
          p.id === cmd.sourceId &&
          p.kind === cmd.proof &&
          p.people.includes(actor.id),
      );
      const practiceStart = [...row.history]
        .reverse()
        .find((e) => e.successor || e.command.kind==="assess")!.at;
      if (
        !proof ||
        row.history.some(e=>e.command.kind==="demonstrate" && e.command.proof===cmd.proof && e.command.sourceId===cmd.sourceId) ||
        (cmd.proof === "work-log"
          ? proof.date < practiceStart.slice(0, 10) ||
            proof.date > signed.at.slice(0, 10)
          : Date.parse(proof.date) < Date.parse(practiceStart) ||
            Date.parse(proof.date) > Date.parse(signed.at))
      )
        return fail(
          "Choose new work by the nominee for this attempt or describe an observed demonstration.",
        );
      signed.proofLabel = proof.label;
    }
  } else if (cmd.kind === "assess") {
    if (!state.awaitingAssessment)
      return fail("A signed demonstration must precede assessment.");
    if (
      actor.id === state.successor.id ||
      (!manager && actor.id !== row.outgoing.id)
    )
      return fail(
        "The outgoing holder or a separate receiving-season lead must witness the demonstration.",
        403,
      );
    if (
      !sheet.crew.some(
        (m) => m.id === state.successor.id && studentRoles.includes(m.role),
      )
    )
      return fail("Nominate an active student before transfer.");
  } else if (
    !state.transferred ||
    !state.pendingException ||
    (actor.id !== state.successor.id && !manager)
  )
    return fail(
      "The new holder or a receiving-season lead can resolve the transferred exception.",
      403,
    );
  const result = structuredClone(row) as Succession;
  result.history.push(signed);
  return result;
}
