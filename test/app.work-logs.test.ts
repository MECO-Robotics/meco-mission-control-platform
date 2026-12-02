import assert from "node:assert/strict";
import { test } from "node:test";

import { withIntegrationApp } from "./helpers/appIntegrationHarness";

test("work log submission IDs distinguish independent entries and collapse retries", async () => {
  await withIntegrationApp(async ({ app, resetLimits }) => {
    const post = (submissionId: string, notes = "Offline work") => {
      resetLimits();
      return app.inject({ method: "POST", url: "/api/work-logs", payload: {
        submissionId, taskId: "swerve-sensor-bundle", date: "2026-04-23", hours: 1.5, participantIds: ["ava"], notes,
      } });
    };
    const first = await post("operation-one");
    const replay = await post("operation-one");
    const conflicting = await post("operation-one", "Different work");
    assert.equal(conflicting.statusCode, 409, conflicting.body);
    const independent = await post("operation-two");
    assert.equal(first.statusCode, 201, first.body);
    assert.equal(replay.statusCode, 200, replay.body);
    assert.deepEqual(replay.json(), first.json());
    assert.equal(independent.statusCode, 201, independent.body);
    assert.notEqual(independent.json().item.id, first.json().item.id);
    assert.equal(first.json().item.submissionId, "operation-one");
  });
});

test("work log endpoints filter by participant and support create update delete flows", async () => {
  await withIntegrationApp(async ({ app, resetLimits }) => {
    const filteredBootstrapResponse = await app.inject({
      method: "GET",
      url: "/api/bootstrap?personId=ava",
    });

    assert.equal(filteredBootstrapResponse.statusCode, 200);
    const filteredBootstrapBody = filteredBootstrapResponse.json() as {
      workLogs: Array<{
        id: string;
        participantIds: string[];
      }>;
    };
    assert.ok(filteredBootstrapBody.workLogs.some((workLog) => workLog.id === "log-1"));
    assert.ok(filteredBootstrapBody.workLogs.length > 1);

    resetLimits();

    const workLogCreateResponse = await app.inject({
      method: "POST",
      url: "/api/work-logs",
      payload: {
        taskId: "swerve-sensor-bundle",
        date: "2026-04-23",
        hours: 1.5,
        participantIds: ["ava", "demo-alex-morgan"],
        notes: "Route test work log",
        photoUrl: "https://cdn.example.test/worklogs/route-test-log.png",
      },
    });

    assert.equal(workLogCreateResponse.statusCode, 201);
    const workLogCreatedBody = workLogCreateResponse.json() as {
      item: {
        date: string;
        hours: number;
        id: string;
        notes: string;
        participantIds: string[];
        taskId: string;
        photoUrl: string;
      };
    };
    assert.equal(workLogCreatedBody.item.taskId, "swerve-sensor-bundle");
    assert.equal(workLogCreatedBody.item.date, "2026-04-23");
    assert.equal(workLogCreatedBody.item.hours, 1.5);
    assert.deepEqual(workLogCreatedBody.item.participantIds, ["ava", "demo-alex-morgan"]);
    assert.equal(workLogCreatedBody.item.notes, "Route test work log");
    assert.equal(
      workLogCreatedBody.item.photoUrl,
      "https://cdn.example.test/worklogs/route-test-log.png",
    );

    resetLimits();

    const filteredBootstrapAfterWorkLogResponse = await app.inject({
      method: "GET",
      url: "/api/bootstrap?personId=ava",
    });

    assert.equal(filteredBootstrapAfterWorkLogResponse.statusCode, 200);
    const filteredBootstrapAfterWorkLogBody =
      filteredBootstrapAfterWorkLogResponse.json() as {
        workLogs: Array<{
          notes: string;
          participantIds: string[];
        }>;
      };
    const createdWorkLog = filteredBootstrapAfterWorkLogBody.workLogs.find(
      (workLog) => workLog.notes === "Route test work log",
    );
    assert.ok(createdWorkLog);
    assert.deepEqual(createdWorkLog?.participantIds, ["ava", "demo-alex-morgan"]);

    resetLimits();

    const workLogUpdateResponse = await app.inject({
      method: "PATCH",
      url: `/api/work-logs/${workLogCreatedBody.item.id}`,
      payload: {
        date: "2026-04-24",
        hours: 2,
        participantIds: ["demo-alex-morgan"],
        notes: "Route test work log updated from mobile",
        photoUrl: "https://cdn.example.test/worklogs/route-test-log-v2.png",
      },
    });

    assert.equal(workLogUpdateResponse.statusCode, 200);
    const workLogUpdatedBody = workLogUpdateResponse.json() as {
      item: {
        date: string;
        hours: number;
        notes: string;
        participantIds: string[];
        photoUrl: string;
      };
    };
    assert.equal(workLogUpdatedBody.item.date, "2026-04-24");
    assert.equal(workLogUpdatedBody.item.hours, 2);
    assert.equal(workLogUpdatedBody.item.notes, "Route test work log updated from mobile");
    assert.deepEqual(workLogUpdatedBody.item.participantIds, ["demo-alex-morgan"]);
    assert.equal(
      workLogUpdatedBody.item.photoUrl,
      "https://cdn.example.test/worklogs/route-test-log-v2.png",
    );

    resetLimits();

    const mobileWorkLogDeleteResponse = await app.inject({
      method: "DELETE",
      url: `/api/work-logs/${workLogCreatedBody.item.id}`,
    });

    assert.equal(mobileWorkLogDeleteResponse.statusCode, 200);
    assert.equal(mobileWorkLogDeleteResponse.json().item.id, workLogCreatedBody.item.id);
  });
});

test("source-backed work logs are read-only and failed deletion preserves them", async () => {
  await withIntegrationApp(async ({ app, resetLimits }) => {
    const payload = {
      taskId: "swerve-sensor-bundle",
      date: null,
      hours: null,
      participantIds: [],
      recordType: "source-evidence",
      sourceReference: "https://example.test/source",
    };
    const created = await app.inject({ method: "POST", url: "/api/work-logs", payload });
    assert.equal(created.statusCode, 201);
    const id = created.json().item.id;
    const url = `/api/work-logs/${id}`;
    for (const method of ["PATCH", "DELETE"] as const) {
      resetLimits();
      const response = await app.inject({
        method,
        url,
        ...(method === "PATCH" ? { payload: { notes: "replacement" } } : {}),
      });
      assert.equal(response.statusCode, 409);
    }

    resetLimits();
    const repeated = await app.inject({ method: "POST", url: "/api/work-logs", payload });
    assert.equal(repeated.statusCode, 200);
    assert.equal(repeated.json().item.id, id);
  });
});
