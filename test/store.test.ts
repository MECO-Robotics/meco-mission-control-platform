import assert from "node:assert/strict";
import { beforeEach, test } from "node:test";

import {
  createPlatformStore,
  startInteractiveTutorialSession,
  runWithInteractiveTutorialSession,
  createTask,
  createPurchaseItem,
  acquireSnapshotMutation,
  createMaterial,
  createMaterialTransaction,
  updateProject,
  updateWorkstream,
  updateRisk,
  updateMaterial,
  updateArtifact,
  updateMechanism,
  updatePurchaseItem,
  receivePurchaseItem,
  createWorkLog,
  updateWorkLog,
  removeWorkLog,
  createProject,
  createSeason,
  createMechanism,
  createSubsystem,
  createWorkstream,
  createPartDefinition,
  createPartInstance,
  createQaRequest,
  createRisk,
  createMember,
  createMilestone,
  getQaRequests,
  getSnapshot,
  getTaskTargets,
  getTutorialBaselineState,
  getMilestonesForTask,
  getTasksForMilestone,
  removeMember,
  removePartDefinition,
  removeSubsystem,
  removeTask,
  recordAuditAction,
  resetStore,
  updateSubsystem,
  updatePartDefinition,
  updateMember,
  updatePartInstance,
  updateTask,
} from "../src/data/store";
import { deriveMilestoneReadiness, derivePartInstanceReadiness } from "../src/domain/readiness";

beforeEach(() => {
  resetStore();
});

function hasCorrectiveHistory(snapshot: ReturnType<typeof getSnapshot>, taskId: string) {
  const linkedReports = snapshot.qaReports.filter((report) => report.targetRefs.some((ref) => ref.kind === "task" && ref.id === taskId));
  return snapshot.qaReports.some((report) => report.followUpTaskId === taskId) ||
    snapshot.qaFindings.some((finding) => finding.correctiveTaskId === taskId) ||
    snapshot.testFindings.some((finding) => finding.correctiveTaskId === taskId) ||
    snapshot.risks.some((risk) => risk.mitigationTaskId === taskId) ||
    linkedReports.some((report) => report.followUpTaskId != null || report.followUpRiskId != null ||
      snapshot.qaFindings.some((finding) => finding.reportId === report.id) ||
      snapshot.testFindings.some((finding) => finding.reportId === report.id));
}

test("reloading the ledger retains the exact balance after fractional receipts", () => {
  const material = createMaterial({ name: "Fractional stock", category: "hardware", unit: "kg", reorderPoint: null, location: "Shelf", preferredVendorId: null, notes: "" });
  for (const [index, quantity] of [4000, 0.1, 0.1, 0.1, 0.1, 0.1, 0.1].entries()) {
    const result = createMaterialTransaction(material.id, { operationId: `fraction-${index}`, movementType: "receipt", quantity, reason: "Stock received" });
    assert.ok(!("error" in result));
  }
  const readBalance = () => getSnapshot().materials.find(row => row.id === material.id)?.onHandQuantity;
  assert.equal(readBalance(), 4000.6);
  resetStore(getSnapshot());
  assert.equal(readBalance(), 4000.6);
});

test("purchase commands keep receipt history owned by receiving", () => {
  const task = getSnapshot().tasks[0]!;
  const material = createMaterial({ name: "Receipt ownership stock", category: "hardware", unit: "each", reorderPoint: 0, location: "Receiving shelf", preferredVendorId: null, notes: "" });
  const createInput = {
    taskId: task.id, kind: "cots-goods" as const, partDefinitionId: null, materialId: material.id, title: "Receipt ownership test", quantity: 10,
    quotes: [], selectedQuoteId: null, approvalStatus: "approved" as const, approvedById: null, approvedAt: null, purchaseOrderNumber: null,
    orderStatus: "ordered" as const, finalCost: null, expectedDeliveryDate: null, trackingNumber: null, trackingUrl: null, orderedAt: null, deliveredAt: null,
  };
  const beforeCreate = getSnapshot();
  const forgedReceipt = { id: "forged-receipt", quantity: 99, location: "Forged shelf", receivedAt: new Date().toISOString(), partInstanceIds: ["forged-instance"] };
  const created = createPurchaseItem({ ...createInput, receipts: [forgedReceipt] } as unknown as Parameters<typeof createPurchaseItem>[0]);
  assert.deepEqual(created.receipts, []);
  assert.equal(getSnapshot().partInstances.length, beforeCreate.partInstances.length);
  assert.equal(getSnapshot().actions?.length, (beforeCreate.actions?.length ?? 0) + 1);

  assert.ok(!("error" in createMaterialTransaction(material.id, { operationId: "collision-id", movementType: "receipt", quantity: 1, reason: "Separate receipt" })));
  assert.equal(receivePurchaseItem(created.id, { operationId: "collision-id", quantity: 1, location: "Receiving shelf" }).error, "operation-conflict");
  assert.equal(getSnapshot().materials.find((item) => item.id === material.id)?.onHandQuantity, 1);
  const received = receivePurchaseItem(created.id, { operationId: "domain-receipt", quantity: 4, location: "Receiving shelf" });
  assert.ok("receipt" in received);
  assert.equal(getSnapshot().materials.find((item) => item.id === material.id)?.onHandQuantity, 5);
  assert.equal(getSnapshot().materialTransactions.filter((row) => row.purchaseItemId === created.id).length, 1);
  const afterReceive = getSnapshot();
  const copiedPurchaseEntry = createMaterialTransaction(material.id, {
    operationId: "domain-receipt", movementType: "receipt", quantity: 4,
    reason: `Purchase receipt ${created.id}`, taskId: task.id, projectId: task.projectId,
  });
  assert.equal(copiedPurchaseEntry.error, "operation-conflict");
  assert.equal(createMaterialTransaction(material.id, {
    operationId: "negative-consumption", movementType: "consumption", quantity: -1, reason: "Invalid",
  }).error, "invalid-quantity");
  assert.equal(getSnapshot(), afterReceive);

  const beforeReplayActions = afterReceive.actions?.length ?? 0;
  const replay = receivePurchaseItem(created.id, { operationId: "domain-receipt", quantity: 4, location: "Receiving shelf" });
  assert.ok("replayed" in replay && replay.replayed);
  assert.equal(getSnapshot().actions?.length, beforeReplayActions, "idempotent replay does not add stock or audit actions");

  const storedReceipt = getSnapshot().purchaseItems.find((item) => item.id === created.id)!.receipts;
  const beforeUnsafeUpdate = getSnapshot();
  const unsafeReceiptValues = [undefined, [], [{ ...forgedReceipt, id: "replacement-receipt" }]];
  unsafeReceiptValues.forEach((receipts, index) => {
    updatePurchaseItem(created.id, { title: `Legitimate purchase edit ${index + 1}`, receipts } as unknown as Parameters<typeof updatePurchaseItem>[1]);
    assert.deepEqual(getSnapshot().purchaseItems.find((item) => item.id === created.id)!.receipts, storedReceipt);
    assert.deepEqual(getSnapshot().actions?.at(-1)?.changedFields, ["title"]);
  });
  const afterUnsafeUpdate = getSnapshot();
  const updated = afterUnsafeUpdate.purchaseItems.find((item) => item.id === created.id)!;
  assert.equal(updated.title, "Legitimate purchase edit 3");
  assert.deepEqual(updated.receipts, storedReceipt);
  assert.equal(updated.quantity, beforeUnsafeUpdate.purchaseItems.find((item) => item.id === created.id)!.quantity);
  assert.equal(afterUnsafeUpdate.partInstances.length, beforeUnsafeUpdate.partInstances.length);
  assert.deepEqual(afterUnsafeUpdate.partInstances, beforeUnsafeUpdate.partInstances);
  assert.deepEqual(afterUnsafeUpdate.actions?.at(-1)?.changedFields, ["title"]);
});

test("material stock movements are idempotent, append-only, and reject negative balances", () => {
  const material = createMaterial({ name: "Ledger wire", category: "consumable", unit: "ft", reorderPoint: 1, location: "Rack", preferredVendorId: null, notes: "" });
  const receipt = createMaterialTransaction(material.id, { operationId: "ledger-receipt-1", movementType: "receipt", quantity: 8, reason: "Received stock" });
  assert.ok(!("error" in receipt));
  assert.equal(receipt.material?.onHandQuantity, 8);
  const replay = createMaterialTransaction(material.id, { operationId: "ledger-receipt-1", movementType: "receipt", quantity: 8, reason: "Received stock" });
  assert.ok(!("error" in replay));
  assert.equal(replay.replayed, true);
  const consumption = createMaterialTransaction(material.id, { operationId: "ledger-consumption-1", movementType: "consumption", quantity: 3, reason: "Cut wire for robot" });
  assert.ok(!("error" in consumption));
  assert.equal(consumption.material?.onHandQuantity, 5);
  assert.equal(createMaterialTransaction(material.id, { operationId: "ledger-consumption-2", movementType: "consumption", quantity: 6, reason: "Too much" }).error, "insufficient-stock");
  assert.equal(getSnapshot().materialTransactions.filter((transaction) => transaction.materialId === material.id).length, 2);
});

