import assert from "node:assert/strict";
import { test } from "node:test";
import * as schemas from "../src/routes/routeSchemas";
import { getSnapshot, resetStore } from "../src/data/store";
import type { PlatformSnapshot } from "../src/domain/types";
import { withIntegrationApp } from "./helpers/appIntegrationHarness";

test("PATCH schemas preserve omission and supplied values without create defaults", () => {
  for (const [name, schema] of Object.entries(schemas)) {
    if (name.endsWith("PatchSchema")) {
      const parsed = schema.parse({});
      assert.deepEqual(parsed, {}, name);
    }
  }
  assert.deepEqual(schemas.taskPatchSchema.parse({ title: "  Rename only  " }), { title: "Rename only" });
  assert.deepEqual(schemas.taskPatchSchema.parse({ checklistItems: [], mentorId: null, requiresDocumentation: false }), {
    checklistItems: [], mentorId: null, requiresDocumentation: false,
  });
  assert.deepEqual(schemas.meetingPatchSchema.parse({ projectIds: [], endAt: null }), {
    projectIds: [], endAt: null,
  });
  assert.equal(schemas.materialPatchSchema.safeParse({ onHandQuantity: "4" }).success, false);
  assert.equal(schemas.taskPatchSchema.safeParse({ unexpected: true }).success, false);
  assert.equal(schemas.materialPatchSchema.safeParse({ unexpected: true }).success, false);
  assert.equal(schemas.partDefinitionPatchSchema.safeParse({ partNumber: " " }).success, false);
  assert.equal(schemas.partDefinitionPatchSchema.safeParse({ iteration: 0 }).success, false);
  assert.deepEqual(schemas.projectPatchSchema.parse({ projectType: "robot", seasonId: "another-season" }), {});
  assert.deepEqual(schemas.partDefinitionPatchSchema.parse({ acquisition: { method: "stock" } }), {});
});

test("create schemas still supply defaults and preserve create-only commands", () => {
  const part = schemas.partDefinitionSchema.parse({
    name: "New bracket", revision: "A", type: "custom", defaultAcquisitionMethod: "stock", acquisition: { method: "stock" },
  });
  assert.equal(part.partNumber, "");
  assert.equal(part.iteration, 1);
  assert.equal(part.isHardware, false);
  assert.equal(part.isArchived, false);
  assert.equal(part.description, "");
  assert.equal(part.photoUrl, "");
  assert.deepEqual(part.acquisition, { method: "stock" });
  const project = schemas.projectSchema.parse({ name: "Robot", projectType: "robot", seasonId: "season" });
  assert.equal(project.projectType, "robot");
  assert.equal(project.status, "active");
  assert.equal(project.description, "");
});

