import assert from "node:assert/strict";
import { test } from "node:test";
import { withWorkflowAuthApp, createWorkflowAuthHeaders } from "./helpers/workflowAuth";
import { createQaReport, createQaRequest, createReportFinding, createRisk, createWorkLog, getSnapshot, resetStore, updateTask } from "../src/data/store";

const env = { API_RATE_LIMIT_MAX_REQUESTS: "100" };

test("only roster-linked mentor review applies QA approval and completion gate", async () => {
  await withWorkflowAuthApp(async ({ app }) => {
    const snapshot = getSnapshot();
    const task = snapshot.tasks.find((item) => !item.isBlocked && !snapshot.taskDependencies.some((edge) => edge.taskId === item.id))!;
    const member = snapshot.members[0]!;
    const existingOrders = [
      ...snapshot.qaReports.map((report) => report.reviewOrder ?? 0),
      ...snapshot.testResults.map((result) => result.verificationOrder ?? 0),
      ...[...snapshot.qaFindings, ...snapshot.testFindings].flatMap((finding) => (finding.retests ?? []).map((retest) => retest.verificationOrder ?? 0)),
    ];
    const restoredScopeWatermark = Math.max(snapshot.qaReviewSequence ?? 0, ...existingOrders) + 17;
    resetStore({
      ...snapshot,
      qaReviewSequence: 1,
      tasks: snapshot.tasks.map((item) => item.id === task.id ? { ...item, completionScopeReviewOrder: restoredScopeWatermark } : item),
      workLogs: snapshot.workLogs.filter((item) => item.taskId !== task.id),
    });
    updateTask(task.id, { status: "waiting-for-qa", requiresDocumentation: false });
    const initialTaskCount = getSnapshot().tasks.length;
    const payload = { reportType: "qa", projectId: task.projectId, targetRefs: [{ kind: "task", id: task.id }], createdByMemberId: member.id, participantIds: [member.id], mentorId: null, requestedById: null, result: "pass", summary: "QA", notes: "Pass", evidenceNotes: "Synthetic only", createdAt: "2099-01-01T00:00:00.000Z", status: "submitted", reviewedById: "spoofed-reviewer", reviewedAt: "2099-01-01T00:00:00.000Z" };
    const lead = await createWorkflowAuthHeaders("lead");
    const draft = await app.inject({ method: "POST", url: "/api/qa-reports/submit", headers: lead, payload: { ...payload, status: "draft" } });
    assert.equal(draft.statusCode, 201, draft.body);
    assert.equal(draft.json().item.status, "draft");
    assert.equal(getSnapshot().tasks.length, initialTaskCount, "draft evidence creates no corrective task");
    const submitted = await app.inject({ method: "POST", url: "/api/qa-reports/submit", headers: lead, payload });
    assert.equal(submitted.statusCode, 201, submitted.body);
    assert.equal(submitted.json().item.status, "submitted");
    assert.equal(getSnapshot().tasks.length, initialTaskCount, "a submitted pass creates no corrective task");
    assert.equal(getSnapshot().tasks.find((item) => item.id === task.id)?.status, "waiting-for-qa");
    const mentor = await createWorkflowAuthHeaders("mentor");
    assert.equal((await app.inject({ method: "POST", url: "/api/qa-reports", headers: mentor, payload: { ...payload, status: "reviewed" } })).statusCode, 400, "report creation cannot bypass the reviewed transition");
    const genericReviewed = await app.inject({ method: "POST", url: "/api/reports", headers: mentor, payload: { ...payload, reportType: "qa", status: "reviewed", summary: payload.summary } });
    assert.equal(genericReviewed.statusCode, 400, "generic report creation rejects direct reviewed status with transition-route guidance");
    assert.match(genericReviewed.json().message, /POST \/api\/qa-reports\/submit/);
    const insufficient = await app.inject({ method: "POST", url: "/api/qa-reports/submit", headers: mentor, payload: { ...payload, status: "reviewed" } });
    assert.equal(insufficient.statusCode, 201, insufficient.body);
    assert.equal(getSnapshot().tasks.find((item) => item.id === task.id)?.status, "in-progress", "a reviewed task without required work-log evidence returns to work");
    createWorkLog({ taskId: task.id, date: "2026-10-15", hours: 1, participantIds: [member.id], notes: "Synthetic verification evidence" });
    createQaRequest({
      projectId: task.projectId, subject: "Ready after work log", targetRefs: [{ kind: "task", id: task.id }],
      mentorId: snapshot.members.find((item) => item.role === "mentor")!.id,
      requestedById: snapshot.members.find((item) => item.role === "lead")!.id,
    });
    const reviewed = await app.inject({ method: "POST", url: "/api/qa-reports/submit", headers: mentor, payload: { ...payload, status: "reviewed" } });
    assert.equal(reviewed.statusCode, 201, reviewed.body);
    const saved = reviewed.json().item;
    const reviewer = getSnapshot().members.find((item) => item.email === "jordan.lee@mecorobotics.org")!;
    assert.equal(saved.reviewedById, reviewer.id);
    assert.notEqual(saved.reviewedAt, payload.reviewedAt);
    assert.ok(restoredScopeWatermark > (snapshot.qaReviewSequence ?? 0));
    assert.ok(saved.reviewOrder > restoredScopeWatermark, "fresh authenticated approval follows a restored task scope watermark");
    assert.equal(getSnapshot().qaReviewSequence, saved.reviewOrder);
    assert.equal(saved.createdAt, payload.createdAt);
    assert.equal(getSnapshot().tasks.find((item) => item.id === task.id)?.status, "complete");
  }, { env });
});

