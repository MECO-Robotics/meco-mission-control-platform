import assert from "node:assert/strict";
import { test } from "node:test";
import { taskRecordTargetsSchema } from "../src/domain/taskTargets";
import { getSnapshot, resetStore } from "../src/data/store";
import { withIntegrationApp } from "./helpers/appIntegrationHarness";

const targetFields = ["workstreamIds", "subsystemIds", "mechanismIds", "partInstanceIds"] as const;

test("task commands infer ordered ancestors, preserve omitted targets, and keep workstreams independent", async () => {
  await withIntegrationApp(async ({ app }) => {
    const controlsWorkstream = await app.inject({
      method: "POST",
      url: "/api/workstreams",
      payload: { projectId: "project-robot-2026", name: "Controls", description: "Test-local workstream." },
    });
    assert.equal(controlsWorkstream.statusCode, 201, controlsWorkstream.body);
    const payload = {
      operationId: "task-create-retry", title: "Array target task", summary: "Exercise ordered nested targets", workTypeId: "robot:design",
      partInstanceIds: ["pi-swerve-encoder-bracket-front-left", "pi-swerve-encoder-bracket-front-left"],
      scheduleRefs: [], ownerId: "ava", mentorId: "marco", dueDate: "2026-10-01",
      priority: "medium", status: "not-started", estimatedHours: 2,
    };
    const created = await app.inject({ method: "POST", url: "/api/tasks", payload });
    assert.equal(created.statusCode, 201, created.body);
    const task = created.json().item;
    assert.equal(task.projectId, "project-robot-2026");
    assert.deepEqual(task.partInstanceIds, ["pi-swerve-encoder-bracket-front-left"]);
    assert.deepEqual(task.mechanismIds, ["swerve-module"]);
    assert.deepEqual(task.subsystemIds, ["drive"]);
    assert.deepEqual(task.workstreamIds, []);
    for (const field of targetFields) assert.equal(field.slice(0, -1) in task, false);
    const url = `/api/tasks/${task.id}`;
    const patch = (body: object) => app.inject({ method: "PATCH", url, payload: body });
    const roster = getSnapshot();
    const prior = { ...roster.seasons[0], id: "prior" };
    const returner = { ...roster.members.find(member => member.id === "ava")!, id: "returner", email: "", seasonId: prior.id, activeSeasonIds: [prior.id] };
    resetStore({ ...roster, seasons: [...roster.seasons, prior], members: [...roster.members, returner] });
    const assign = { assigneeIds: [returner.id] };
    assert.equal((await patch(assign)).statusCode, 400);
    const enroll = (activeSeasonIds: string[]) => app.inject({
      method: "PATCH", url: `/api/members/${returner.id}`, payload: { activeSeasonIds },
    });
    assert.equal((await enroll([roster.seasons[0].id])).statusCode, 200);
    assert.equal((await patch(assign)).statusCode, 200);
    const assigned = getSnapshot();
    assert.equal((await enroll([])).statusCode, 409);
    assert.equal(getSnapshot(), assigned);
    const selected = await patch({ workstreamIds: [controlsWorkstream.json().item.id, "workstream-drive", controlsWorkstream.json().item.id] });
    assert.equal(selected.statusCode, 200, selected.body);
    assert.deepEqual(selected.json().item.workstreamIds, [controlsWorkstream.json().item.id, "workstream-drive"]);
    const renamed = await patch({ title: "Renamed array task" });
    assert.equal(renamed.statusCode, 200, renamed.body);
    for (const field of targetFields) assert.deepEqual(renamed.json().item[field], selected.json().item[field]);
    const beforeReplay = getSnapshot();
    const replay = await app.inject({ method: "POST", url: "/api/tasks", payload });
    assert.equal(replay.statusCode, 201, replay.body);
    assert.equal(replay.json().item.id, task.id);
    assert.equal(replay.json().item.title, "Renamed array task");
    const conflict = await app.inject({ method: "POST", url: "/api/tasks", payload: { ...payload, title: "Different" } });
    assert.equal(conflict.statusCode, 409, conflict.body);
    assert.equal(getSnapshot(), beforeReplay);
    const snapshot = getSnapshot();
    const milestone = { ...snapshot.milestones[0], id: "verification", projectIds: [task.projectId] };
    const artifact = {
      ...snapshot.artifacts[0], projectId: task.projectId, status: "published" as const,
      targetRefs: [{ kind: "task" as const, id: task.id }],
    };
    const requirement = { milestoneId: milestone.id, required: true, notes: "" };
    resetStore({
      ...snapshot,
      artifacts: [artifact],
      milestones: [...snapshot.milestones, milestone],
      milestoneRequirements: [
        { ...requirement, id: "publication", sortOrder: 1, conditionType: "workflow-state",
          conditionValue: "state=COMPLETE", targetRefs: [{ kind: "artifact", id: artifact.id }] },
        { ...requirement, id: "revision", sortOrder: 2, conditionType: "iteration",
          conditionValue: "iteration>=1", targetRefs: [{ kind: "part-instance", id: task.partInstanceIds[0] }] },
      ],
    });
    const linked = async () => (await app.inject({ method: "GET", url: `${url}/milestones` })).json().items;
    const reverse = (await app.inject({ method: "GET", url: `/api/milestones/${milestone.id}/tasks` })).json().items;
    const expected = { matchedRequirementIds: ["revision", "publication"], isExplicitScheduleRef: false };
    assert.deepEqual(await linked(), [{ milestoneId: milestone.id, ...expected }]);
    assert.deepEqual(reverse.find((item: { taskId: string }) => item.taskId === task.id), { taskId: task.id, ...expected });
    const cleared = await patch({ workstreamIds: [], mechanismIds: [], partInstanceIds: [] });
    assert.equal(cleared.statusCode, 200, cleared.body);
    assert.deepEqual(cleared.json().item.workstreamIds, []);
    assert.deepEqual(cleared.json().item.mechanismIds, []);
    assert.deepEqual(cleared.json().item.partInstanceIds, []);
    assert.deepEqual(cleared.json().item.subsystemIds, ["drive"]);
    assert.deepEqual(await linked(), [{ milestoneId: milestone.id, matchedRequirementIds: ["publication"], isExplicitScheduleRef: false }]);
    for (const invalid of [{ operationId: payload.operationId }, { subsystemId: "drive" }, { subsystemIds: [] }, { subsystemIds: ["missing"] }, { workstreamIds: null }]) {
      const before = getSnapshot();
      const rejected = await patch(invalid);
      assert.equal(rejected.statusCode, 400, rejected.body);
      assert.equal(getSnapshot(), before);
    }
    const list = (await app.inject({ method: "GET", url: "/api/tasks?pageSize=100" })).json();
    assert.ok(list.items.every((record: unknown) => taskRecordTargetsSchema.safeParse(record).success));
    const bootstrap = (await app.inject({ method: "GET", url: "/api/bootstrap" })).json();
    assert.ok(bootstrap.tasks.length > 0);
    assert.equal("taskSubmissions" in bootstrap, false);
    assert.equal(JSON.stringify(bootstrap).includes(payload.operationId), false);
    const dashboard = (await app.inject("/api/dashboard")).json();
    const metrics = (await app.inject("/api/metrics")).json();
    const drive = metrics.subsystemMetrics.find(({ id }: { id: string }) => id === "drive");
    const driveCard = dashboard.subsystemCards.find(({ id }: { id: string }) => id === "drive");
    const driveTasks = getSnapshot().tasks.filter(item => item.subsystemIds.includes("drive"));
    assert.equal(drive.taskCount, driveTasks.length);
    assert.equal(driveCard.activeTasks, driveTasks.filter(item => item.status !== "complete").length);
    assert.equal(driveCard.completionRate, drive.completionRate);
    const outreach = await app.inject({
      method: "POST", url: "/api/tasks", payload: {
        ...payload, operationId: "outreach-planning", projectId: "project-outreach-2026",
        workTypeId: "outreach:engagement", partInstanceIds: [],
      },
    });
    assert.equal(outreach.statusCode, 201, outreach.body);
    const projectTask = outreach.json().item;
    assert.deepEqual(projectTask.subsystemIds, []);
    const taskUrl = `/api/tasks/${projectTask.id}`;
    const stream = (id: string) => app.inject({ method: "PATCH", url: taskUrl, payload: { workstreamIds: [id] } });
    assert.equal((await stream("workstream-drive")).statusCode, 400);
    assert.equal((await stream("workstream-outreach-content")).statusCode, 200);
    const scoped = await app.inject({ method: "GET", url: `/api/bootstrap?projectId=${projectTask.projectId}` });
    const saved = scoped.json().tasks.find((item: { id: string }) => item.id === projectTask.id);
    assert.deepEqual(saved.workstreamIds, ["workstream-outreach-content"]);
    assert.ok(saved.serial && saved.serial === projectTask.serial);
    const query = "?projectId=" + projectTask.projectId;
    const dependencies = (await app.inject("/api/task-dependencies" + query)).json();
    assert.deepEqual(dependencies.items, scoped.json().taskDependencies);
    const rosterInsights = (await app.inject("/api/roster/insights" + query)).json();
    const openTasks = scoped.json().tasks.filter((item: { status: string }) => item.status !== "complete");
    assert.equal(rosterInsights.summary.openTaskCount, openTasks.length);
    const removed = await app.inject({ method: "DELETE", url });
    assert.equal(removed.statusCode, 200, removed.body);
    const deleted = await app.inject({ method: "POST", url: "/api/tasks", payload });
    assert.equal(deleted.statusCode, 409, deleted.body);
    assert.ok(bootstrap.tasks.every((record: unknown) => taskRecordTargetsSchema.safeParse(record).success));
  }, { env: { API_RATE_LIMIT_MAX_REQUESTS: "100" } });
});
