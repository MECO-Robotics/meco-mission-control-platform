import { createCadRuntimeStore, runWithCadRuntimeStore } from "../../src/cad/cadStore";
import { createOnshapeRuntimeStore, runWithOnshapeRuntimeStore } from "../../src/onshape/cadStore";
import { testMobileSessionStore } from "./sessionAuth";
import { MemoryWebSessionStore } from "./webSessionMemoryStore";
import { saveEnv, restoreEnv } from "./environment";
import type { FastifyInstance } from "fastify";
import type { PrismaClient } from "@prisma/client";

import type { MobileSessionStore } from "../../src/auth/mobileSessionStoreTypes";
import type { WebSessionStore } from "../../src/auth/webSessionStore";
import { createPlatformStore, createMember, getSnapshot, resetStore, type MemberInput } from "../../src/data/store";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { resetRequestLimits } from "../../src/security/requestLimits";

const INTEGRATION_ENV_MODULES = [
  "../../src/app",
  "../../src/auth/authService",
  "../../src/auth/mobileSessionPlugin",
  "../../src/auth/mobileSessionPrismaStore",
  "../../src/auth/mobileSessionService",
  "../../src/auth/webSessionPlugin",
  "../../src/auth/webSessionService",
  "../../src/auth/webSessionStore",
  "../../src/cad/cadRoutes",
  "../../src/cad/cadImportService",
  "../../src/cad/parsing/stepParserRunner",
  "../../src/cad/routes/cadStepImportPayload",
  "../../src/cad/routes/cadStepImportRoutes",
  "../../src/config/env",
  "../../src/onshape/services/onshapeOAuthHealth",
  "../../src/onshape/onshapeOAuthRoutes",
  "../../src/onshape/services/onshapeOverview",
  "../../src/onshape/onshapeRoutes",
  "../../src/routes/authRoutes",
  "../../src/routes/emailAuthSchemas",
  "../../src/routes/mobileAuthRoutes",
  "../../src/routes/mobileAuthSchemas",
  "../../src/routes/purchaseRoutes",
  "../../src/routes/workflowActors",
  "../../src/routes/materialCountRoutes",
  "../../src/routes/registerRoutes",
  "../../src/routes/routeSchemas",
  "../../src/routes/webAuthRoutes",
  "../../src/slack/client",
  "../../src/slack/homeService",
  "../../src/storage/mediaUploadService",
] as const;

const APP_ENV_KEYS = [
  "NODE_ENV",
  "DATABASE_URL",
  "GOOGLE_CLIENT_ID",
  "AUTH_EMAIL_SMTP_HOST",
  "AUTH_EMAIL_FROM",
  "AUTH_MENTOR_EMAILS",
  "AUTH_MEMBER_SUBTEAMS_BY_EMAIL",
  "CORS_ORIGIN",
  "TRUST_PROXY_IPS",
  "API_RATE_LIMIT_MAX_REQUESTS",
  "API_RATE_LIMIT_WINDOW_SECONDS",
  "AUTH_RATE_LIMIT_MAX_REQUESTS",
  "AUTH_RATE_LIMIT_WINDOW_SECONDS",
  "AUTH_EMAIL_RATE_LIMIT_MAX_REQUESTS",
  "AUTH_EMAIL_RATE_LIMIT_WINDOW_SECONDS",
  "S3_ACCESS_KEY_ID",
  "S3_SECRET_ACCESS_KEY",
  "S3_ENDPOINT",
  "S3_PUBLIC_BASE_URL",
  "S3_REGION",
  "S3_BUCKET_PREFIX",
  "S3_BUCKET",
  "S3_PRESIGN_TTL_SECONDS",
  "MEDIA_IMAGE_UPLOAD_MAX_BYTES",
  "MEDIA_VIDEO_UPLOAD_MAX_BYTES",
  "MEDIA_UPLOAD_QUOTA_BYTES_PER_HOUR",
  "SLACK_BOT_TOKEN",
  "SLACK_ALERT_USERGROUP_HANDLES",
  "SLACK_CHANNEL_BUILD_ID",
  "SLACK_CHANNEL_MEETING_PLANS_RECAPS_ID",
  "SLACK_CHANNEL_PROGRAMMING_ID",
  "SLACK_CHANNEL_SCOUTING_STRATEGY_ID",
  "SLACK_CHANNEL_TRANSPORTATION_ATTENDANCE_ID",
  "ONSHAPE_BASE_URL",
  "ONSHAPE_OAUTH_CLIENT_ID",
  "ONSHAPE_OAUTH_CLIENT_SECRET",
  "ONSHAPE_OAUTH_REDIRECT_URI",
  "ONSHAPE_OAUTH_AUTHORIZATION_URL",
  "ONSHAPE_OAUTH_TOKEN_URL",
  "ONSHAPE_OAUTH_SCOPES",
  "ONSHAPE_OAUTH_ACCESS_TOKEN",
  "ONSHAPE_OAUTH_REFRESH_TOKEN",
  "ONSHAPE_OAUTH_TOKEN_EXPIRES_AT",
  "ONSHAPE_OAUTH_TOKEN",
  "ONSHAPE_CREDENTIAL_REFERENCE",
  "CAD_STORE_DRIVER",
  "CAD_STEP_UPLOAD_MAX_BYTES",
  "CAD_STEP_PARSER_MODE",
  "CAD_STEP_PARSER_TIMEOUT_MS",
  "CAD_STEP_PARSER_MAX_CONCURRENCY",
  "CAD_STEP_PARSER_MAX_QUEUE",
  "CAD_STEP_PARSER_MAX_OLD_SPACE_MB",
  "CAD_STEP_PARSER_MAX_RESULT_BYTES",
] as const;