test("authenticated completion rejects unresolved hard dependencies on the candidate task", async () => {
  await withWorkflowAuthApp(async ({ app }) => {
    const initial = getSnapshot();
    const task = initial.tasks.find((item) => item.id === "swerve-sensor-bundle")!;
    const prerequisite = initial.tasks.find((item) => item.id !== task.id && item.status === "complete")!;
    const memberId = task.ownerId ?? initial.members[0]!.id;
    const mentor = await createWorkflowAuthHeaders("mentor");

    const reopened = await app.inject({ method: "PATCH", url: `/api/tasks/${task.id}`, headers: mentor, payload: { status: "in-progress", requiresDocumentation: false } });
    assert.equal(reopened.statusCode, 200, reopened.body);
    updateTask(task.id, { status: "waiting-for-qa" });
    const freshPass = await app.inject({ method: "POST", url: "/api/qa-reports/submit", headers: mentor, payload: {
      reportType: "qa", projectId: task.projectId, targetRefs: [{ kind: "task", id: task.id }],
      createdByMemberId: memberId, participantIds: [memberId], mentorId: null, requestedById: null,
      result: "pass", summary: "Prerequisite guard", notes: "Synthetic passing review", status: "reviewed",
      createdAt: new Date().toISOString(), reviewedById: null, reviewedAt: null,
    } });
    assert.equal(freshPass.statusCode, 201, freshPass.body);
    assert.equal(getSnapshot().tasks.find((item) => item.id === task.id)?.status, "complete");

    const reopenedAgain = await app.inject({ method: "PATCH", url: `/api/tasks/${task.id}`, headers: mentor, payload: { status: "in-progress" } });
    assert.equal(reopenedAgain.statusCode, 200, reopenedAgain.body);
    const existing = initial.taskDependencies.filter(edge => edge.taskId === task.id)
      .map(({ id, createdAt, ...fields }) => fields);
    const dependency = { taskId: task.id, kind: "task", refId: prerequisite.id, requiredState: "in-progress", dependencyType: "hard" };
    const blocked = [...existing, dependency];
    const added = await app.inject({
      method: "PATCH", url: `/api/tasks/${task.id}`, headers: mentor,
      payload: { dependencyEdit: { before: existing, after: blocked } },
    });
    assert.equal(added.statusCode, 200, added.body);
    const beforeRejectedCompletion = getSnapshot();
    const rejected = await app.inject({ method: "PATCH", url: `/api/tasks/${task.id}`, headers: mentor, payload: { status: "complete" } });
    assert.equal(rejected.statusCode, 409, rejected.body);
    assert.deepEqual(getSnapshot(), beforeRejectedCompletion, "unresolved hard dependency rejection publishes no task or audit changes");

    const accepted = await app.inject({
      method: "PATCH", url: `/api/tasks/${task.id}`, headers: mentor,
      payload: { status: "complete", dependencyEdit: {
        before: blocked, after: [...existing, { ...dependency, requiredState: "complete" }],
      } },
    });
    assert.equal(accepted.statusCode, 200, accepted.body);
    assert.equal(getSnapshot().tasks.find((item) => item.id === task.id)?.status, "complete", "completion succeeds after the prerequisite condition is satisfied");
  }, { env });
});

