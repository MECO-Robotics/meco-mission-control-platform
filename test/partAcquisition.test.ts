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

test("part acquisition rejects forbidden or inconsistent input without publishing any records", async () => {
  await withWorkflowAuthApp(async ({ app, resetLimits }) => {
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
      resetLimits();
      const response = await app.inject({ method: "POST", url: "/api/part-definitions", headers, payload: { ...valid, acquisition: { ...valid.acquisition, ...patch } } });
      assert.equal(response.statusCode, 400, response.body);
      assert.equal(getSnapshot(), before);
    }
    for (const patch of [
      { materialId: "missing" }, { seasonId: "missing" }, { activeSeasonIds: ["missing"] },
      { defaultAcquisitionMethod: "invalid" }, { isArchived: true },
    ]) {
      resetLimits();
      const response = await app.inject({ method: "POST", url: "/api/part-definitions", headers, payload: { ...valid, ...patch } });
      assert.equal(response.statusCode, 400, response.body);
      assert.equal(getSnapshot(), before);
    }
    resetStore({ ...before, members: before.members.map((member) => member.id === "ava" ? { ...member, seasonId: "another-season", activeSeasonIds: ["another-season"] } : member) });
    const scopedBefore = getSnapshot();
    resetLimits();
    const wrongSeason = await app.inject({ method: "POST", url: "/api/part-definitions", headers, payload: valid });
    assert.equal(wrongSeason.statusCode, 400, wrongSeason.body);
    assert.equal(getSnapshot(), scopedBefore);
  });
});