test("risk resolution timestamps change only on transitions", () => {
  const risk = getSnapshot().risks[0]!;
  updateRisk(risk.id, { status: "open" });
  const first = "2026-03-14T12:00:00.000Z";
  assert.equal(updateRisk(risk.id, { status: "resolved", resolvedAt: first })?.resolvedAt, first);
  assert.equal(updateRisk(risk.id, { status: "resolved" })?.resolvedAt, first);
  assert.equal(updateRisk(risk.id, { title: "Updated risk title" })?.resolvedAt, first);
  assert.equal(updateRisk(risk.id, { status: "open" })?.resolvedAt, null);
  assert.notEqual(updateRisk(risk.id, { status: "resolved" })?.resolvedAt, first);
});

test("readiness ignores stale QA and test outcomes after a part revision changes", () => {
  const seed = getSnapshot();
  const part = seed.partInstances.find((item) => item.id === "pi-swerve-encoder-bracket-front-left")!;
  const definition = seed.partDefinitions.find((item) => item.id === part.partDefinitionId)!;
  const relatedTasks = seed.tasks.filter((item) => item.partInstanceIds.includes(part.id)).map((item) => ({ ...item, status: "complete" as const }));
  const snapshot = {
    ...seed,
    tasks: relatedTasks,
    risks: [],
    qaFindings: [],
    testFindings: [],
    qaReports: [],
    partDefinitions: seed.partDefinitions.map((item) => item.id === definition.id ? { ...item, revision: "C" } : item),
  };
  const staleFail = {
    id: "stale-fail", projectId: "project-robot-2026", targetRefs: [{ kind: "part-instance" as const, id: part.id }],
    title: "Old revision test", status: "fail" as const, createdAt: "2026-04-01T00:00:00.000Z", verificationOrder: 1, targetRevisions: { [definition.id]: definition.revision }, inspectedPartInstanceIds: [part.id],
  };
  assert.equal(derivePartInstanceReadiness(part, { ...snapshot, testResults: [staleFail] }), "not-ready");
  const currentPass = { ...staleFail, status: "pass" as const, createdAt: "2026-04-02T00:00:00.000Z", verificationOrder: 2, targetRevisions: { [definition.id]: "C" } };
  assert.equal(derivePartInstanceReadiness(part, { ...snapshot, testResults: [staleFail, currentPass] }), "ready");
  const currentFail = { ...currentPass, status: "fail" as const, createdAt: "2026-04-03T00:00:00.000Z", verificationOrder: 3 };
  assert.equal(derivePartInstanceReadiness(part, { ...snapshot, testResults: [currentPass, currentFail] }), "blocked");
  const differentTestPass = { ...currentPass, title: "Independent inspection", createdAt: "2026-04-04T00:00:00.000Z", verificationOrder: 4 };
  assert.equal(derivePartInstanceReadiness(part, { ...snapshot, testResults: [currentFail, differentTestPass] }), "blocked");
  const retestPass = { ...currentPass, createdAt: "2026-04-05T00:00:00.000Z", verificationOrder: 5 };
  assert.equal(derivePartInstanceReadiness(part, { ...snapshot, testResults: [currentFail, differentTestPass, retestPass] }), "ready");
  const staleQa = {
    ...seed.qaReports[0]!, id: "stale-qa", targetRefs: [{ kind: "part-instance" as const, id: part.id }],
    status: "reviewed" as const, result: "iteration-worthy" as const,
    targetRevisions: { [definition.id]: definition.revision }, reviewOrder: 1, inspectedPartInstanceIds: [part.id],
  };
  assert.equal(derivePartInstanceReadiness(part, { ...snapshot, qaReports: [staleQa], testResults: [] }), "not-ready");
  const currentQaPass = { ...staleQa, result: "pass" as const, reviewOrder: 2, createdAt: "2026-04-02T00:00:00.000Z", targetRevisions: { [definition.id]: "C" } };
  assert.equal(derivePartInstanceReadiness(part, { ...snapshot, qaReports: [staleQa, currentQaPass], testResults: [] }), "ready");
  assert.equal(derivePartInstanceReadiness(part, { ...snapshot, qaReports: [currentQaPass], testResults: [currentFail] }), "blocked");
});

test("milestone readiness requires at least one required criterion", () => {
  const snapshot = getSnapshot();
  const milestone = snapshot.milestones[0]!;
  assert.equal(deriveMilestoneReadiness(milestone, {
    ...snapshot,
    risks: [],
    milestoneRequirements: (snapshot.milestoneRequirements ?? []).filter((item) => item.milestoneId !== milestone.id),
  }), "not-ready");
});

test("project scope markers do not make a newly created milestone ready without verification criteria", () => {
  const milestone = createMilestone({
    title: "Robot Acceptance Checkpoint",
    type: "deadline",
    startAt: "2026-06-10T10:00:00-04:00",
    endAt: null,
    isExternal: false,
    description: "Acceptance checkpoint with automatic project scope.",
    projectIds: ["project-robot-2026"],
  });
  const scoped = getSnapshot();
  const scopeMarkers = (scoped.milestoneRequirements ?? []).filter((item) => item.milestoneId === milestone.id);
  assert.equal(scopeMarkers.length, 1);
  assert.equal(scopeMarkers[0]?.conditionValue, "in_scope");
  assert.equal(deriveMilestoneReadiness(milestone, scoped), "not-ready");

  const criterion = {
    id: "robot-acceptance-iteration",
    milestoneId: milestone.id,
    targetRefs: [{ kind: "subsystem" as const, id: "drive" }],
    conditionType: "iteration" as const,
    conditionValue: "iteration>=2",
    required: true,
    sortOrder: 2,
    notes: "Drive subsystem must reach iteration 2.",
  };
  resetStore({ ...scoped, milestoneRequirements: [...(scoped.milestoneRequirements ?? []), criterion] });
  assert.equal(deriveMilestoneReadiness(milestone, getSnapshot()), "not-ready");

  updateSubsystem("drive", { iteration: 2 });
  assert.equal(deriveMilestoneReadiness(milestone, getSnapshot()), "ready");
});

function nonRobotProjectNamesForSeason(seasonId: string) {
  return getSnapshot()
    .projects.filter(
      (project) => project.seasonId === seasonId && project.projectType !== "robot",
    )
    .map((project) => project.name);
}

test("seed and created seasons only use the canonical non-robot projects", () => {
  assert.deepEqual(nonRobotProjectNamesForSeason("default-season"), [
    "Media",
    "Outreach",
    "Operations",
    "Strategy",
    "Training",
  ]);

  const season = createSeason({
    name: "2027 Season",
    type: "season",
    startDate: "2027-01-01",
    endDate: "2027-04-30",
  });

  assert.deepEqual(nonRobotProjectNamesForSeason(season.id), [
    "Media",
    "Outreach",
    "Operations",
    "Strategy",
    "Training",
  ]);
});

test("createSeason seeds drivetrain defaults for the robot project", () => {
  const season = createSeason({
    name: "2028 Season",
    type: "season",
    startDate: "2028-01-01",
    endDate: "2028-04-30",
  });
  const snapshot = getSnapshot();
  const robotProject = snapshot.projects.find(
    (project) => project.seasonId === season.id && project.projectType === "robot",
  );

  assert.ok(robotProject);

  const drivetrain = snapshot.subsystems.find(
    (subsystem) =>
      subsystem.projectId === robotProject.id && subsystem.name === "Drivetrain",
  );
  assert.ok(drivetrain);

  const mechanismNames = snapshot.mechanisms
    .filter((mechanism) => mechanism.subsystemId === drivetrain.id)
    .map((mechanism) => mechanism.name);

  assert.deepEqual(mechanismNames, [
    "Left Front Module",
    "Right Front Module",
    "Left Back Module",
    "Right Back Module",
    "Chassis",
  ]);
});

