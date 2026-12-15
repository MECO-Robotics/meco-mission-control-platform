import { isDeepStrictEqual } from "node:util";
import { z } from "zod";
import type { SnapshotView } from "./types";
import { isActiveInSeason } from "./seasonMembership";

const id = z.string().trim().min(1).max(150);
const note = z.string().trim().min(1).max(600);
const millis = z.number().int().min(0).max(86_400_000);
const start = z.object({ operationId: id });
const update = start.extend({ reviewId: id, previousId: id });
export const driveCommand = z.discriminatedUnion("kind", [
  start
    .extend({
      kind: z.literal("align"),
      label: note,
      videoRef: note,
      logRef: note,
      syncEvent: note,
      videoAnchorMs: millis,
      logAnchorMs: millis,
    })
    .strict(),
  update
    .extend({
      kind: z.literal("mark"),
      videoMs: millis,
      logMs: millis,
      videoObservation: note,
      logEvent: note,
    })
    .strict(),
  update
    .extend({
      kind: z.literal("decision"),
      markerIds: z.array(id).min(1).max(50),
      change: note,
      criterion: note,
    })
    .strict(),
  update
    .extend({
      kind: z.literal("check"),
      trialReportId: id,
      trialIndex: z.number().int().nonnegative().max(199),
      outcome: z.enum(["supported", "not-supported", "inconclusive"]),
      reason: note,
    })
    .strict(),
]);
export type DriveCommand = z.infer<typeof driveCommand>;
const entry = z
  .object({
    at: z.iso.datetime(),
    actorId: id,
    actorName: z.string(),
    command: driveCommand,
    // Reports already in the register cannot establish a subsequent drive trial.
    priorPracticeIds: z.array(z.string()).optional(),
    trial: z
      .object({
        reportId: id,
        reportTitle: z.string(),
        recordedAt: z.string(),
        drill: z.string(),
        setup: z.string(),
        metric: z.string(),
        unit: z.string(),
        value: z.number(),
      })
      .strict()
      .optional(),
  })
  .strict();
export const driveReview = z
  .object({
    id,
    projectId: id,
    sourceId: id,
    sourceTitle: z.string(),
    history: z.array(entry).min(1),
  })
  .strict();
export type DriveReview = z.infer<typeof driveReview>;

export function driveEvidenceSheet(snapshot: SnapshotView, sourceId: string) {
  const source = snapshot.teamReports.find(
    (row) =>
      row.id === sourceId &&
      row.status !== "draft" &&
      (row.reportType === "competition" || row.reportType === "practice"),
  );
  const project = snapshot.projects.find(
    (row) => row.id === source?.projectId && row.projectType === "robot",
  );
  if (!source || !project)
    throw Object.assign(
      new Error("Choose a submitted robot practice or competition result."),
      { statusCode: 404 },
    );
  const reviews = (snapshot.driveEvidenceReviews ?? []).filter(
    (row) => row.sourceId === source.id && row.projectId === project.id,
  );
  const projectReports = snapshot.teamReports.filter(
    (row) => row.projectId === project.id,
  );
  const trials = projectReports.flatMap((report) => {
    const comparison = report.practiceComparison;
    if (
      report.id === sourceId ||
      report.status === "draft" ||
      report.reportType !== "practice" ||
      !comparison
    )
      return [];
    return comparison.trials.flatMap((trial, trialIndex) =>
      trial.status === "measured"
        ? [
            {
              id: report.id,
              trialIndex,
              reportTitle: report.summary,
              recordedAt: report.createdAt,
              drill: comparison.drill,
              setup:
                trial.setup === "A" ? comparison.setupA : comparison.setupB,
              metric: comparison.metric,
              unit: comparison.unit,
              value: trial.value,
            },
          ]
        : [],
    );
  });
  const crew = snapshot.members
    .filter(
      (row) =>
        isActiveInSeason(row, project.seasonId) &&
        ["student", "lead", "mentor", "admin"].includes(row.role),
    )
    .map(({ id, name }) => ({ id, name }));
  return {
    source,
    project,
    crew,
    reviews,
    trials,
    priorPracticeIds: projectReports
      .filter((row) => row.reportType === "practice")
      .map((row) => row.id),
  };
}

