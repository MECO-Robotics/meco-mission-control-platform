import { issueTestMobileToken } from "./helpers/sessionAuth";
import assert from "node:assert/strict";
import { test } from "node:test";

import { withIntegrationApp } from "./helpers/appIntegrationHarness";
import type { MemberRole } from "../src/domain/types";

const authEnv = {
  GOOGLE_CLIENT_ID: "client-id.apps.googleusercontent.com",
  AUTH_MENTOR_EMAILS: "mentor@mecorobotics.org",
} as const;

async function signTestToken(args: {
  email: string;
  role: MemberRole;
  hostedDomain?: string;
  accountId?: string;
}) {

  return await issueTestMobileToken({
    accountId: args.accountId ?? args.email,
    authProvider: "google",
    email: args.email,
    hostedDomain: args.hostedDomain ?? "mecorobotics.org",
    name: args.email,
    picture: null,
    role: args.role,
    taskSubteamIds: [],
  });
}

test("external roster sessions cannot access broad platform API routes", async () => {
  await withIntegrationApp(
    async ({ app, resetLimits }) => {
      const externalToken = await signTestToken({
        email: "viewer@sponsor.example",
        role: "external",
        hostedDomain: "sponsor.example",
      });
      const externalSession = (await app.inject({ method: "GET", url: "/api/auth/me", headers: { authorization: `Bearer ${externalToken}` } })).json().user;
      resetLimits();

      assert.equal(externalSession.role, "external");

      const dashboardResponse = await app.inject({
        method: "GET",
        url: "/api/dashboard",
        headers: {
          authorization: `Bearer ${externalToken}`,
        },
      });

      assert.equal(dashboardResponse.statusCode, 403);
      assert.match(dashboardResponse.json().message, /external roster/i);
    },
    {
      env: authEnv,
      members: [
        {
          name: "Security Test Lead",
          email: "lead@mecorobotics.org",
          role: "lead",
        },
        {
          name: "Sponsor Viewer",
          email: "viewer@sponsor.example",
          role: "external",
        },
      ],
    },
  );
});

test("leads cannot elevate roster roles while admins can perform legitimate role changes", async () => {
  await withIntegrationApp(
    async ({ app, resetLimits }) => {
      const leadToken = await signTestToken({
        email: "lead@mecorobotics.org",
        role: "lead",
      });
      const adminToken = await signTestToken({
        email: "admin@mecorobotics.org",
        role: "admin",
      });

      const denied = await app.inject({
        method: "PATCH",
        url: "/api/members/ava",
        headers: { authorization: `Bearer ${leadToken}` },
        payload: { role: "admin" },
      });
      assert.equal(denied.statusCode, 403);

      resetLimits();

      const createDenied = await app.inject({
        method: "POST",
        url: "/api/members",
        headers: { authorization: `Bearer ${leadToken}` },
        payload: {
          name: "Unauthorized Admin",
          email: "unauthorized-admin@mecorobotics.org",
          role: "admin",
        },
      });
      assert.equal(createDenied.statusCode, 403);

      resetLimits();

      const { getSnapshot } = require("../src/data/store") as typeof import("../src/data/store");
      const roleChangeMember = getSnapshot().members.find((member) => member.email === "role-change-student@mecorobotics.org");
      assert.ok(roleChangeMember);
      const headers = { authorization: `Bearer ${adminToken}` };
      const invalidSeason = await app.inject({
        method: "POST", url: "/api/members", headers,
        payload: { name: "Unknown Season", role: "student", seasonId: "unknown-season" },
      });
      assert.equal(invalidSeason.statusCode, 400, invalidSeason.body);
      resetLimits();
      const invalidActive = await app.inject({
        method: "PATCH", url: `/api/members/${roleChangeMember.id}`, headers,
        payload: { activeSeasonIds: ["unknown-season"] },
      });
      assert.equal(invalidActive.statusCode, 400, invalidActive.body);
      resetLimits();
      const team = await app.inject({
        method: "POST", url: "/api/responsible-groups", headers,
        payload: {
          seasonId: roleChangeMember.seasonId, name: "Role change", icon: "wrench", color: "#123456",
          projectIds: [], memberIds: [roleChangeMember.id],
        },
      });
      assert.equal(team.statusCode, 201, team.body);
      assert.deepEqual(team.json().item.primaryMemberIds, [roleChangeMember.id]);
      const patchTeam = (payload: object) => {
        resetLimits();
        return app.inject({ method: "PATCH", url: `/api/responsible-groups/${team.json().item.id}`, headers, payload });
      };
      const invalidPrimary = await patchTeam({ memberIds: [], primaryMemberIds: [roleChangeMember.id] });
      assert.equal(invalidPrimary.statusCode, 400, invalidPrimary.body);
      const removed = await patchTeam({ memberIds: [] });
      assert.equal(removed.statusCode, 200, removed.body);
      assert.deepEqual(removed.json().item.primaryMemberIds, []);
      const restored = await patchTeam({ memberIds: [roleChangeMember.id] });
      assert.equal(restored.statusCode, 200, restored.body);
      assert.deepEqual(restored.json().item.primaryMemberIds, [roleChangeMember.id]);
      resetLimits();
      const allowed = await app.inject({
        method: "PATCH",
        url: `/api/members/${roleChangeMember.id}`,
        headers: { authorization: `Bearer ${adminToken}` },
        payload: { role: "mentor" },
      });
      assert.equal(allowed.statusCode, 200);
      assert.equal(allowed.json().item.role, "mentor");
      const renamed = await patchTeam({ name: "Mentored team" });
      assert.equal(renamed.statusCode, 200, renamed.body);
      assert.deepEqual(renamed.json().item.memberIds, [roleChangeMember.id]);
      assert.deepEqual(renamed.json().item.primaryMemberIds, []);
    },
    {
      env: authEnv,
      members: [
        {
          name: "Role Change Student",
          email: "role-change-student@mecorobotics.org",
          role: "student",
        },
        {
          name: "Security Test Admin",
          email: "admin@mecorobotics.org",
          role: "admin",
        },
      ],
    },
  );
});