test("createProject seeds drivetrain defaults for robot projects", () => {
  const project = createProject({
    seasonId: "default-season",
    name: "Practice Bot",
    projectType: "robot",
  });
  const snapshot = getSnapshot();
  const drivetrain = snapshot.subsystems.find(
    (subsystem) =>
      subsystem.projectId === project.id && subsystem.name === "Drivetrain",
  );

  assert.ok(drivetrain);

  const mechanismNames = snapshot.mechanisms
    .filter((mechanism) => mechanism.subsystemId === drivetrain.id)
    .map((mechanism) => mechanism.name);

  assert.deepEqual(mechanismNames, [
    "Left Front Module",
    "Right Front Module",
    "Left Back Module",
    "Right Back Module",
    "Chassis",
  ]);
});

test("the tutorial baseline retains its six canonical projects", () => {
  assert.deepEqual(
    getSnapshot().projects.map((project) => project.name).sort(),
    ["Media", "Operations", "Outreach", "Robot", "Strategy", "Training"].sort(),
  );
});

test("tutorial baseline keeps the canonical visible season name", () => {
  const baseline = getTutorialBaselineState();

  assert.equal(baseline.seasonId, "default-season");
  assert.equal(baseline.seasonName, "FRC build and competition season");
});

test("tutorial seed keeps a planning milestone linked to the robot project", () => {
  const snapshot = getSnapshot();
  const milestone = snapshot.milestones.find((candidate) => candidate.id === "tutorial-robot-checkpoint-feb-21");

  assert.ok(milestone);
  assert.equal(milestone.title, "Off-season drivebase test");
  assert.deepEqual(milestone.projectIds, ["project-robot-2026"]);
});

test("restored tutorial seed includes its planning milestones", () => {
  const snapshot = getSnapshot();
  const tutorialMilestones = snapshot.milestones.filter(
    (milestone) => milestone.seasonId === "default-season",
  );

  assert.ok(tutorialMilestones.some((milestone) => milestone.id === "tutorial-robot-checkpoint-feb-21"));
});

test("demo seed references are internally consistent", () => {
  const snapshot = getSnapshot();
  const ids = {
    artifacts: new Set(snapshot.artifacts.map((item) => item.id)),
    materials: new Set(snapshot.materials.map((item) => item.id)),
    mechanisms: new Set(snapshot.mechanisms.map((item) => item.id)),
    members: new Set(snapshot.members.map((item) => item.id)),
    milestones: new Set(snapshot.milestones.map((item) => item.id)),
    partDefinitions: new Set(snapshot.partDefinitions.map((item) => item.id)),
    partInstances: new Set(snapshot.partInstances.map((item) => item.id)),
    projects: new Set(snapshot.projects.map((item) => item.id)),
    purchases: new Set(snapshot.purchaseItems.map((item) => item.id)),
    qaFindings: new Set(snapshot.qaFindings.map((item) => item.id)),
    qaReports: new Set(snapshot.qaReports.map((item) => item.id)),
    subsystems: new Set(snapshot.subsystems.map((item) => item.id)),
    tasks: new Set(snapshot.tasks.map((item) => item.id)),
    testFindings: new Set(snapshot.testFindings.map((item) => item.id)),
    testResults: new Set(snapshot.testResults.map((item) => item.id)),
    workstreams: new Set(snapshot.workstreams.map((item) => item.id)),
  };

  const expectId = (set: Set<string>, id: string | null | undefined, label: string) => {
    if (id) {
      assert.ok(set.has(id), `${label} references missing id ${id}`);
    }
  };

  for (const task of snapshot.tasks) {
    expectId(ids.projects, task.projectId, `task ${task.id} projectId`);
    expectId(ids.workstreams, (task.workstreamIds[0] ?? null), `task ${task.id} workstreamId`);
    expectId(ids.subsystems, (task.subsystemIds[0] ?? ""), `task ${task.id} subsystemId`);
    expectId(ids.mechanisms, (task.mechanismIds[0] ?? null), `task ${task.id} mechanismId`);
    expectId(ids.partInstances, (task.partInstanceIds[0] ?? null), `task ${task.id} partInstanceId`);
    task.scheduleRefs.filter((ref) => ref.kind === "milestone").forEach((ref) => expectId(ids.milestones, ref.id, `task ${task.id} scheduleRefs`));
    expectId(ids.members, task.ownerId, `task ${task.id} ownerId`);
    expectId(ids.members, task.mentorId, `task ${task.id} mentorId`);
    task.assigneeIds.forEach((id) => expectId(ids.members, id, `task ${task.id} assigneeIds`));

  }

  for (const purchaseItem of snapshot.purchaseItems) {
    expectId(ids.tasks, purchaseItem.taskId, `purchase ${purchaseItem.id} taskId`);
    expectId(ids.partDefinitions, purchaseItem.partDefinitionId, `purchase ${purchaseItem.id} partDefinitionId`);
  }

  for (const partDefinition of snapshot.partDefinitions) {
    expectId(ids.materials, partDefinition.materialId, `part definition ${partDefinition.id} materialId`);
  }

  for (const partInstance of snapshot.partInstances) {
    expectId(ids.subsystems, partInstance.intendedSubsystemId, `part instance ${partInstance.id} intendedSubsystemId`);
    expectId(ids.mechanisms, partInstance.intendedMechanismId, `part instance ${partInstance.id} intendedMechanismId`);
    if (partInstance.location.kind === "installed") {
      expectId(ids.subsystems, partInstance.location.subsystemId, `part instance ${partInstance.id} location subsystemId`);
      expectId(ids.mechanisms, partInstance.location.mechanismId, `part instance ${partInstance.id} location mechanismId`);
    }
    expectId(ids.partDefinitions, partInstance.partDefinitionId, `part instance ${partInstance.id} partDefinitionId`);
  }

  for (const milestone of snapshot.milestones) {
    milestone.projectIds.forEach((id) => expectId(ids.projects, id, `milestone ${milestone.id} projectIds`));
  }

  for (const meeting of snapshot.meetings) {
    meeting.projectIds?.forEach((id) => expectId(ids.projects, id, `meeting ${meeting.id} projectIds`));
  }

  for (const attendanceRecord of snapshot.attendanceRecords) {
    expectId(ids.members, attendanceRecord.memberId, `attendance record ${attendanceRecord.id} memberId`);
  }

  for (const workLog of snapshot.workLogs) {
    expectId(ids.tasks, workLog.taskId, `work log ${workLog.id} taskId`);
    workLog.participantIds.forEach((id) => expectId(ids.members, id, `work log ${workLog.id} participantIds`));
  }

  for (const qaReport of snapshot.qaReports) {
    qaReport.targetRefs.forEach((ref) => { if (ref.kind === "task") expectId(ids.tasks, ref.id, `qa report ${qaReport.id} task target`); });
    qaReport.participantIds.forEach((id) => expectId(ids.members, id, `qa report ${qaReport.id} participantIds`));
  }

  for (const testResult of snapshot.testResults) {
    expectId(ids.projects, testResult.projectId, `test result ${testResult.id} projectId`);
  }

  for (const taskDependency of snapshot.taskDependencies) {
    expectId(ids.tasks, taskDependency.taskId, `task dependency ${taskDependency.id} taskId`);
    if (taskDependency.kind === "task") {
      expectId(ids.tasks, taskDependency.refId, `task dependency ${taskDependency.id} refId`);
    } else if (taskDependency.kind === "milestone") {
      expectId(ids.milestones, taskDependency.refId, `task dependency ${taskDependency.id} refId`);
    } else {
      expectId(ids.partInstances, taskDependency.refId, `task dependency ${taskDependency.id} refId`);
    }
  }

  for (const qaFinding of snapshot.qaFindings) {
    if (qaFinding.reportId) expectId(ids.qaReports, qaFinding.reportId, `qa finding ${qaFinding.id} reportId`);
    expectId(ids.projects, qaFinding.projectId, `qa finding ${qaFinding.id} projectId`);
    assert.ok(qaFinding.targetRefs.length > 0);
  }

  for (const testFinding of snapshot.testFindings) {
    expectId(ids.testResults, testFinding.testResultId, `test finding ${testFinding.id} testResultId`);
    expectId(ids.projects, testFinding.projectId, `test finding ${testFinding.id} projectId`);
    assert.ok(testFinding.targetRefs.length > 0);
  }

  for (const designIteration of snapshot.designIterations) {
    const findingIds = designIteration.sourceType === "qa" ? ids.qaFindings : ids.testFindings;
    expectId(findingIds, designIteration.findingId, `design iteration ${designIteration.id} findingId`);
    expectId(ids.projects, designIteration.projectId, `design iteration ${designIteration.id} projectId`);
    assert.ok(designIteration.targetRefs.length > 0);
  }

  for (const risk of snapshot.risks) {
    if (risk.source.kind === "qa-finding") expectId(ids.qaFindings, risk.source.id, `risk ${risk.id} source`);
    else if (risk.source.kind === "test-finding") expectId(ids.testFindings, risk.source.id, `risk ${risk.id} source`);
    else if (risk.source.kind === "task" || risk.source.kind === "manufacturing-details") expectId(ids.tasks, risk.source.id, `risk ${risk.id} source`);
    else if (risk.source.kind === "part-instance") expectId(ids.partInstances, risk.source.id, `risk ${risk.id} source`);
    expectId(ids.projects, risk.projectId, `risk ${risk.id} projectId`);
    risk.relatedTargets.forEach((target) => {
      if (target.kind === "task") expectId(ids.tasks, target.id, `risk ${risk.id} target`);
      if (target.kind === "project") expectId(ids.projects, target.id, `risk ${risk.id} target`);
      if (target.kind === "part-instance") expectId(ids.partInstances, target.id, `risk ${risk.id} target`);
      if (target.kind === "workstream") expectId(ids.workstreams, target.id, `risk ${risk.id} target`);
    });
    expectId(ids.tasks, risk.mitigationTaskId, `risk ${risk.id} mitigationTaskId`);
  }
});

