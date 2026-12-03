import assert from "node:assert/strict";
import { test } from "node:test";
import { withIntegrationApp } from "./helpers/appIntegrationHarness";

test("media signing enforces an identity-scoped hourly byte quota", async () => {
  await withIntegrationApp(async ({ app, resetLimits }) => {
    const first = await app.inject({
      method: "POST",
      url: "/api/media/presign-upload",
      payload: {
        projectId: "project-media-2026",
        fileName: "first.png",
        contentType: "image/png",
        sizeBytes: 800,
      },
    });
    assert.equal(first.statusCode, 200);

    resetLimits();
    const overQuota = await app.inject({
      method: "POST",
      url: "/api/media/presign-upload",
      payload: {
        projectId: "project-media-2026",
        fileName: "second.png",
        contentType: "image/png",
        sizeBytes: 800,
      },
    });
    assert.equal(overQuota.statusCode, 429);
  }, {
    env: { MEDIA_UPLOAD_QUOTA_BYTES_PER_HOUR: "1500" },
  });
});
