import assert from "node:assert/strict";
import { test } from "node:test";
import { getSnapshot } from "../src/data/store";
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
  }, { env: { API_RATE_LIMIT_MAX_REQUESTS: "100" } });
});