test("createMember generates unique slugs for repeated names", () => {
  const first = createMember({
    name: "Ava Chen",
    role: "student",
    photoUrl: "https://cdn.example.test/people/ava-chen.png",
  });
  const second = createMember({
    name: "Ava Chen",
    role: "mentor",
  });

  assert.equal(first.id, "ava-chen");
  assert.equal(first.photoUrl, "https://cdn.example.test/people/ava-chen.png");
  assert.deepEqual(first.activeSeasonIds, [first.seasonId]);
  assert.equal(second.id, "ava-chen-2");
  assert.deepEqual(second.activeSeasonIds, [second.seasonId]);
  assert.equal(getSnapshot().members.slice(-2).map((member) => member.id).join(","), "ava-chen,ava-chen-2");
});

test("createMember and updateMember preserve profile pictures", () => {
  const member = createMember({
    name: "Profile Person",
    role: "mentor",
    photoUrl: "https://cdn.example.test/people/profile-person.png",
  });

  assert.equal(member.photoUrl, "https://cdn.example.test/people/profile-person.png");

  const updatedMember = updateMember(member.id, {
    photoUrl: "https://cdn.example.test/people/profile-person-v2.png",
  });

  assert.ok(updatedMember);
  assert.equal(
    getSnapshot().members.find((candidate) => candidate.id === member.id)?.photoUrl,
    "https://cdn.example.test/people/profile-person-v2.png",
  );
});

test("updateMember can reactivate an existing person for another season", () => {
  const season = createSeason({
    name: "2027 Offseason",
    type: "offseason",
    startDate: "2027-05-01",
    endDate: "2027-08-31",
  });
  const member = createMember({
    name: "Season Hopper",
    role: "student",
    seasonId: "default-season",
  });

  const updatedMember = updateMember(member.id, {
    activeSeasonIds: [...(member.activeSeasonIds ?? []), season.id],
  });

  assert.ok(updatedMember);
  const refreshedMember = getSnapshot().members.find((candidate) => candidate.id === member.id);
  assert.ok(refreshedMember);
  assert.deepEqual([...(refreshedMember?.activeSeasonIds ?? [])].sort(), ["default-season", season.id].sort());
});

test("createPartDefinition defaults active season membership and can be reactivated for another season", () => {
  const season = createSeason({
    name: "2027 Offseason",
    type: "offseason",
    startDate: "2027-05-01",
    endDate: "2027-08-31",
  });

  const created = createPartDefinition({
    name: "Seasoned Plate",
    partNumber: "SEA-001",
    revision: "A",
    type: "custom",
    defaultAcquisitionMethod: "stock",
    materialId: "mat-onyx-filament",
    description: "Season-scoped part definition.",
    seasonId: "default-season",
  });

  assert.deepEqual(created.activeSeasonIds, ["default-season"]);

  const updatedPartDefinition = updatePartDefinition(created.id, {
    activeSeasonIds: [...(created.activeSeasonIds ?? []), season.id],
  });

  assert.ok(updatedPartDefinition);
  const refreshedPartDefinition = getSnapshot().partDefinitions.find(
    (candidate) => candidate.id === created.id,
  );
  assert.ok(refreshedPartDefinition);
  assert.deepEqual(
    [...(refreshedPartDefinition?.activeSeasonIds ?? [])].sort(),
    ["default-season", season.id].sort(),
  );
});

test("createWorkstream adds a project-scoped workflow", () => {
  const workstream = createWorkstream({
    projectId: "project-operations-2026",
    name: "Awards",
    color: "#E76F51",
    description: "Awards submission workflow.",
  });

  assert.equal(workstream.color, "#E76F51");
  assert.equal(workstream.id, "awards");
  assert.equal(workstream.isArchived, false);
  assert.equal(workstream.projectId, "project-operations-2026");
  assert.equal(
    getSnapshot().workstreams.some((candidate) => candidate.id === workstream.id),
    true,
  );
});

test("createMechanism auto-generates a wiring task for the new mechanism", () => {
  const mechanism = createMechanism({
    subsystemId: "drive",
    name: "Test Mechanism",
    description: "Temporary mechanism for coverage.",
  });

  assert.equal(mechanism.isArchived, false);

  const wiringTask = getSnapshot().tasks.find(
    (task) => (task.mechanismIds[0] ?? null) === mechanism.id && task.title === "Wire Test Mechanism",
  );

  assert.ok(wiringTask);
  assert.equal((wiringTask.subsystemIds[0] ?? ""), "drive");
  assert.equal(wiringTask?.workTypeId, "robot:electrical-wiring");
});

test("createSubsystem auto-generates a testing task for its parent subsystem", () => {
  const subsystem = createSubsystem({
    projectId: "project-robot-2026",
    name: "Test Subsystem",
    color: "#4F86C6",
    description: "Temporary subsystem for coverage.",
    parentSubsystemId: "drive",
    responsibleEngineerId: "ava",
    mentorIds: ["marco"],
  });

  const integrationTask = getSnapshot().tasks.find(
    (task) => task.title === "Integrate Test Subsystem",
  );

  assert.equal(subsystem.color, "#4F86C6");
  assert.equal(subsystem.parentSubsystemId, "drive");
  assert.ok(integrationTask);
  assert.equal((integrationTask.subsystemIds[0] ?? ""), "drive");
  assert.equal(integrationTask?.workTypeId, "robot:testing");
  assert.equal((integrationTask.mechanismIds[0] ?? null), null);
  assert.equal(integrationTask?.ownerId, "ava");
  assert.equal(integrationTask?.mentorId, "marco");
});

test("updateTask patches an existing task in place", () => {
  assert.throws(() => updateTask("wire-swerve-module", { status: "complete" }), /cannot be completed/);
  updateTask("wire-swerve-module", { status: "in-progress", assigneeIds: ["ava", "ethan"] });

  const updatedTask = getSnapshot().tasks.find((task) => task.id === "wire-swerve-module");
  assert.ok(updatedTask);
  assert.equal(updatedTask.status, "in-progress");
  assert.equal(updatedTask.actualHours, getSnapshot().workLogs.filter((log) => log.taskId === updatedTask.id).reduce((sum, log) => sum + (log.hours ?? 0), 0));
  assert.deepEqual(updatedTask.assigneeIds, ["ava", "ethan"]);
});

test("task updates append an audit action entry", () => {
  const initialActionCount = getSnapshot().actions?.length ?? 0;
  const originalTask = getSnapshot().tasks.find((task) => task.id === "wire-swerve-module");
  assert.ok(originalTask);

  const updatedTask = updateTask("wire-swerve-module", {
    status: "waiting-for-qa",
    estimatedHours: 7,
  }, {
    actorMemberId: "marco",
    requestId: "req-audit-task-update",
  });

  assert.ok(updatedTask);
  const snapshot = getSnapshot();
  const actions = snapshot.actions ?? [];
  assert.equal(actions.length, initialActionCount + 1);

  const lastAction = actions[actions.length - 1];
  assert.equal(lastAction.entityType, "task");
  assert.equal(lastAction.operation, "update");
  assert.equal(lastAction.taskId, "wire-swerve-module");
  assert.equal(lastAction.projectId, updatedTask.projectId);
  assert.equal(lastAction.subsystemId, (updatedTask.subsystemIds[0] ?? ""));
  assert.equal(lastAction.entityLabel, updatedTask.title);
  assert.equal(lastAction.actorMemberId, "marco");
  assert.equal(lastAction.requestId, "req-audit-task-update");
  assert.ok(lastAction.changedFields.includes("estimatedHours"));
  assert.ok(lastAction.changedFields.includes("status"));
  assert.equal(lastAction.beforeJson?.status, "in-progress");
  assert.equal(lastAction.afterJson?.status, "waiting-for-qa");
  assert.equal(lastAction.beforeJson?.estimatedHours, originalTask.estimatedHours);
  assert.equal(lastAction.afterJson?.estimatedHours, 7);
});

