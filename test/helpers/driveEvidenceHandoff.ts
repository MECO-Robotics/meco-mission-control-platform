import assert from "node:assert/strict";
import type { FastifyInstance } from "fastify";
import type { DriveCommand } from "../../src/domain/driveEvidence";

export async function verifyDriveEvidence(
  app: FastifyInstance,
  headers: { authorization: string },
) {
  const comparison = {
    drill: "Clear wall",
    metric: "Release time",
    unit: "s",
    setupA: "Hold",
    setupB: "Lift",
    trials: [
      { setup: "A", status: "measured", value: 3.6 },
      { setup: "B", status: "measured", value: 2.7 },
      { setup: "A", status: "excluded", reason: "Disabled" },
    ],
    decision: "B",
    rationale: "Quicker release",
  };
  async function report(
    summary: string,
    practice: boolean,
    createdAt = new Date().toISOString(),
  ) {
    const result = await app.inject({
      method: "POST",
      url: "/api/reports",
      headers,
      payload: {
        projectId: "project-robot-2026",
        targetRefs: [
          {
            kind: "milestone",
            id: practice ? "drive-practice-apr-25" : "week-zero-may-09",
          },
        ],
        createdByMemberId: null,
        participantIds: [],
        mentorId: null,
        requestedById: null,
        summary,
        notes: "",
        createdAt,
        status: "submitted",
        reportType: practice ? "practice" : "competition",
        result: null,
        ...(practice ? { practiceComparison: comparison } : {}),
      },
    });
    assert.equal(result.statusCode, 201, result.body);
    return String(result.json().item.id);
  }
  const source = await report("Drive source", false);
  const future = new Date(Date.now() + 86400000).toISOString();
  const prior = await report("Pre-existing practice", true, future);
  const url = "/api/reports/" + source + "/drive-evidence";
  const sign = async (payload: DriveCommand, status = 200) => {
    const result = await app.inject({ method: "POST", url, headers, payload });
    assert.equal(result.statusCode, status, result.body);
    return result.json();
  };
  await sign({
    operationId: "sync",
    kind: "align",
    label: "Catch on wall",
    videoRef: "Q42.mp4",
    logRef: "Q42.dslog",
    syncEvent: "Enabled",
    videoAnchorMs: 5000,
    logAnchorMs: 8000,
  });
  await sign({
    operationId: "mark",
    kind: "mark",
    reviewId: "sync",
    previousId: "sync",
    videoMs: 12500,
    logMs: 15750,
    videoObservation: "Bumper catches",
    logEvent: "Drive current rises",
  });
  const decision = {
    operationId: "change",
    kind: "decision",
    reviewId: "sync",
    previousId: "mark",
    markerIds: ["mark"],
    change: "Lift sooner",
    criterion: "Clear in 3 s",
  } as const;
  await sign({ ...decision, markerIds: [...decision.markerIds] });
  const run = await report("Later test", true);
  const futureRun = await report("Future-dated observation", true, future);
  const oldRun = await report(
    "Backdated observation",
    true,
    "2020-01-01T00:00:00Z",
  );
  const check: DriveCommand = {
    kind: "check",
    reviewId: "sync",
    previousId: "change",
    operationId: "followup",
    trialReportId: run,
    trialIndex: 1,
    outcome: "supported",
    reason: "Measured 2.7 s",
  };
  for (const trialReportId of [prior, futureRun, oldRun])
    await sign({ ...check, trialReportId }, 409);
  await sign({ ...check, trialIndex: 2 }, 409);
  const options = (await app.inject({ method: "GET", url, headers })).json()
    .reviews[0].trials;
  assert.deepEqual(
    options.map((r: { id: string }) => r.id),
    [run, run],
  );
  const saved = await sign(check);
  assert.deepEqual(await sign(check), saved);
  assert.equal(saved.item.history.at(-1).trial.value, 2.7);
  await sign(
    { ...check, operationId: "duplicate-run", previousId: "followup" },
    409,
  );
}