type AppEnvKey = (typeof APP_ENV_KEYS)[number];

function configureEnv(overrides?: Partial<Record<AppEnvKey, string | undefined>>) {
  process.env.NODE_ENV = "development";
  process.env.DATABASE_URL =
    "postgresql://postgres:postgres@localhost:5432/meco_platform?schema=public";
  delete process.env.CORS_ORIGIN;
  delete process.env.TRUST_PROXY_IPS;
  delete process.env.GOOGLE_CLIENT_ID;
  delete process.env.AUTH_EMAIL_SMTP_HOST;
  delete process.env.AUTH_EMAIL_FROM;
  delete process.env.AUTH_MENTOR_EMAILS;
  delete process.env.AUTH_MEMBER_SUBTEAMS_BY_EMAIL;
  process.env.API_RATE_LIMIT_MAX_REQUESTS = "1";
  process.env.API_RATE_LIMIT_WINDOW_SECONDS = "60";
  process.env.AUTH_RATE_LIMIT_MAX_REQUESTS = "1";
  process.env.AUTH_RATE_LIMIT_WINDOW_SECONDS = "60";
  process.env.AUTH_EMAIL_RATE_LIMIT_MAX_REQUESTS = "1";
  process.env.AUTH_EMAIL_RATE_LIMIT_WINDOW_SECONDS = "60";
  process.env.S3_ACCESS_KEY_ID = "test-access-key";
  process.env.S3_SECRET_ACCESS_KEY = "test-secret-key";
  process.env.S3_ENDPOINT = "https://s3.example.test";
  process.env.S3_PUBLIC_BASE_URL = "https://cdn.example.test";
  process.env.S3_REGION = "us-test-1";
  process.env.S3_BUCKET_PREFIX = "meco-pm";
  process.env.S3_BUCKET = "meco-pm";
  process.env.S3_PRESIGN_TTL_SECONDS = "300";
  process.env.MEDIA_IMAGE_UPLOAD_MAX_BYTES = String(15 * 1024 * 1024);
  process.env.MEDIA_VIDEO_UPLOAD_MAX_BYTES = String(250 * 1024 * 1024);
  process.env.MEDIA_UPLOAD_QUOTA_BYTES_PER_HOUR = String(1024 * 1024 * 1024);
  delete process.env.SLACK_BOT_TOKEN;
  process.env.SLACK_ALERT_USERGROUP_HANDLES = "allmentors,allstudents";
  process.env.SLACK_CHANNEL_BUILD_ID = "C03171JMMB4";
  process.env.SLACK_CHANNEL_MEETING_PLANS_RECAPS_ID = "C03MXBFGAM6";
  process.env.SLACK_CHANNEL_PROGRAMMING_ID = "C02BLURKRED";
  process.env.SLACK_CHANNEL_SCOUTING_STRATEGY_ID = "C05SW57962E";
  process.env.SLACK_CHANNEL_TRANSPORTATION_ATTENDANCE_ID = "C088N9VC6H4";
  process.env.ONSHAPE_BASE_URL = "https://cad.onshape.com";
  process.env.ONSHAPE_OAUTH_CLIENT_ID = "test-onshape-client";
  process.env.ONSHAPE_OAUTH_CLIENT_SECRET = "test-onshape-secret";
  process.env.ONSHAPE_OAUTH_REDIRECT_URI = "https://mission.test/api/onshape/oauth/callback";
  process.env.ONSHAPE_OAUTH_AUTHORIZATION_URL = "https://oauth.onshape.com/oauth/authorize";
  process.env.ONSHAPE_OAUTH_TOKEN_URL = "https://oauth.onshape.com/oauth/token";
  process.env.ONSHAPE_OAUTH_SCOPES = "OAuth2Read";
  delete process.env.ONSHAPE_OAUTH_ACCESS_TOKEN;
  delete process.env.ONSHAPE_OAUTH_REFRESH_TOKEN;
  delete process.env.ONSHAPE_OAUTH_TOKEN_EXPIRES_AT;
  delete process.env.ONSHAPE_OAUTH_TOKEN;
  delete process.env.ONSHAPE_CREDENTIAL_REFERENCE;
  process.env.CAD_STORE_DRIVER = "runtime";
  delete process.env.CAD_STEP_UPLOAD_MAX_BYTES;
  delete process.env.CAD_STEP_PARSER_MODE;
  delete process.env.CAD_STEP_PARSER_TIMEOUT_MS;
  delete process.env.CAD_STEP_PARSER_MAX_CONCURRENCY;
  delete process.env.CAD_STEP_PARSER_MAX_QUEUE;
  delete process.env.CAD_STEP_PARSER_MAX_OLD_SPACE_MB;
  delete process.env.CAD_STEP_PARSER_MAX_RESULT_BYTES;

  for (const [key, value] of Object.entries(overrides ?? {}) as Array<[AppEnvKey, string | undefined]>) {
    if (value === undefined) {
      delete process.env[key];
    } else {
      process.env[key] = value;
    }
  }
}