test("audit summaries redact sensitive before and after fields", () => {
  recordAuditAction({
    operation: "update",
    entityType: "integration-secret",
    entityId: "integration-secret-1",
    changedFields: ["apiToken", "name"],
    beforeJson: {
      apiToken: "old-token",
      name: "Practice API",
    },
    afterJson: {
      apiToken: "new-token",
      name: "Practice API v2",
    },
    actorMemberId: "jordan",
    requestId: "req-redaction-check",
  });

  const lastAction = getSnapshot().actions?.at(-1);
  assert.ok(lastAction);
  assert.deepEqual(lastAction.changedFields, ["apiToken", "name"]);
  assert.equal(lastAction.actorMemberId, "jordan");
  assert.equal(lastAction.requestId, "req-redaction-check");
  assert.equal(lastAction.beforeJson?.apiToken, "[redacted]");
  assert.equal(lastAction.afterJson?.apiToken, "[redacted]");
  assert.equal(lastAction.beforeJson?.name, "Practice API");
  assert.equal(lastAction.afterJson?.name, "Practice API v2");
});

test("PartInstance records one physical item's location separately from readiness", () => {
  const seeded = getSnapshot().partInstances.find((part) => part.id === "pi-swerve-encoder-bracket-front-left");
  assert.ok(seeded);
  assert.equal(seeded.location.kind, "installed");

  const updated = updatePartInstance(seeded.id, { location: { kind: "repair", location: "Pit repair cart" } });
  assert.equal(updated?.location.kind, "repair");
  assert.equal("readinessStatus" in (updated ?? {}), false);
});

test("manufacturing technical state belongs to the Robot Kanban Task", () => {
  const task = getSnapshot().tasks.find((candidate) => candidate.id === "swerve-sensor-bundle");
  assert.ok(task);
  assert.equal(task.workTypeId, "robot:manufacturing");
  assert.equal(task.manufacturingDetails?.processId, "3d-print");
  assert.equal(task.manufacturingDetails?.fulfillmentSource, "outsourced");
  assert.deepEqual(task.manufacturingDetails?.part, { kind: "part-definition", partDefinitionId: "pd-swerve-encoder-bracket" });

  const outsourcedTask = task;
  assert.ok(getSnapshot().purchaseItems.some((item) => item.taskId === outsourcedTask.id && item.kind === "manufacturing-service"));
});

test("removePartDefinition clears linked part instances and task references", () => {
  const createdPartDefinition = createPartDefinition({
    name: "Temporary Test Part",
    partNumber: "TMP-001",
    revision: "A",
    type: "custom",
    defaultAcquisitionMethod: "stock",
    materialId: "mat-onyx-filament",
    description: "Temporary fixture for store coverage.",
  });
  assert.equal(createdPartDefinition.isArchived, false);
  const createdPartInstance = createPartInstance({
    partDefinitionId: createdPartDefinition.id,
    intendedSubsystemId: "drive",
    intendedMechanismId: "swerve-module",
    location: { kind: "stock", location: "Test bin" },
  });

  const taskBeforeRetarget = getSnapshot().tasks.find((task) => task.id === "swerve-sensor-bundle")!;
  if (taskBeforeRetarget.status === "complete") resetStore({ ...getSnapshot(), tasks: getSnapshot().tasks.map((task) => task.id === taskBeforeRetarget.id ? { ...task, status: "in-progress" as const } : task) });
  updateTask("swerve-sensor-bundle", {
    partInstanceIds: [createdPartInstance.id],
  });
  resetStore({ ...getSnapshot(), tasks: getSnapshot().tasks.map((task) => task.id === "swerve-sensor-bundle" ? { ...task, completionScopeReviewOrder: undefined } : task) });

  const removed = removePartDefinition(createdPartDefinition.id);
  const snapshot = getSnapshot();

  assert.equal(removed?.id, createdPartDefinition.id);
  assert.equal(
    snapshot.partDefinitions.some((partDefinition) => partDefinition.id === createdPartDefinition.id),
    false,
  );
  assert.equal(
    snapshot.partInstances.some((partInstance) => partInstance.id === createdPartInstance.id),
    false,
  );
  assert.deepEqual(
    snapshot.tasks.find((task) => task.id === "swerve-sensor-bundle")?.partInstanceIds,
    [],
  );
  assert.equal(typeof snapshot.tasks.find((task) => task.id === "swerve-sensor-bundle")?.completionScopeReviewOrder, "number", "part-definition cleanup invalidates the surviving task target scope");
});

test("removeSubsystem clears QA requests for removed tasks", () => {
  const subsystem = createSubsystem({
    projectId: "project-robot-2026",
    name: "QA cleanup root",
    description: "Scenario for QA request cascade behavior.",
    parentSubsystemId: null,
    responsibleEngineerId: "ava",
    mentorIds: ["marco"],
  });
  const childSubsystem = createSubsystem({
    projectId: "project-robot-2026",
    name: "QA cleanup child",
    description: "Creates the task removed with its parent.",
    parentSubsystemId: subsystem.id,
    responsibleEngineerId: null,
    mentorIds: [],
  });
  const generatedTask = getSnapshot().tasks.find((task) =>
    task.title === `Integrate ${childSubsystem.name}`,
  );
  assert.ok(generatedTask);
  updateTask(generatedTask.id, { status: "in-progress", ownerId: "ava", assigneeIds: ["ava"], mentorId: "marco" });
  const taskRequest = createQaRequest({
    projectId: generatedTask.projectId,
    targetRefs: [{ kind: "task", id: generatedTask.id }],
    subject: "Tablet refresh QA",
    mentorId: "marco",
    requestedById: "ava",
  });
  const tasklessRequest = createQaRequest({
    projectId: getSnapshot().projects[0]!.id,
    targetRefs: [{ kind: "project", id: getSnapshot().projects[0]!.id }],
    subject: "General QA",
    mentorId: "marco",
    requestedById: "ava",
  });

  assert.ok(getQaRequests().some((request) => request.id === taskRequest.id));
  assert.ok(getQaRequests().some((request) => request.id === tasklessRequest.id));

  const removed = removeSubsystem(subsystem.id);

  assert.ok(removed);
  assert.equal(
    getQaRequests().some((request) => request.id === taskRequest.id),
    false,
  );
  assert.ok(getQaRequests().some((request) => request.id === tasklessRequest.id));
});

test("removeMember clears linked references across the snapshot", () => {
  updateTask("swerve-sensor-bundle", {
    assigneeIds: ["ava", "marco"],
  });
  const risk = createRisk({ projectId: "project-robot-2026", title: "Owner cleanup", detail: "The owner is being removed.", category: "other", severity: "low", status: "open", blocksWork: false, source: { kind: "manual" }, relatedTargets: [], mitigationTaskId: null, ownerGroupId: null, ownerMemberId: "marco", mitigationDueDate: null });

  const removed = removeMember("marco");
  const snapshot = getSnapshot();

  assert.equal(removed?.id, "marco");
  assert.equal(snapshot.members.some((member) => member.id === "marco"), false);
  assert.deepEqual(
    snapshot.subsystems.find((subsystem) => subsystem.id === "drive")?.mentorIds,
    [],
  );
  assert.equal(
    snapshot.subsystems.find((subsystem) => subsystem.id === "drive")?.isCore,
    true,
  );
  assert.equal(
    snapshot.subsystems.some((subsystem) => subsystem.id === "electrical"),
    false,
  );
  assert.equal(
    snapshot.tasks.find((task) => task.id === "swerve-sensor-bundle")?.mentorId,
    null,
  );
  assert.equal(
    snapshot.tasks.filter((task) => task.mentorId === "marco").length,
    0,
  );
  assert.deepEqual(
    snapshot.tasks.find((task) => task.id === "swerve-sensor-bundle")?.assigneeIds,
    ["ava"],
  );
  assert.deepEqual(
    snapshot.workLogs.find((workLog) => workLog.id === "log-1")?.participantIds,
    ["ava"],
  );
  assert.equal(
    snapshot.attendanceRecords.some((record) => record.memberId === "marco"),
    false,
  );
  assert.ok(snapshot.qaReports.every((report) => !report.participantIds.includes("marco")));
  assert.equal(snapshot.risks.find((item) => item.id === risk.id)?.ownerMemberId, null);
});