test("unsigned users can read only the demo season bootstrap", async () => {
  await withIntegrationApp(
    async ({ app, resetLimits }) => {
      const { createMember, createRisk, createQaReport } = await import("../src/data/store");
      const publicProbeMember = createMember({
        name: "Public Demo Global Audit Probe",
        email: "public-demo-audit-probe@mecorobotics.org",
        photoUrl: "https://example.test/public-demo-audit-probe.png",
        role: "admin",
        plannedWeeklyAttendanceHours: 4,
        plannedAttendanceDays: ["monday"],
        plannedAttendanceNotes: "Private public demo probe availability.",
      });
      const staleReferenceMember = createMember({
        name: "Public Demo Stale Member Reference",
        email: "public-demo-stale-member-reference@mecorobotics.org",
        role: "mentor",
        seasonId: "season-2030",
        activeSeasonIds: ["season-2030"],
      });
      const staleReferenceRisk = createRisk({
        projectId: "project-robot-2026", title: "Public demo stale member reference risk",
        detail: "Risk records have no member owner field.", category: "dependency", severity: "medium",
        status: "open", blocksWork: false, source: { kind: "manual" },
        relatedTargets: [{ kind: "task", id: "swerve-sensor-bundle" }],
        mitigationTaskId: null, ownerGroupId: null,
      });

      createQaReport({
        projectId: "project-robot-2026", targetRefs: [{ kind: "task", id: "swerve-sensor-bundle" }],
        participantIds: ["ava"], result: "pass", notes: "Demo roster reference probe",
        reviewedAt: null, mentorId: "jordan", requestedById: "ava",
      });

      const demoResponse = await app.inject({
        method: "GET",
        url: "/api/bootstrap?seasonId=default-season",
      });

      assert.equal(demoResponse.statusCode, 200);
      const demoBody = demoResponse.json() as {
        actions: unknown[];
        attendanceRecords: Array<{ date: string; memberId: string }>;
        escalations: unknown[];
        meetings: Array<{ seasonId?: string; projectIds?: string[] }>;
        members: Array<Record<string, unknown>>;
        milestones: Array<{ seasonId?: string; projectIds: string[] }>;
        projects: Array<{ id: string; seasonId: string }>;
        risks: Array<{ id: string }>;
        purchaseItems: Array<{ requestedById: string | null; approvedById: string | null }>;
        qaReports: Array<{ participantIds: string[]; mentorId?: string | null; requestedById?: string | null }>;
        qaRequests: Array<{ mentorId: string; requestedById: string | null; taskId: string | null }>;
        reports: Array<{ createdByMemberId: string | null; participantIds?: string[]; mentorId?: string | null; requestedById?: string | null }>;
        seasons: Array<{ id: string; startDate: string; endDate: string }>;
        subsystems: Array<{ mentorIds: string[]; responsibleEngineerId: string | null }>;
        tasks: Array<{ assigneeIds: string[]; mentorId: string | null; ownerId: string | null }>;
        workLogs: Array<{ participantIds: string[]; createdById: string | null }>;
      };
      assert.equal(demoBody.seasons.every((season) => season.id === "default-season"), true);
      assert.ok(demoBody.projects.length > 0);
      assert.equal(
        demoBody.projects.every((project) => project.seasonId === "default-season"),
        true,
      );
      assert.equal(new Set(demoBody.members.map((member) => member.name)).size, demoBody.members.length);
      const demoMemberIds = new Set(demoBody.members.map((member) => String(member.id)));
      assert.equal(demoMemberIds.has(publicProbeMember.id), false);
      assert.equal(
        demoBody.members.every((member) => /^demo-member-\d+$/.test(String(member.id))),
        true,
      );
      assert.equal(
        demoBody.members.some((member) => String(member.id).includes("public-demo-global-audit-probe")),
        false,
      );
      assert.equal(
        demoBody.members.every((member) => /^[A-Z][a-z]+ [A-Z][a-z]+$/.test(String(member.name))),
        true,
      );
      assert.equal(
        demoBody.members.some((member) => member.name === publicProbeMember.name),
        false,
      );
      assert.equal(
        demoBody.members.every(
          (member) =>
            !("email" in member) &&
            ["student", "mentor", "external"].includes(String(member.role)) &&
            !("elevated" in member) &&
            !("photoUrl" in member) &&
            member.plannedWeeklyAttendanceHours === 6 &&
            JSON.stringify(member.plannedAttendanceDays) === JSON.stringify(["tuesday", "thursday"]) &&
            !("plannedAttendanceNotes" in member),
        ),
        true,
      );
      for (const member of demoBody.members) {
        assert.equal(member.seasonId, "default-season");
        if (Array.isArray(member.activeSeasonIds)) assert.ok(member.activeSeasonIds.every((id) => id === "default-season"));
      }
      assert.ok(demoBody.members.length > 0);
      assert.ok(demoBody.members.some((member) => member.role === "student"));
      assert.ok(demoBody.members.some((member) => member.role === "mentor"));
      assert.equal("escalations" in demoBody, false);
      const demoSeason = demoBody.seasons[0];
      assert.ok(demoSeason);
      assert.equal(
        demoBody.attendanceRecords.every(
          (record) =>
            record.date >= demoSeason.startDate &&
            record.date <= demoSeason.endDate,
        ),
        true,
      );
      const demoProjectIds = new Set(demoBody.projects.map((project) => project.id));
      assert.equal(
        demoBody.milestones.every(
          (milestone) =>
            milestone.seasonId === "default-season" ||
            milestone.projectIds.some((projectId) => demoProjectIds.has(projectId)),
        ),
        true,
      );
      assert.equal(
        demoBody.meetings.every(
          (meeting) =>
            meeting.seasonId === "default-season" ||
            (meeting.projectIds ?? []).some((projectId) => demoProjectIds.has(projectId)),
        ),
        true,
      );
      assert.equal(demoBody.qaRequests.every((request) => request.taskId !== null), true);
      assert.equal("manufacturingItems" in demoBody, false);
      assert.equal("taskBlockers" in demoBody, false);
      assert.ok(!demoBody.risks.some((risk: { id: string }) => risk.id === staleReferenceRisk.id));
      assert.ok(!demoResponse.body.includes("Demo roster reference probe"));
      const memberReferences = [
        ...demoBody.subsystems.flatMap((subsystem) => [
          subsystem.responsibleEngineerId,
          ...subsystem.mentorIds,
        ]),
        ...demoBody.reports.flatMap((report) => [
          report.createdByMemberId, report.mentorId, report.requestedById,
          ...(report.participantIds ?? []),
        ]),
        ...demoBody.tasks.flatMap((task) => [task.ownerId, task.mentorId, ...task.assigneeIds]),
        ...demoBody.workLogs.flatMap((workLog) => [workLog.createdById, ...workLog.participantIds]),
        ...demoBody.attendanceRecords.map((record) => record.memberId),
        ...demoBody.purchaseItems.flatMap((item) => [item.approvedById]),
        ...demoBody.qaRequests.flatMap((request) => [request.mentorId, request.requestedById]),
      ].filter((memberId): memberId is string => typeof memberId === "string" && memberId.length > 0);
      assert.ok(memberReferences.length > 0);
      assert.equal(memberReferences.every((memberId) => demoMemberIds.has(memberId)), true);
      assert.equal(memberReferences.includes(publicProbeMember.id), false);
      assert.equal(memberReferences.includes(staleReferenceMember.id), false);
      assert.equal(demoBody.actions.length, 0);

      resetLimits();

      const personScopedDemoResponse = await app.inject({
        method: "GET",
        url: "/api/bootstrap?seasonId=default-season&personId=marco",
      });

      assert.equal(personScopedDemoResponse.statusCode, 401);

      resetLimits();

      const invalidTokenDemoResponse = await app.inject({
        method: "GET",
        url: "/api/bootstrap?seasonId=default-season",
        headers: {
          authorization: "Bearer invalid",
        },
      });

      assert.equal(invalidTokenDemoResponse.statusCode, 200);
      assert.deepEqual(
        (invalidTokenDemoResponse.json() as { actions: unknown[] }).actions,
        [],
      );

      resetLimits();

      const invalidTokenPersonScopedDemoResponse = await app.inject({
        method: "GET",
        url: "/api/bootstrap?seasonId=default-season&personId=marco",
        headers: {
          authorization: "Bearer invalid",
        },
      });

      assert.equal(invalidTokenPersonScopedDemoResponse.statusCode, 401);

      resetLimits();

      const broadResponse = await app.inject({
        method: "GET",
        url: "/api/bootstrap",
      });

      assert.equal(broadResponse.statusCode, 401);

      resetLimits();

      const otherSeasonResponse = await app.inject({
        method: "GET",
        url: "/api/bootstrap?seasonId=season-2030",
      });

      assert.equal(otherSeasonResponse.statusCode, 401);

      resetLimits();

      const duplicateSeasonResponse = await app.inject({
        method: "GET",
        url: "/api/bootstrap?seasonId=default-season&seasonId=season-2030",
      });

      assert.equal(duplicateSeasonResponse.statusCode, 401);
    },
    { env: authEnv },
  );
});
