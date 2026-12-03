import { execFileSync, spawnSync } from "node:child_process";
import { createRequire } from "node:module";
import { randomBytes } from "node:crypto";
import { setTimeout } from "node:timers/promises";

const { testDatabaseUrl } = createRequire(import.meta.url)("../test/helpers/testDatabase.ts");
const verify = process.argv.includes("--verify");
let container;
function docker(args, options) {
  return execFileSync("docker", args, { encoding: "utf8", stdio: ["ignore", "pipe", "inherit"], ...options }).trim();
}

function runNode(args) {
  execFileSync(process.execPath, args, { stdio: "inherit" });
}

function npmRun(script) {
  runNode([process.env.npm_execpath, "run", script]);
}

function stopContainer() {
  if (container) {
    docker(["stop", container]);
    container = undefined;
  }
}

for (const [signal, code] of [["SIGINT", 130], ["SIGTERM", 143]]) {
  process.once(signal, () => {
    stopContainer();
    process.exit(code);
  });
}

try {
  if (!process.env.TEST_DATABASE_URL) {
    const password = randomBytes(24).toString("hex");
    container = docker(["run", "--detach", "--rm", "--publish", "127.0.0.1::5432",
      "--env", "POSTGRES_USER=platform_test", "--env", "POSTGRES_DB=platform_test",
      "--env", "POSTGRES_PASSWORD", "postgres:16-alpine"], { env: { ...process.env, POSTGRES_PASSWORD: password } });
    const address = docker(["port", container, "5432/tcp"]);
    process.env.TEST_DATABASE_URL = `postgresql://platform_test:${password}@${address}/platform_test`;
    const deadline = Date.now() + 60000;
    while (spawnSync("docker", ["exec", container, "pg_isready", "-h", "127.0.0.1", "-U", "platform_test", "-d", "platform_test"], { stdio: "ignore" }).status !== 0) {
      if (Date.now() >= deadline) throw new Error("Disposable PostgreSQL did not become ready.");
      await setTimeout(1000);
    }
  }
  process.env.DATABASE_URL = testDatabaseUrl(process.env.TEST_DATABASE_URL);
  if (container) npmRun("prisma:deploy");
  if (verify) {
    for (const script of ["contracts:verify", "prisma:generate", "typecheck:test"]) npmRun(script);
  }
  runNode(["scripts/run-tests.mjs"]);
  if (verify) npmRun("build");
} catch (error) {
  console.error(error.code === "ENOENT" && error.path === "docker"
    ? "Start Docker or provide TEST_DATABASE_URL for a prepared loopback PostgreSQL database ending in _test."
    : error.message);
  process.exitCode = 1;
} finally {
  stopContainer();
}