test("task milestone requirements infer milestone matches from explicit target requirements", () => {
  const milestone = createMilestone({
    title: "Drive Checkpoint",
    type: "deadline",
    startAt: "2026-06-10T10:00:00-04:00",
    endAt: null,
    isExternal: false,
    description: "Checkpoint for drive subsystem readiness.",
    projectIds: [],
  });

  updateSubsystem("drive", {
    iteration: 3,
  });

  const snapshot = getSnapshot();
  resetStore({
    ...snapshot,
    milestoneRequirements: [
    ...(snapshot.milestoneRequirements ?? []),
    {
      id: "drive-check-iteration",
      milestoneId: milestone.id,
      targetRefs: [{ kind: "subsystem", id: "drive" }],
      conditionType: "iteration",
      conditionValue: "iteration>=2",
      required: true,
      sortOrder: 1,
      notes: "Drive subsystem must be at least iteration 2.",
    },
    {
      id: "drive-check-part-state",
      milestoneId: milestone.id,
      targetRefs: [{ kind: "part-instance", id: "pi-swerve-encoder-bracket-front-left" }],
      conditionType: "workflow-state",
      conditionValue: "state=READY",
      required: true,
      sortOrder: 2,
      notes: "Encoder bracket part instance must be ready.",
    },
    ],
  });

  const matches = getMilestonesForTask("swerve-sensor-bundle");

  const driveMatch = matches.find((match) => match.milestoneId === milestone.id);
  assert.ok(driveMatch);
  assert.equal(driveMatch.isExplicitScheduleRef, false);
  assert.deepEqual(driveMatch.matchedRequirementIds, ["drive-check-iteration"]);
});

test("project-scoped requirements match through project task target inference", () => {
  const milestone = createMilestone({
    title: "Robot Scope Checkpoint",
    type: "deadline",
    startAt: "2026-06-18T09:00:00-04:00",
    endAt: null,
    isExternal: false,
    description: "Scope requirement inferred from milestone project membership.",
    projectIds: [],
  });

  const snapshot = getSnapshot();
  resetStore({
    ...snapshot,
    milestoneRequirements: [
    ...(snapshot.milestoneRequirements ?? []),
    {
      id: "robot-scope-match",
      milestoneId: milestone.id,
      targetRefs: [{ kind: "project", id: "project-robot-2026" }],
      conditionType: "custom",
      conditionValue: "in_scope",
      required: true,
      sortOrder: 1,
      notes: "Robot-project-scoped checkpoint.",
    },
    ],
  });

  const matches = getMilestonesForTask("swerve-sensor-bundle");
  const scopeMatch = matches.find((match) => match.milestoneId === milestone.id);

  assert.ok(scopeMatch);
  assert.equal(scopeMatch.isExplicitScheduleRef, false);
  assert.ok(scopeMatch.matchedRequirementIds.includes("robot-scope-match"));
});

test("explicit schedule milestone references are preserved when no requirement match exists", () => {
  const milestone = createMilestone({
    title: "Direct-Reference Milestone",
    type: "deadline",
    startAt: "2026-07-10T09:00:00-04:00",
    endAt: null,
    isExternal: false,
    description: "Direct schedule reference validation fixture.",
    projectIds: [],
  });

  const updated = updateTask("wire-swerve-module", {
    scheduleRefs: [{ kind: "milestone", id: milestone.id }],
  });
  assert.ok(updated);

  const matches = getMilestonesForTask(updated.id);

  const explicitMatch = matches.find((match) => match.milestoneId === milestone.id);
  assert.ok(explicitMatch);
  assert.equal(explicitMatch.isExplicitScheduleRef, true);
  assert.deepEqual(explicitMatch.matchedRequirementIds, []);
});

test("getTasksForMilestone aggregates inferred and explicit schedule references", () => {
  const milestone = createMilestone({
    title: "Drive Milestone",
    type: "deadline",
    startAt: "2026-08-12T11:00:00-04:00",
    endAt: null,
    isExternal: false,
    description: "Drive milestone that supports inferred and explicit task references.",
    projectIds: [],
  });

  updateSubsystem("drive", {
    iteration: 2,
  });

  const snapshot = getSnapshot();
  resetStore({
    ...snapshot,
    milestoneRequirements: [
    ...(snapshot.milestoneRequirements ?? []),
    {
      id: "drive-readiness-iteration",
      milestoneId: milestone.id,
      targetRefs: [{ kind: "subsystem", id: "drive" }],
      conditionType: "iteration",
      conditionValue: "iteration>=2",
      required: true,
      sortOrder: 1,
      notes: "Drive subsystem must meet the first major milestone.",
    },
    ],
  });

  const auxiliary = createSubsystem({ projectId: "project-robot-2026", name: "Auxiliary", description: "Explicit milestone-only fixture", parentSubsystemId: null, responsibleEngineerId: null, mentorIds: [] });
  const explicitTask = updateTask("wire-swerve-module", {
    subsystemIds: [auxiliary.id],
    mechanismIds: [],
    partInstanceIds: [],
    scheduleRefs: [{ kind: "milestone", id: milestone.id }],
  });
  assert.ok(explicitTask);

  const matches = getTasksForMilestone(milestone.id);

  const inferredTask = matches.find((match) =>
    match.taskId === "swerve-sensor-bundle",
  );
  const explicitTaskMatch = matches.find((match) => match.taskId === explicitTask.id);

  assert.ok(inferredTask);
  assert.equal(inferredTask.isExplicitScheduleRef, false);
  assert.deepEqual(inferredTask.matchedRequirementIds, ["drive-readiness-iteration"]);

  assert.ok(explicitTaskMatch);
  assert.equal(explicitTaskMatch.isExplicitScheduleRef, true);
  assert.deepEqual(explicitTaskMatch.matchedRequirementIds, []);
});


test("task hours follow work log create, resize, move and delete", () => {
  const hours = (id: string) => getSnapshot().tasks.find((task) => task.id === id)!.actualHours;
  const first = "wire-swerve-module";
  const second = "swerve-sensor-bundle";
  const beforeFirst = hours(first);
  const beforeSecond = hours(second);
  const log = createWorkLog({ taskId: first, date: "2026-09-09", hours: 2, participantIds: ["ava"], notes: "Evidence" });
  assert.equal(hours(first), beforeFirst + 2);
  updateWorkLog(log.id, { hours: 3 });
  assert.equal(hours(first), beforeFirst + 3);
  updateWorkLog(log.id, { taskId: second });
  assert.equal(hours(first), beforeFirst);
  assert.equal(hours(second), beforeSecond + 3);
  removeWorkLog(log.id);
  assert.equal(hours(second), beforeSecond);
});


test("task targets preserve kind order, first-target context, and unique array links", () => {
  const snapshot = getSnapshot();
  const task = snapshot.tasks[0];
  const targets = {
    workstreamIds: ["shared", "shared", "primary-workstream"],
    subsystemIds: ["shared", "primary-subsystem"],
    mechanismIds: ["mechanism", "mechanism"],
    partInstanceIds: ["part"],
    scheduleRefs: [{ kind: "milestone" as const, id: "milestone" }],
  };
  resetStore({
    ...snapshot,
    tasks: snapshot.tasks.map((item) => item.id === task.id ? { ...item, status: "in-progress" as const } : item),
    workstreams: [...snapshot.workstreams, ...["shared", "primary-workstream"].map((id) => ({ ...snapshot.workstreams[0], id, projectId: task.projectId }))],
    subsystems: [...snapshot.subsystems, ...["shared", "primary-subsystem"].map((id) => ({ ...snapshot.subsystems[0], id, projectId: task.projectId }))],
    mechanisms: [...snapshot.mechanisms, { ...snapshot.mechanisms[0], id: "mechanism", subsystemId: "shared" }],
    partInstances: [...snapshot.partInstances, { ...snapshot.partInstances[0], id: "part", intendedSubsystemId: "shared", intendedMechanismId: "mechanism", location: { kind: "installed", subsystemId: "shared", mechanismId: "mechanism" } }],
    milestones: [...snapshot.milestones, { ...snapshot.milestones[0], id: "milestone" }],
  });
  updateTask(task.id, targets);

  const links = getTaskTargets().filter((link) => link.taskId === task.id);
  assert.deepEqual(links.map((link) => [link.targetType, link.targetId]), [
    ["project", task.projectId],
    ["workstream", "shared"],
    ["workstream", "primary-workstream"],
    ["subsystem", "shared"],
    ["subsystem", "primary-subsystem"],
    ["mechanism", "mechanism"],
    ["part-instance", "part"],
    ["milestone", "milestone"],
  ]);
  for (const link of links) {
    assert.equal(link.id, `${task.id}:${link.targetType}:${link.targetId}`);
    assert.equal(link.taskTitle, task.title);
    assert.equal(link.projectId, task.projectId);
    assert.equal(link.workstreamId, "shared");
    assert.equal(link.subsystemId, "shared");
  }

  updateTask(task.id, { scheduleRefs: [] });
  assert.deepEqual(getTaskTargets().filter((link) => link.taskId === task.id), links.slice(0, -1));
});