test("finding retest is authorized, attributed, audited and closes only its linked risk", async () => {
  await withWorkflowAuthApp(async ({ app }) => {
    const snapshot = getSnapshot();
    const task = snapshot.tasks[0]!;
    const report = createQaReport({ projectId: task.projectId, targetRefs: [{ kind: "task", id: task.id }], participantIds: [], result: "minor-fix", notes: "Synthetic issue", mentorId: null, requestedById: null });
    const reportSnapshot = getSnapshot();
    const reportWithApproval = { ...report, status: "reviewed" as const, reviewedById: reportSnapshot.members.find((item) => item.role === "mentor")!.id, reviewedAt: new Date().toISOString(), reviewOrder: (reportSnapshot.qaReviewSequence ?? 0) + 1, inspectedPartInstanceIds: task.partInstanceIds, targetRevisions: Object.fromEntries(task.partInstanceIds.flatMap((id) => { const part = reportSnapshot.partInstances.find((item) => item.id === id); const definition = part && reportSnapshot.partDefinitions.find((item) => item.id === part.partDefinitionId); return part && definition ? [[definition.id, definition.revision]] : []; })), followUpTaskId: task.id, followUpRiskId: "pending" };
    resetStore({ ...reportSnapshot, qaReviewSequence: reportWithApproval.reviewOrder, qaReports: reportSnapshot.qaReports.map((item) => item.id === report.id ? reportWithApproval : item) });
    const risk = createRisk({ projectId: task.projectId, title: "Finding risk", detail: "Synthetic", category: "qa", severity: "medium", status: "open", blocksWork: true, source: { kind: "report", id: report.id }, relatedTargets: [{ kind: "task", id: task.id }], mitigationTaskId: task.id, ownerGroupId: null });
    const approvedReport = getSnapshot().qaReports.find((item) => item.id === report.id)!;
    resetStore({ ...getSnapshot(), qaReports: getSnapshot().qaReports.map((item) => item.id === report.id ? { ...approvedReport, followUpRiskId: risk.id } : item) });
    const otherRisk = createRisk({ projectId: task.projectId, title: "Unrelated risk", detail: "Keep open", category: "qa", severity: "low", status: "open", blocksWork: false, source: { kind: "manual" }, relatedTargets: [{ kind: "task", id: task.id }], mitigationTaskId: null, ownerGroupId: null });
    const finding = createReportFinding({ reportId: report.id, targetRefs: [{ kind: "task", id: task.id }], issueType: "Connector check", severity: "medium", notes: "Synthetic finding", spawnedTaskId: task.id, spawnedRiskId: risk.id, spawnedIterationId: null })!;
    const sharedFinding = createReportFinding({ reportId: report.id, targetRefs: [{ kind: "task", id: task.id }], issueType: "Shared risk issue", severity: "low", notes: "Keep shared risk open", spawnedTaskId: task.id, spawnedRiskId: risk.id, spawnedIterationId: null })!;
    assert.equal(getSnapshot().risks.find((item) => item.id === risk.id)?.mitigationTaskId, task.id);
    const taskSnapshot = getSnapshot();
    const crossCategoryFinding = { id: finding.id, reportId: null, testResultId: "same-id-test-result", targetRefs: finding.targetRefs, projectId: task.projectId, title: "Same ID test finding", detail: "Cross-category risk owner", severity: "medium" as const, status: "open" as const, createdAt: new Date().toISOString(), updatedAt: new Date().toISOString(), riskId: risk.id };
    resetStore({ ...taskSnapshot, tasks: taskSnapshot.tasks.map((item) => item.id === task.id ? { ...item, status: "complete" as const } : item), testFindings: [...taskSnapshot.testFindings, crossCategoryFinding] });
    assert.equal(getSnapshot().qaFindings.find((item) => item.id === finding.id)?.status, "open", "task completion does not resolve inspection finding");
    const route = `/api/report-findings/${finding.id}/retest`;
    const lead = await createWorkflowAuthHeaders("lead");
    assert.equal((await app.inject({ method: "POST", url: route, headers: lead, payload: { sourceType: "qa", result: "pass", notes: "rechecked" } })).statusCode, 403);
    const mentor = await createWorkflowAuthHeaders("mentor");
    const list = async (url: string) => {
      const response = await app.inject({ method: "GET", url, headers: mentor });
      assert.equal(response.statusCode, 200, response.body);
      return response.json().items as { id: string }[];
    };
    const reports = await list("/api/reports?projectId=" + task.projectId);
    assert.ok(reports.some(item => item.id === report.id));
    assert.deepEqual(await list("/api/reports?seasonId=missing"), []);
    const findings = await list("/api/report-findings?projectId=" + task.projectId);
    assert.equal(findings.filter(item => item.id === finding.id).length, 2);
    assert.deepEqual(await list("/api/report-findings?seasonId=missing"), []);
    const ambiguous = await app.inject({ method: "POST", url: route, headers: mentor, payload: { result: "pass", notes: "Verified repair" } });
    assert.equal(ambiguous.statusCode, 409, "same-ID findings still require category disambiguation");
    const response = await app.inject({ method: "POST", url: route, headers: mentor, payload: { sourceType: "qa", result: "pass", notes: "Verified repair", evidenceNotes: "Synthetic continuity pass" } });
    assert.equal(response.statusCode, 200, response.body);
    const after = getSnapshot();
    const saved = after.qaFindings.find((item) => item.id === finding.id)!;
    assert.equal(saved.status, "resolved");
    assert.equal(after.testFindings.find((item) => item.id === finding.id)?.status, "open", "the same-ID finding in the other category remains open");
    assert.equal(saved.retests?.[0]?.reviewedById, after.members.find((item) => item.email === "jordan.lee@mecorobotics.org")?.id);
    assert.equal(after.risks.find((item) => item.id === risk.id)?.status, "open", "one finding cannot resolve a risk still linked to another open finding");
    assert.equal(after.risks.find((item) => item.id === otherRisk.id)?.status, "open");
    assert.ok(after.actions?.some((item) => item.entityType === "qa-finding-retest" && item.entityId === finding.id && item.actorMemberId === saved.retests?.[0]?.reviewedById));
    const secondPass = await app.inject({ method: "POST", url: `/api/report-findings/${sharedFinding.id}/retest`, headers: mentor, payload: { result: "pass", notes: "Verified second issue" } });
    assert.equal(secondPass.statusCode, 200, secondPass.body);
    assert.equal(getSnapshot().risks.find((item) => item.id === risk.id)?.status, "open", "a risk shared by multiple findings is never owned by one finding's retest");
    const keyedPayload = { operationId: "retry-key", sourceType: "qa", result: "fail", notes: "Keyed verification" };
    const keyedFirst = await app.inject({ method: "POST", url: route, headers: mentor, payload: keyedPayload });
    assert.equal(keyedFirst.statusCode, 200, keyedFirst.body);
    const countAfterFirst = getSnapshot().qaFindings.find((item) => item.id === finding.id)!.retests!.length;
    const replay = await app.inject({ method: "POST", url: route, headers: mentor, payload: keyedPayload });
    assert.equal(replay.statusCode, 200, replay.body);
    assert.equal(getSnapshot().qaFindings.find((item) => item.id === finding.id)!.retests!.length, countAfterFirst);
    assert.equal(replay.json().item.retests.at(-1).operationId, "retry-key");
    const changed = await app.inject({ method: "POST", url: route, headers: mentor, payload: { ...keyedPayload, notes: "Changed payload" } });
    assert.equal(changed.statusCode, 409);
    assert.equal(getSnapshot().qaFindings.find((item) => item.id === finding.id)!.retests!.length, countAfterFirst);
    const admin = await createWorkflowAuthHeaders("admin");
    assert.equal((await app.inject({ method: "POST", url: route, headers: admin, payload: keyedPayload })).statusCode, 200, "same key is independent across authenticated reviewers");
    assert.equal(getSnapshot().qaFindings.find((item) => item.id === finding.id)!.retests!.length, countAfterFirst + 1);
    assert.equal((await app.inject({ method: "POST", url: route, headers: mentor, payload: { result: "fail", notes: "Ambiguous" } })).statusCode, 409);
    const explicitTest = await app.inject({ method: "POST", url: route, headers: mentor, payload: { sourceType: "test", result: "fail", notes: "Disambiguated" } });
    assert.equal(explicitTest.statusCode, 200, explicitTest.body);
    assert.equal(explicitTest.json().item.sourceType, "test");
  }, { env });
});
