import assert from "node:assert/strict";
import { test } from "node:test";
import { getSnapshot, resetStore } from "../src/data/store";
import { createWorkflowAuthHeaders, withWorkflowAuthApp } from "./helpers/workflowAuth";

function payload(method: "stock" | "manufacture" | "purchase-cots" = "manufacture") {
  const snapshot = getSnapshot();
  const subsystem = snapshot.subsystems.find((item) => !item.isArchived && snapshot.projects.some((project) => project.id === item.projectId && project.projectType === "robot"))!;
  const mentorId = snapshot.members.find((member) => member.id === "jordan")?.id ??
    snapshot.members.find((member) => member.role === "mentor")!.id;
  return {
    name: "Acquisition Plate", revision: "A", defaultAcquisitionMethod: method, type: "custom",
    materialId: snapshot.materials[0].id,
    acquisition: method === "stock" ? { method } : {
      method, subsystemId: subsystem.id, workTypeId: method === "manufacture" ? "robot:manufacturing" : "robot:planning",
      ownerId: "ava", mentorId, dueDate: "2026-10-01",
    },
  };
}

test("part acquisition rejects inconsistent input and placements track their own mechanisms", async () => {
  await withWorkflowAuthApp(async ({ app }) => {
    const before = getSnapshot();
    const denied = await app.inject({ method: "POST", url: "/api/part-definitions", headers: await createWorkflowAuthHeaders("student"), payload: payload() });
    assert.equal(denied.statusCode, 403);
    assert.equal(getSnapshot(), before);
    const headers = await createWorkflowAuthHeaders("mentor");
    const valid = payload();
    for (const patch of [
      { subsystemId: "missing" }, { disciplineId: "missing" }, { ownerId: "missing" },
      { mentorId: "ava" }, { dueDate: "not-a-date" }, { approvedByMentor: true },
    ]) {
      const response = await app.inject({ method: "POST", url: "/api/part-definitions", headers, payload: { ...valid, acquisition: { ...valid.acquisition, ...patch } } });
      assert.equal(response.statusCode, 400, response.body);
      assert.equal(getSnapshot(), before);
    }
    for (const patch of [
      { materialId: "missing" }, { seasonId: "missing" }, { activeSeasonIds: ["missing"] },
      { defaultAcquisitionMethod: "invalid" }, { isArchived: true },
    ]) {
      const response = await app.inject({ method: "POST", url: "/api/part-definitions", headers, payload: { ...valid, ...patch } });
      assert.equal(response.statusCode, 400, response.body);
      assert.equal(getSnapshot(), before);
    }
    resetStore({ ...before, members: before.members.map((member) => member.id === "ava" ? { ...member, seasonId: "another-season", activeSeasonIds: ["another-season"] } : member) });
    const scopedBefore = getSnapshot();
    const wrongSeason = await app.inject({ method: "POST", url: "/api/part-definitions", headers, payload: valid });
    assert.equal(wrongSeason.statusCode, 400, wrongSeason.body);
    assert.equal(getSnapshot(), scopedBefore);

    const part = { ...before.partInstances[0], id: "test-part", intendedSubsystemId: "drive", intendedMechanismId: "actual",
      location: { kind: "installed" as const, subsystemId: "drive", mechanismId: "actual" } };
    resetStore({
      ...before, partInstances: [...before.partInstances, part],
      mechanisms: [...before.mechanisms,
        { ...before.mechanisms[0], id: "actual", subsystemId: "drive" },
        { ...before.mechanisms[0], id: "intended", subsystemId: "manipulator" },
      ],
    });
    const patchPart = (payload: object) => app.inject({ method: "PATCH", url: `/api/part-instances/${part.id}`, headers, payload });
    assert.equal((await patchPart({ intendedSubsystemId: "manipulator" })).statusCode, 400);
    assert.equal((await patchPart({ intendedSubsystemId: "manipulator", intendedMechanismId: null })).statusCode, 200);
    assert.equal((await patchPart({ intendedMechanismId: "intended" })).statusCode, 200);
    const saved = () => getSnapshot().partInstances.find(row => row.id === part.id)!;
    const move = await app.inject({ method: "PATCH", url: "/api/mechanisms/intended", headers, payload: { subsystemId: "vision" } });
    assert.equal(move.statusCode, 200, move.body);
    assert.equal(saved().intendedSubsystemId, "vision");
    assert.deepEqual(saved().location, part.location);
    const remove = (id: string) => app.inject({ method: "DELETE", url: `/api/mechanisms/${id}`, headers });
    assert.equal((await remove("actual")).statusCode, 200);
    assert.equal(saved().intendedMechanismId, "intended");
    assert.deepEqual(saved().location, { ...part.location, mechanismId: null });
    assert.equal((await remove("intended")).statusCode, 200);
    assert.equal(saved().intendedMechanismId, null);
    const task = await app.inject({ method: "POST", url: "/api/tasks", headers, payload: {
      title: "Install directly on drive", summary: "No mechanism required", workTypeId: "robot:design",
      partInstanceIds: [part.id], ownerId: "ava", mentorId: null, dueDate: null,
      priority: "medium", status: "not-started", estimatedHours: 1,
    } });
    assert.equal(task.statusCode, 201, task.body);
    assert.deepEqual(task.json().item.subsystemIds, ["drive"]);
    assert.deepEqual(task.json().item.mechanismIds, []);
    assert.equal((await patchPart({ intendedSubsystemId: "manipulator" })).statusCode, 200);
    const linked = getSnapshot();
    const otherProject = linked.subsystems.find(row => row.projectId !== task.json().item.projectId)!;
    const stock = { kind: "stock", location: "Shelf" };
    for (const location of [
      stock,
      { kind: "installed", subsystemId: "drive", mechanismId: "swerve-module" },
      { kind: "installed", subsystemId: otherProject.id, mechanismId: null },
    ]) {
      const response = await patchPart({ location });
      assert.equal(response.statusCode, 409, response.body);
      assert.equal(getSnapshot(), linked);
    }
    assert.equal((await patchPart({ intendedSubsystemId: "drive", location: stock })).statusCode, 200);

    const risk = await app.inject({ method: "POST", url: "/api/risks", headers, payload: {
      projectId: task.json().item.projectId, title: "Bench issue", detail: "Investigate fit",
      category: "qa", severity: "medium", source: { kind: "part-instance", id: part.id }, relatedTargets: [],
    } });
    assert.equal(risk.statusCode, 201, risk.body);
    const atRisk = getSnapshot();
    const blocked = await app.inject({ method: "DELETE", url: `/api/part-instances/${part.id}`, headers });
    assert.equal(blocked.statusCode, 409, blocked.body);
    assert.equal(getSnapshot(), atRisk);
    const retarget = await app.inject({ method: "PATCH", url: `/api/risks/${risk.json().item.id}`, headers,
      payload: { source: { kind: "manual" } } });
    assert.equal(retarget.statusCode, 200, retarget.body);

    const evidence = await app.inject({ method: "POST", url: "/api/test-results", headers, payload: {
      projectId: task.json().item.projectId, title: "Bench check", status: "pass",
      targetRefs: [{ kind: "part-instance", id: part.id }, { kind: "task", id: task.json().item.id }],
    } });
    assert.equal(evidence.statusCode, 201, evidence.body);
    const tested = getSnapshot();
    for (const url of [`/api/part-instances/${part.id}`, `/api/tasks/${task.json().item.id}`]) {
      const response = await app.inject({ method: "DELETE", url, headers });
      assert.equal(response.statusCode, 409, response.body);
      assert.match(response.json().message, /evidence/);
      assert.equal(getSnapshot(), tested);
    }
  }, { env: { API_RATE_LIMIT_MAX_REQUESTS: "100" } });
});