test("missing update targets leave the published snapshot and audit trail untouched", () => {
  const before = getSnapshot();
  for (const update of [
    updateProject, updateWorkstream, updateRisk, updateMaterial, updateArtifact,
    updateMember, updatePartDefinition, updateSubsystem, updateMechanism,
    updateWorkLog, updatePurchaseItem,
  ]) {
    assert.equal(update("missing-update-target", {}), null);
    assert.equal(getSnapshot(), before);
  }
});

test("prepared updates retain detached results, audit changes, and reject invalid publication", () => {
  const material = createMaterial({
    name: "Update contract stock", category: "metal", unit: "sheet",
    reorderPoint: 1, location: "Rack", preferredVendorId: "vendor-tutorial-supplier", notes: "Retain notes",
  });
  createMaterialTransaction(material.id, { operationId: "opening-five", movementType: "receipt", quantity: 5, reason: "Initial receipt" });
  const before = getSnapshot();
  const updated = updateMaterial(material.id, { notes: "Retain notes updated" });
  assert.ok(updated);
  assert.equal(updated.notes, "Retain notes updated");
  assert.equal(before.materials.find((item) => item.id === material.id)?.onHandQuantity, 5);
  const published = getSnapshot();
  assert.deepEqual(published.materials.find((item) => item.id === material.id), updated);
  assert.deepEqual(published.actions?.at(-1)?.changedFields, ["notes"]);
  updated.onHandQuantity = 99;
  assert.equal(getSnapshot().materials.find((item) => item.id === material.id)?.onHandQuantity, 5);
  updateMaterial(material.id, { onHandQuantity: 3 } as unknown as Parameters<typeof updateMaterial>[1]);
  assert.equal(getSnapshot().materials.find((item) => item.id === material.id)?.onHandQuantity, 5);
  const afterQuantityAttempt = getSnapshot();

  const unchanged = updateMaterial(material.id, {});
  assert.equal(unchanged?.onHandQuantity, 5);
  assert.equal(getSnapshot().actions?.length, (afterQuantityAttempt.actions?.length ?? 0) + 1);
  assert.deepEqual(getSnapshot().actions?.at(-1)?.changedFields, []);
});


test("task commands reject invalid links and people without publishing data or audits", () => {
  const before = getSnapshot();
  const task = before.tasks[0];
  for (const input of [{ projectId: "missing-project" }, { workTypeId: "missing-work-type" }, { ownerId: "missing-member" }, { scheduleRefs: [{ kind: "event" as const, id: "missing-event" }] }]) {
    assert.throws(() => updateTask(task.id, input), /does not exist|do not exist|does not belong/);
    assert.equal(getSnapshot(), before);
    assert.throws(() => createTask({ ...JSON.parse(JSON.stringify(task)), ...input, status: "not-started" }), /does not exist|do not exist|does not belong/);
    assert.equal(getSnapshot(), before);
  }
});

test("snapshot owners isolate records, tutorial sessions and mutation queues", async () => {
  const first = createPlatformStore({ durability: "memory" });
  const second = createPlatformStore({ durability: "memory" });
  await first.run(async () => {
    const transaction = await acquireSnapshotMutation();
    transaction.enter();
    updateTask(getSnapshot().tasks[0].id, { title: "First owner edit" });
    await second.run(async () => {
      const otherTransaction = await acquireSnapshotMutation();
      otherTransaction.enter();
      assert.notEqual(getSnapshot().tasks[0].title, "First owner edit");
      updateTask(getSnapshot().tasks[0].id, { title: "Second owner edit" });
      await otherTransaction.commit();
      otherTransaction.release();
    });
    assert.equal(getSnapshot().tasks[0].title, "First owner edit");
    await transaction.commit();
    transaction.release();
  });
  assert.equal(first.run(() => getSnapshot().tasks[0].title), "First owner edit");
  assert.equal(second.run(() => getSnapshot().tasks[0].title), "Second owner edit");
  first.run(() => startInteractiveTutorialSession("shared-user"));
  first.run(() => runWithInteractiveTutorialSession("shared-user", () => {
    updateTask(getSnapshot().tasks[0].id, { title: "First owner tutorial" });
  }));
  second.run(() => startInteractiveTutorialSession("shared-user"));
  assert.equal(first.run(() => runWithInteractiveTutorialSession("shared-user", () => getSnapshot().tasks[0].title)), "First owner tutorial");
  assert.notEqual(second.run(() => runWithInteractiveTutorialSession("shared-user", () => getSnapshot().tasks[0].title)), "First owner tutorial");
});


test("task commands infer ancestors for nested targets before validating links", () => {
  const before = getSnapshot();
  const part = before.partInstances.find((record) => record.intendedMechanismId)!;
  assert.ok(part);
  const task = before.tasks.find((record) => record.projectId === before.subsystems.find((subsystem) => subsystem.id === part.intendedSubsystemId)?.projectId)!;
  const updated = updateTask(task.id, { subsystemIds: [], mechanismIds: [], partInstanceIds: [part.id] });
  assert.ok(updated);
  assert.ok(updated.subsystemIds.includes(part.intendedSubsystemId!));
  assert.ok(updated.mechanismIds.includes(part.intendedMechanismId!));
});


test("generated tasks inherit eligible contributors or an explicit creator before atomic publication", () => {
  const parent = createSubsystem({ projectId: "project-robot-2026", name: "Unassigned parent", description: "Creator ownership fixture", parentSubsystemId: null, responsibleEngineerId: null, mentorIds: [] });
  const initial = getSnapshot();
  assert.throws(() => createMechanism({ subsystemId: "missing-parent", name: "Invalid parent", description: "Atomic fixture" }, { actorMemberId: "ava" }), /subsystem does not exist/);
  assert.equal(getSnapshot(), initial);
  const mechanismInput = { subsystemId: parent.id, name: "Creator wiring", description: "Generated task fixture" };
  const childInput = { projectId: parent.projectId, name: "Creator integration", description: "Generated task fixture", parentSubsystemId: parent.id, responsibleEngineerId: null, mentorIds: [] };
  for (const actorMemberId of [undefined, "maya", "missing-creator"]) {
    const before = getSnapshot();
    assert.throws(() => createMechanism(mechanismInput, { actorMemberId }), /Assign a student\/lead engineer or mentor/);
    assert.equal(getSnapshot(), before);
    assert.throws(() => createSubsystem(childInput, { actorMemberId }), /Assign a student\/lead engineer or mentor/);
    assert.equal(getSnapshot(), before);
  }
  const mechanism = createMechanism(mechanismInput, { actorMemberId: "ava", requestId: "creator-wiring" });
  const wiring = getSnapshot().tasks.find((task) => task.mechanismIds.includes(mechanism.id))!;
  assert.equal(wiring.ownerId, "ava");
  assert.equal(wiring.mentorId, null);
  const child = createSubsystem(childInput, { actorMemberId: "jordan", requestId: "creator-integration" });
  const integration = getSnapshot().tasks.find((task) => task.title === `Integrate ${child.name}`)!;
  assert.equal(integration.ownerId, null);
  assert.equal(integration.mentorId, "jordan");
  for (const requestId of ["creator-wiring", "creator-integration"]) {
    const audits = getSnapshot().actions!.filter((action) => action.requestId === requestId);
    assert.equal(audits.length, 2);
    assert.equal(new Set(audits.map((action) => action.id)).size, 2);
    assert.ok(audits.every((action) => action.actorMemberId === (requestId === "creator-wiring" ? "ava" : "jordan")));
  }
  const inherited = createMechanism({ ...mechanismInput, subsystemId: "drive", name: "Inherited wiring" }, { actorMemberId: "maya" });
  const inheritedTask = getSnapshot().tasks.find((task) => task.mechanismIds.includes(inherited.id))!;
  assert.equal(inheritedTask.ownerId, "ava");
  assert.equal(inheritedTask.mentorId, "marco");
});


