import { run } from "node:test";
import { tap } from "node:test/reporters";
import { readdirSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const testRoot = path.join(repoRoot, "test");

function discoverTests(directory) {
  return readdirSync(directory, { withFileTypes: true }).flatMap((entry) => {
    const entryPath = path.join(directory, entry.name);

    if (entry.isDirectory()) {
      return discoverTests(entryPath);
    }

    if (entry.isFile() && entry.name.endsWith(".test.ts")) {
      return [entryPath];
    }

    return [];
  });
}

const testFiles = discoverTests(testRoot).sort();

if (testFiles.length === 0) {
  console.error("No test files found under ./test.");
  process.exit(1);
}

const caseBudget = 32;
const results = run({ files: testFiles, cwd: repoRoot, execArgv: ["--import", "tsx"] });
results.on("test:summary", ({ file, counts, success }) => {
  if (file) return;
  if (!success || counts.tests === 0 || counts.skipped || counts.todo) process.exitCode = 1;
  if (counts.tests > caseBudget) {
    console.error(`Platform suite ran ${counts.tests} cases; the budget is ${caseBudget} (plus 8 deployment probes).`);
    process.exitCode = 1;
  }
});
results.compose(tap).pipe(process.stdout);
