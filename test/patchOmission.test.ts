import assert from "node:assert/strict";
import { test } from "node:test";
import { getSnapshot, resetStore } from "../src/data/store";
import { withIntegrationApp } from "./helpers/appIntegrationHarness";

test("conditional task edits merge separate fields, replay once and reject conflicting fields and dependencies atomically", async () => {
  await withIntegrationApp(async ({ app }) => {
    const task = getSnapshot().tasks.find(row => row.status !== "complete" && !getSnapshot().taskDependencies.some(edge => edge.taskId === row.id))!;
    const url = `/api/tasks/${task.id}`;
    const patch = (payload: object) => app.inject({ method: "PATCH", url, payload });
    const title = { title: "Web edit before losing reply", expected: { title: task.title } };
    assert.equal((await patch(title)).statusCode, 200);
    const status = await patch({ summary: "Another client's summary", expected: { summary: task.summary } });
    assert.equal(status.statusCode, 200, status.body);
    const prior = getSnapshot();
    const replay = await patch(title);
    assert.equal(replay.statusCode, 200, replay.body);
    assert.equal(replay.json().item.summary, "Another client's summary");
    assert.equal(getSnapshot(), prior);
    const conflict = await patch({ title: "Competing title", expected: { title: task.title } });
    assert.equal(conflict.statusCode, 409);
    assert.match(conflict.json().message, /refresh and reopen/i);

    const dependency = { taskId: task.id, refId: getSnapshot().milestones[0].id, kind: "milestone", dependencyType: "soft", requiredState: "ready" };
    const add = { dependencyEdit: { before: [], after: [dependency] } };
    assert.equal((await patch(add)).statusCode, 200);
    const afterAdd = getSnapshot();
    assert.equal((await patch(add)).statusCode, 200);
    assert.equal(getSnapshot(), afterAdd);
    const kept = await patch({ title: "Title with independent dependency", expected: { title: title.title } });
    assert.equal(kept.statusCode, 200, kept.body);
    const afterTitle = getSnapshot();
    assert.ok(afterTitle.taskDependencies.some(edge => edge.taskId === task.id));
    const stale = await patch({ ...title, expected: { title: kept.json().item.title }, dependencyEdit: { before: [], after: [{ ...dependency, dependencyType: "hard" }] } });
    assert.equal(stale.statusCode, 409);
    const invalid = await patch({ ...title, expected: { title: kept.json().item.title }, dependencyEdit: { before: [dependency], after: [{ ...dependency, refId: "missing" }] } });
    assert.equal(invalid.statusCode, 400);
    assert.equal(getSnapshot(), afterTitle);

    const removeTarget = (url: string) => app.inject({ method: "DELETE", url });
    const milestoneDelete = await removeTarget(`/api/milestones/${dependency.refId}`);
    assert.equal(milestoneDelete.statusCode, 409, milestoneDelete.body);
    assert.match(milestoneDelete.json().message, /dependencies/);
    const original = afterTitle.taskDependencies.find(edge => edge.taskId === task.id)!;
    const hard = { ...dependency, dependencyType: "hard" };
    assert.equal((await patch({ dependencyEdit: { before: [dependency], after: [hard] } })).statusCode, 200);
    assert.deepEqual(getSnapshot().taskDependencies.find(edge => edge.id === original.id), { ...original, ...hard });
    const other = getSnapshot().tasks.find(candidate => candidate.id !== task.id && candidate.status !== "complete")!;
    const prerequisite = { taskId: task.id, refId: other.id, kind: "task", dependencyType: "hard", requiredState: "complete" };
    const replace = { dependencyEdit: { before: [hard], after: [prerequisite] } };
    const unlinked = getSnapshot();
    resetStore({ ...unlinked, artifacts: [...unlinked.artifacts, {
      ...unlinked.artifacts[0], id: "linked-dependency", targetRefs: [{ kind: "task-dependency", id: original.id }],
    }] });
    assert.equal((await patch(replace)).statusCode, 409);
    resetStore(unlinked);
    assert.equal((await patch(replace)).statusCode, 200);
    assert.ok(!getSnapshot().taskDependencies.some(edge => edge.id === original.id));
    const existing = getSnapshot().taskDependencies.filter(edge => edge.taskId === other.id)
      .map(({ id, createdAt, ...fields }) => fields);
    const cycle = await app.inject({ method: "PATCH", url: `/api/tasks/${other.id}`, payload: {
      dependencyEdit: { before: existing, after: [...existing, { ...prerequisite, taskId: other.id, refId: task.id }] },
    } });
    assert.equal(cycle.statusCode, 400, cycle.body);
    const deleted = await removeTarget(`/api/tasks/${other.id}`);
    assert.equal(deleted.statusCode, 409, deleted.body);
    assert.match(deleted.json().message, /dependencies/);
    const part = {
      taskId: task.id, refId: getSnapshot().partInstances[0].id, kind: "part-instance", dependencyType: "soft",
      requiredCondition: { kind: "physical-location", value: "stock" },
    };
    assert.equal((await patch({ dependencyEdit: { before: [prerequisite], after: [part] } })).statusCode, 200);
    const partDelete = await removeTarget(`/api/part-instances/${part.refId}`);
    assert.equal(partDelete.statusCode, 409, partDelete.body);
    assert.match(partDelete.json().message, /dependencies/);
    assert.equal((await patch({ dependencyEdit: { before: [part], after: [] } })).statusCode, 200);
    assert.ok(!getSnapshot().taskDependencies.some(edge => edge.taskId === task.id));

    const snapshot = getSnapshot();
    const hidden = snapshot.tasks.find(candidate => candidate.projectId !== task.projectId)!;
    const hiddenEdge = { taskId: task.id, refId: hidden.id, kind: "task" as const, dependencyType: "hard" as const,
      requiredState: "complete" as const, createdAt: "2026-12-14", id: "outside-project" };
    const projectView = async () => {
      const response = await app.inject({ method: "GET", url: `/api/bootstrap?projectId=${task.projectId}` });
      assert.equal(response.statusCode, 200, response.body);
      const { tasks, taskDependencies } = response.json();
      assert.ok(!tasks.some((row: { id: string }) => row.id === hidden.id));
      return {
        waiting: tasks.find((row: { id: string }) => row.id === task.id).isWaitingOnDependency,
        visible: taskDependencies.filter((edge: { taskId: string }) => edge.taskId === task.id).map((edge: { id: string }) => edge.id),
      };
    };
    const tasks = snapshot.tasks.map(row => row.id === hidden.id ? { ...row, status: "complete" as const } : row);
    resetStore({ ...snapshot, tasks, taskDependencies: [hiddenEdge] });
    assert.deepEqual(await projectView(), { waiting: false, visible: [] });
    const unmet = { ...hiddenEdge, id: "unmet", requiredState: "in-progress" as const };
    resetStore({ ...snapshot, tasks, taskDependencies: [hiddenEdge, unmet] });
    assert.deepEqual(await projectView(), { waiting: true, visible: ["unmet"] });
  }, { env: { API_RATE_LIMIT_MAX_REQUESTS: "100" } });
});