function resetIntegrationEnvModuleCache() {
  for (const modulePath of INTEGRATION_ENV_MODULES) {
    try {
      delete require.cache[require.resolve(modulePath)];
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code !== "MODULE_NOT_FOUND") {
        throw error;
      }
    }
  }
}

export async function withIntegrationApp(
  run: (context: {
    app: FastifyInstance;
    resetLimits: typeof resetRequestLimits;
  }) => Promise<void>,
  options?: {
    env?: Partial<Record<AppEnvKey, string | undefined>>;
    members?: MemberInput[];
    snapshot?: import("../../src/domain/types").SnapshotView;
    mobileSessionStore?: MobileSessionStore;
    webSessionStore?: WebSessionStore;
    prisma?: PrismaClient;
  },
) {
  const envSnapshot = saveEnv(APP_ENV_KEYS);
  const preferencesDirectory = mkdtempSync(join(tmpdir(), "meco-preferences-"));

  try {
    configureEnv(options?.env);
    resetIntegrationEnvModuleCache();
    const { buildApp } = require("../../src/app") as typeof import("../../src/app");
    const platformStore = createPlatformStore({ durability: "memory" });
    const cadStore = createCadRuntimeStore();
    const onshapeStore = createOnshapeRuntimeStore();
    await platformStore.run(() => runWithCadRuntimeStore(cadStore, () => runWithOnshapeRuntimeStore(onshapeStore, async () => {
      const app = await buildApp({
        platformStore,
        cadStore,
        onshapeStore,
        userPreferencesPath: join(preferencesDirectory, "preferences.json"),
        mobileSessionStore: options?.mobileSessionStore ?? testMobileSessionStore,
        webSessionStore: options?.webSessionStore ?? new MemoryWebSessionStore(),
        prisma: options?.prisma,
      });
      resetStore(options?.snapshot);
      for (const member of options?.members ?? []) {
        if (!getSnapshot().members.some((candidate) => candidate.email === member.email)) {
          createMember(member);
        }
      }

      try {
        resetRequestLimits();
        await run({ app, resetLimits: resetRequestLimits });
      } finally {
        await app.close();
        resetRequestLimits();
      }
    })));
  } finally {
    rmSync(preferencesDirectory, { recursive: true, force: true });
    restoreEnv(envSnapshot);
    resetIntegrationEnvModuleCache();
  }
}
