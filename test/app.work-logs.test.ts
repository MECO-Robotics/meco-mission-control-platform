import assert from "node:assert/strict";
import { test } from "node:test";

import { issueTestMobileToken } from "./helpers/sessionAuth";
import { withIntegrationApp } from "./helpers/appIntegrationHarness";

test("work log replay receipts are scoped to the linked member and workspace", async () => {
  await withIntegrationApp(async ({ app, resetLimits }) => {
    const signIn = async (accountId: string, email: string) => ({
      authorization: `Bearer ${await issueTestMobileToken({
        accountId, email, authProvider: "email", hostedDomain: "mecorobotics.org",
        name: accountId, picture: null, role: "mentor", taskSubteamIds: [],
      })}`,
    });
    const jordan = await signIn("jordan", "jordan.lee@mecorobotics.org");
    const riley = await signIn("riley", "riley.kim@mecorobotics.org");
    const post = (headers: typeof jordan, notes: string) => {
      resetLimits();
      return app.inject({ method: "POST", url: "/api/work-logs", headers, payload: {
        taskId: "swerve-sensor-bundle", participantIds: ["ava"], hours: 1,
        date: "2026-04-23", submissionId: "device-entry-1", notes,
      } });
    };
    const first = await post(jordan, "Jordan entry");
    const second = await post(riley, "Riley entry");
    assert.equal(first.statusCode, 201, first.body);
    assert.equal(second.statusCode, 201, second.body);
    assert.notEqual(first.json().item.id, second.json().item.id);
    resetLimits();
    const started = await app.inject({ method: "POST", url: "/api/tutorial/session/start", headers: jordan });
    assert.equal(started.statusCode, 200, started.body);
    const tutorial = await post(jordan, "Tutorial entry");
    assert.equal(tutorial.statusCode, 201, tutorial.body);
    assert.equal((await post(jordan, "Tutorial entry")).json().replayed, true);
    resetLimits();
    const ended = await app.inject({ method: "POST", url: "/api/tutorial/session/reset", headers: jordan, payload: { mode: "session" } });
    assert.equal(ended.statusCode, 200, ended.body);
    assert.deepEqual((await post(jordan, "Jordan entry")).json(), { item: first.json().item, replayed: true });
  }, { env: { AUTH_EMAIL_SMTP_HOST: "smtp.example.test", AUTH_EMAIL_FROM: "noreply@mecorobotics.org" } });
});