test("unrelated HTTP patches retain saved fields; explicit clears apply and invalid input publishes nothing", async () => {
  await withIntegrationApp(async ({ app }) => {
    const fixture = structuredClone(getSnapshot()) as PlatformSnapshot;
    Object.assign(fixture.tasks[0], { checklistItems: ["Keep checklist"], requiresDocumentation: true });
    fixture.tasks[0].status = "in-progress";
    Object.assign(fixture.subsystems[0], { photoUrl: "subsystem-photo", iteration: 4 });
    Object.assign(fixture.mechanisms[0], { googleSheetsUrl: "sheet-link", photoUrl: "mechanism-photo", iteration: 3, isArchived: true });
    Object.assign(fixture.partDefinitions[0], { iteration: 5, vendorPartNumbers: { vendor: "TEST-001" } });
    Object.assign(fixture.partInstances[0], { photoUrl: "instance-photo" });
    Object.assign(fixture.workstreams[0], { isArchived: true });
    Object.assign(fixture.meetings[0], { meetingType: "review", projectIds: [fixture.projects[0].id], location: "Workshop", description: "Keep agenda" });
    Object.assign(fixture.artifacts[0], { status: "archived" });
    Object.assign(fixture.workLogs[0], { photoUrl: "work-photo" });
    resetStore(fixture);
    const cases = [
      ["tasks", "tasks", { title: "Renamed task" }, ["assigneeIds", "checklistItems", "requiresDocumentation"]],
      ["subsystems", "subsystems", { name: "Renamed subsystem" }, ["photoUrl", "iteration", "mentorIds"]],
      ["mechanisms", "mechanisms", { name: "Renamed mechanism" }, ["googleSheetsUrl", "photoUrl", "iteration", "isArchived"]],
      ["partDefinitions", "part-definitions", { name: "Renamed part" }, ["iteration", "vendorPartNumbers"]],
      ["partInstances", "part-instances", { location: { kind: "repair", location: "repair cart" } }, ["photoUrl"]],
      ["workstreams", "workstreams", { name: "Renamed workstream" }, ["isArchived"]],
      ["meetings", "meetings", { title: "Renamed meeting" }, ["meetingType", "projectIds", "location", "description"]],
      ["artifacts", "artifacts", { title: "Renamed artifact" }, ["summary", "status", "uri"]],
      ["materials", "materials", { name: "Renamed material" }, ["notes", "onHandQuantity"]],
      ["workLogs", "work-logs", { hours: 4 }, ["notes", "photoUrl", "participantIds"]],
      ["risks", "risks", { severity: "low" }, ["title", "detail", "source", "relatedTargets", "mitigationTaskId"]],
    ] as const;
    for (const [collection, path, payload, retained] of cases) {
      const original = getSnapshot()[collection][0];
      const response = await app.inject({ method: "PATCH", url: `/api/${path}/${original.id}`, payload });
      assert.equal(response.statusCode, 200, `${path}: ${response.body}`);
      const item = response.json().item;
      for (const key of retained) assert.deepEqual(item[key], Reflect.get(original, key), `${path}.${key}`);
    }
    const task = getSnapshot().tasks[0];
    const clear = { checklistItems: [], mentorId: null, requiresDocumentation: false };
    const cleared = await app.inject({ method: "PATCH", url: `/api/tasks/${task.id}`, payload: clear });
    assert.equal(cleared.statusCode, 200, cleared.body);
    for (const [key, value] of Object.entries(clear)) assert.deepEqual(cleared.json().item[key], value);
    const before = getSnapshot();
    const invalid = await app.inject({ method: "PATCH", url: `/api/tasks/${task.id}`, payload: { title: "", checklistItems: [] } });
    assert.equal(invalid.statusCode, 400, invalid.body);
    assert.equal(getSnapshot(), before);
  }, { env: { API_RATE_LIMIT_MAX_REQUESTS: "100" } });
});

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

test("a guarded retry recognizes canonical target, parent and assignment arrays", async () => {
  await withIntegrationApp(async ({ app }) => {
    const task = getSnapshot().tasks.find(item => item.status !== "complete" && item.ownerId && item.subsystemIds.length)!;
    const extraSubsystem = getSnapshot().subsystems.find(item => item.projectId === task.projectId && !task.subsystemIds.includes(item.id))!;
    const payload = { subsystemIds: [extraSubsystem.id, extraSubsystem.id], expected: { subsystemIds: task.subsystemIds } };
    const patch = (command: object) => app.inject({ method: "PATCH", url: `/api/tasks/${task.id}`, payload: command });
    const first = await patch(payload);
    assert.equal(first.statusCode, 200, first.body);
    const canonical = first.json().item.subsystemIds;
    assert.equal(canonical[0], extraSubsystem.id);
    assert.equal(canonical.filter((id: string) => id === extraSubsystem.id).length, 1);
    const published = getSnapshot();
    assert.equal((await patch(payload)).statusCode, 200);
    assert.equal(getSnapshot(), published);

    const ids = task.assigneeIds;
    const change = { assigneeIds: [task.ownerId!, task.ownerId!], expected: { assigneeIds: ids } };
    assert.equal((await patch(change)).statusCode, 200);
    const afterAssign = getSnapshot();
    assert.equal((await patch(change)).statusCode, 200);
    assert.equal((await patch({ assigneeIds: [], expected: { assigneeIds: ids } })).statusCode, 200);
    assert.equal(getSnapshot(), afterAssign);
  }, { env: { API_RATE_LIMIT_MAX_REQUESTS: "100" } });
});