function laterTrials(
  sheet: ReturnType<typeof driveEvidenceSheet>,
  decision:
    | { readonly priorPracticeIds?: readonly string[]; readonly at: string }
    | undefined,
) {
  if (!decision?.priorPracticeIds) return [];
  const before = new Set(decision.priorPracticeIds);
  const signedAt = Date.parse(decision.at);
  const now = Date.now();
  return sheet.trials.filter((trial) => {
    const observed = Date.parse(trial.recordedAt);
    return !before.has(trial.id) && signedAt <= observed && observed <= now;
  });
}

export function driveEvidenceView(
  sheet: ReturnType<typeof driveEvidenceSheet>,
) {
  return {
    reviews: sheet.reviews.map((review) => ({
      ...review,
      trials: laterTrials(
        sheet,
        review.history.find((row) => row.command.kind === "decision"),
      ),
    })),
  };
}

export function applyDriveEvidence(
  snapshot: SnapshotView,
  sourceId: string,
  command: DriveCommand,
  actor: { id: string; name: string },
): DriveReview {
  const sheet = driveEvidenceSheet(snapshot, sourceId);
  function fail(message: string): never {
    throw Object.assign(new Error(message), { statusCode: 409 });
  }
  const existing = (snapshot.driveEvidenceReviews ?? []).find((review) =>
    review.history.some(
      (row) => row.command.operationId === command.operationId,
    ),
  );
  if (existing) {
    const old = existing.history.find(
      (row) => row.command.operationId === command.operationId,
    )!;
    if (
      existing.sourceId === sourceId &&
      old.actorId === actor.id &&
      isDeepStrictEqual(old.command, command)
    )
      return structuredClone(existing) as DriveReview;
    return fail("This signature already identifies another drive-team entry.");
  }
  const signed: z.infer<typeof entry> = {
    command,
    actorId: actor.id,
    actorName: actor.name,
    at: new Date().toISOString(),
  };
  if (command.kind === "align")
    return {
      id: command.operationId,
      sourceId,
      projectId: sheet.project.id,
      sourceTitle: sheet.source.summary,
      history: [signed],
    };
  const review = sheet.reviews.find((row) => row.id === command.reviewId);
  if (
    !review ||
    review.history.at(-1)?.command.operationId !== command.previousId
  )
    return fail("The review changed. Refresh before signing.");
  const anchor = review.history[0].command;
  if (anchor.kind !== "align") return fail("Choose an aligned video and log.");
  const decision = review.history.find(
    (row) => row.command.kind === "decision",
  );
  if (command.kind === "mark") {
    if (decision)
      return fail(
        "This decision already cites the signed markers. Start another review for new observations.",
      );
    const mapped = command.videoMs + anchor.logAnchorMs - anchor.videoAnchorMs;
    if (mapped < 0 || mapped > 86_400_000)
      return fail(
        "The mapped video time is outside the log timeline. Check the common synchronization event.",
      );
  } else if (command.kind === "decision") {
    const markers = new Set(
      review.history
        .filter((row) => row.command.kind === "mark")
        .map((row) => row.command.operationId),
    );
    if (
      decision ||
      new Set(command.markerIds).size !== command.markerIds.length ||
      command.markerIds.some((id) => !markers.has(id))
    )
      return fail(
        "Choose distinct, signed moments from this review before deciding.",
      );
    signed.priorPracticeIds = sheet.priorPracticeIds;
  } else {
    if (
      !decision ||
      review.history.some(
        (row) =>
          row.command.kind === "check" &&
          row.command.trialReportId === command.trialReportId &&
          row.command.trialIndex === command.trialIndex,
      )
    )
      return fail(
        "Choose a new measured follow-up run for the signed decision.",
      );
    const trial = laterTrials(sheet, decision).find(
      (row) =>
        row.id === command.trialReportId &&
        row.trialIndex === command.trialIndex,
    );
    if (!trial)
      return fail(
        "Select a measured run recorded in this robot project after the decision.",
      );
    signed.trial = {
      reportId: trial.id,
      reportTitle: trial.reportTitle,
      recordedAt: trial.recordedAt,
      drill: trial.drill,
      setup: trial.setup,
      metric: trial.metric,
      unit: trial.unit,
      value: trial.value,
    };
  }
  const updated = structuredClone(review) as DriveReview;
  updated.history.push(signed);
  return updated;
}