test("generated tasks reject missing or inactive workflow work types without publishing", () => {
  const seed = getSnapshot();
  for (const remove of [false, true]) {
    resetStore({ ...seed, workTypes: remove
      ? seed.workTypes.filter((type) => !["robot:electrical-wiring", "robot:testing"].includes(type.id))
      : seed.workTypes.map((type) => ["robot:electrical-wiring", "robot:testing"].includes(type.id) ? { ...type, isActive: false } : type),
    });
    const before = getSnapshot();
    assert.throws(() => createMechanism({ subsystemId: "drive", name: "Missing wiring workflow", description: "No fallback" }), /active electrical-wiring work type/);
    assert.equal(getSnapshot(), before);
    assert.throws(() => createSubsystem({ projectId: "project-robot-2026", parentSubsystemId: "drive", name: "Missing integration workflow", description: "No fallback", responsibleEngineerId: null, mentorIds: [] }), /active testing work type/);
    assert.equal(getSnapshot(), before);
  }
});


test("member commands preserve task people across role changes and deletion", () => {
  const task = getSnapshot().tasks.find((record) => record.ownerId && record.mentorId)!;
  const before = getSnapshot();
  assert.throws(() => updateMember(task.ownerId!, { role: "mentor" }), /Reassign.*before changing this person's role/);
  assert.equal(getSnapshot(), before);
  assert.throws(() => updateMember(task.mentorId!, { role: "student" }), /Reassign.*before changing this person's role/);
  assert.equal(getSnapshot(), before);
  const contributor = createMember({ name: "Only Task Contributor", role: "student" });
  const sole = createTask({ ...JSON.parse(JSON.stringify(task)), status: "not-started", title: "Sole contributor task", ownerId: contributor.id, assigneeIds: [contributor.id], mentorId: null });
  const assigned = getSnapshot();
  assert.throws(() => removeMember(contributor.id), /Reassign 1 task before removing this person/);
  assert.equal(getSnapshot(), assigned);
  updateTask(sole.id, { mentorId: task.mentorId });
  assert.ok(removeMember(contributor.id));
  const retained = getSnapshot().tasks.find((record) => record.id === sole.id)!;
  assert.equal(retained.ownerId, null);
  assert.deepEqual(retained.assigneeIds, []);
  assert.equal(retained.mentorId, task.mentorId);
});

test("removing a QA mentor atomically cancels the request and reopens work for its remaining contributor", () => {
  const snapshot = getSnapshot();
  const task = snapshot.tasks.find((record) => record.status === "in-progress" && !record.isBlocked && !snapshot.taskDependencies.some((dependency) => dependency.taskId === record.id))!;
  const mentor = createMember({ name: "Temporary QA Mentor", role: "mentor" });
  const request = createQaRequest({ targetRefs: [{ kind: "task", id: task.id }], subject: "Mentor removal QA", mentorId: mentor.id, requestedById: task.ownerId });
  const removed = removeMember(mentor.id, { actorMemberId: "maya", requestId: "cancel-mentor-qa" });
  assert.ok(removed);
  const after = getSnapshot();
  assert.ok(!after.qaRequests!.some((record) => record.id === request.id));
  const reopened = after.tasks.find((record) => record.id === task.id)!;
  assert.equal(reopened.status, "in-progress");
  assert.equal(reopened.mentorId, null);
  assert.equal(reopened.ownerId, task.ownerId);
  assert.equal(after.actions!.at(-1)!.actorMemberId, "maya");
  assert.deepEqual(after.actions!.at(-1)!.detailsJson?.cancelledQaTaskIds, [task.id]);
});

test("hierarchy deletion removes dependency owners while retaining missing-target blockers", () => {
  const snapshot = getSnapshot();
  const removableSubsystem = snapshot.subsystems.find((subsystem) => {
    const scopedTasks = snapshot.tasks.filter((task) => task.subsystemIds.includes(subsystem.id));
    return scopedTasks.length > 0 && scopedTasks.every((task) => !hasCorrectiveHistory(snapshot, task.id));
  })!;
  const removedTask = snapshot.tasks.find((task) => task.subsystemIds.includes(removableSubsystem.id))!;
  const remainingTask = snapshot.tasks.find((task) => task.projectId !== removedTask.projectId && task.id !== removedTask.id)!;
  assert.ok(removedTask && remainingTask);
  resetStore({ ...snapshot, purchaseItems: snapshot.purchaseItems.map((item) => ({ ...item, taskId: remainingTask.id })), taskDependencies: [
    { id: "removed-owner", dependencyType: "hard", taskId: removedTask.id, kind: "task", refId: remainingTask.id, requiredState: "complete", createdAt: new Date().toISOString() },
    { id: "remaining-owner", dependencyType: "hard", taskId: remainingTask.id, kind: "task", refId: removedTask.id, requiredState: "complete", createdAt: new Date().toISOString() },
  ] });
  removeSubsystem(removableSubsystem.id);
  assert.deepEqual(getSnapshot().taskDependencies.map((dependency) => dependency.id), ["remaining-owner"]);
});

test("manufacturing part definitions require retargeting before deletion", () => {
  const task = getSnapshot().tasks.find((task) => task.manufacturingDetails?.part.kind === "part-definition")!;
  assert.ok(task.manufacturingDetails?.part.kind === "part-definition");
  const partId = task.manufacturingDetails.part.partDefinitionId;
  assert.throws(() => removePartDefinition(partId), /used by manufacturing/);
  assert.ok(getSnapshot().partDefinitions.some((part) => part.id === partId));
});

test("mechanism cross-project moves reject without changing tasks or placements", () => {
  const before = getSnapshot();
  const mechanism = before.mechanisms[0]!;
  const oldSubsystem = before.subsystems.find((subsystem) => subsystem.id === mechanism.subsystemId)!;
  const destination = before.subsystems.find((subsystem) => subsystem.projectId !== oldSubsystem.projectId)!;
  assert.ok(destination);
  assert.throws(() => updateMechanism(mechanism.id, { subsystemId: destination.id }), /cannot move between projects/);
  assert.deepEqual(getSnapshot(), before);
});

test("within-project mechanism moves retain ancestors required by other task targets", () => {
  const before = getSnapshot();
  const mechanism = before.mechanisms[0]!;
  const source = before.subsystems.find((subsystem) => subsystem.id === mechanism.subsystemId)!;
  const destination = before.subsystems.find((subsystem) => subsystem.projectId === source.projectId && subsystem.id !== source.id)!;
  const otherMechanism = { ...mechanism, id: "unmoved-mechanism" };
  const task = before.tasks.find((task) => task.projectId === source.projectId)!;
  resetStore({
    ...before,
    mechanisms: [...before.mechanisms, otherMechanism],
    tasks: before.tasks.map((item) => {
      const affected = item.id === task.id
        ? { ...item, subsystemIds: [source.id], mechanismIds: [mechanism.id, otherMechanism.id], partInstanceIds: [] }
        : item;
      return affected.mechanismIds.includes(mechanism.id) ? { ...affected, status: "in-progress" as const } : affected;
    }),
  });
  updateMechanism(mechanism.id, { subsystemId: destination.id });
  const saved = getSnapshot().tasks.find((item) => item.id === task.id)!;
  assert.deepEqual(new Set(saved.subsystemIds), new Set([destination.id, source.id]));
  assert.equal(saved.projectId, task.projectId);
  assert.deepEqual(saved.workstreamIds, task.workstreamIds);
  assert.doesNotThrow(() => updateTask(task.id, { title: "Moved mechanism remains editable" }));
});

test("task removal removes attributed help and retains missing hard dependency targets", () => {
  const snapshot = getSnapshot();
  const task = snapshot.tasks.find((item) => !hasCorrectiveHistory(snapshot, item.id))!;
  const remaining = snapshot.tasks.find((item) => item.id !== task.id)!;
  createRisk({ projectId: task.projectId, title: "Help requested", detail: "Need a mentor", category: "help", severity: "medium", status: "open", blocksWork: false, source: { kind: "task", id: task.id }, relatedTargets: [{ kind: "task", id: task.id }], mitigationTaskId: null, ownerGroupId: null });
  const before = getSnapshot();
  resetStore({ ...before,
    purchaseItems: before.purchaseItems.map((item) => item.taskId === task.id ? { ...item, taskId: remaining.id } : item),
    taskDependencies: [{ id: "missing-blocker", taskId: remaining.id, kind: "task", refId: task.id, requiredState: "complete", dependencyType: "hard", createdAt: new Date().toISOString() }],
  });
  removeTask(task.id, { actorMemberId: "deleting-mentor", requestId: "delete-request" });
  const action = getSnapshot().actions!.at(-1)!;
  assert.equal(action.actorMemberId, "deleting-mentor");
  assert.equal(action.requestId, "delete-request");
  const replacement = createTask({ ...JSON.parse(JSON.stringify(task)), title: task.title, status: "not-started" });
  assert.notEqual(replacement.id, task.id);
  assert.ok(!getSnapshot().risks.some((risk) => risk.source.kind === "task" && risk.source.id === task.id));
  assert.equal(getSnapshot().taskDependencies[0]?.refId, task.id);
});
