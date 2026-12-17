import { spawn } from "node:child_process";
import { readdirSync } from "node:fs";
import { cpus } from "node:os";
import { dirname, join, relative } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const named = process.argv.slice(2);
const files = named.length > 0
  ? named
  : readdirSync(here).filter((name) => /^test-.*\.mjs$/.test(name)).sort().map((name) => relative(process.cwd(), join(here, name)));
if (files.length === 0) {
  console.error(`run-tests: no test-*.mjs in ${here}`);
  process.exit(1);
}

const workers = Math.max(2, Math.min(files.length, cpus().length));
let cursor = 0;
const failures = [];

function runOne(file) {
  return new Promise((resolve) => {
    const child = spawn(process.execPath, [file], { stdio: ["ignore", "pipe", "pipe"] });
    let out = "";
    let err = "";
    child.stdout.on("data", (chunk) => (out += chunk));
    child.stderr.on("data", (chunk) => (err += chunk));
    child.on("close", (code) => {
      if (code !== 0) failures.push({ file, code, out, err });
      resolve();
    });
  });
}

const started = performance.now();
await Promise.all(
  Array.from({ length: workers }, async () => {
    for (;;) {
      const idx = cursor++;
      if (idx >= files.length) break;
      await runOne(files[idx]);
    }
  }),
);

if (failures.length > 0) {
  for (const each of failures) {
    console.error(`FAILED ${each.file} (exit ${each.code})`);
    if (each.out.trim()) console.error(each.out.trim());
    if (each.err.trim()) console.error(each.err.trim());
  }
  process.exit(1);
}
console.log(`${files.length} page test scripts passed in ${((performance.now() - started) / 1000).toFixed(2)}s`);
