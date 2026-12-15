import assert from "node:assert/strict";
import { test } from "node:test";

import { getSnapshot, recordAuditAction } from "../../src/data/store";
import { withIntegrationApp } from "../helpers/appIntegrationHarness";
import { auditAdminMember, authEnv, signTestToken } from "./helpers";

test("only an admin can export audit actions matching both project and season", async () => {
  await withIntegrationApp(
    async ({ app, resetLimits }) => {
      const mentorToken = await signTestToken({
        email: "mentor@mecorobotics.org",
        role: "mentor",
      });
      const adminToken = await signTestToken({
        email: "maya.ortiz@mecorobotics.org",
        role: "admin",
      });

      const mentorResponse = await app.inject({
        method: "GET",
        url: "/api/audit/export",
        headers: {
          authorization: `Bearer ${mentorToken}`,
        },
      });

      assert.equal(mentorResponse.statusCode, 403);
      assert.match(mentorResponse.json().message, /Only admins can export audit history/i);

      resetLimits();

      const task = getSnapshot().tasks[0];
      const project = getSnapshot().projects.find(row => row.id === task.projectId)!;
      const audit = { operation: "update", entityType: "task" } as const;
      recordAuditAction({ ...audit, entityId: task.id, projectId: "other-project" });
      recordAuditAction({ ...audit, entityId: "deleted-task", projectId: "other-project" });
      recordAuditAction({ ...audit, entityId: "unrelated-task", projectId: project.id });

      const adminResponse = await app.inject({
        method: "GET",
        url: "/api/audit/export",
        query: { projectId: "other-project", seasonId: project.seasonId },
        headers: {
          authorization: `Bearer ${adminToken}`,
        },
      });

      assert.equal(adminResponse.statusCode, 200);
      assert.deepEqual(adminResponse.json().items.map((item: { entityId: string }) => item.entityId), [task.id]);
    },
    { env: authEnv, members: [auditAdminMember] },
  );
});
