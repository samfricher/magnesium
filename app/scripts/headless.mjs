import { execFileSync, spawn } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { webkit } from "playwright-core";

import { clean } from "./headless-host.mjs";

const APP = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const ALL = ["selftest", "visuals.mjs", "visuals-use.mjs", "visuals-locked.mjs"];
const CLOCK = "0.1";
const USAGE = "usage: node scripts/headless.mjs all|selftest|script <name.mjs> [--copies N] [--runs <dir>] [--host <mg-headless>] [--dist <dir>] [--runtime <magnesium>] [--only <section>[,<section>...]] [--list] [--keep] [--real-time]";

function refuse(words, code = 1) {
  console.error(words);
  process.exit(code);
}

function options(argv) {
  const given = { kinds: [], copies: 1, keep: false, runs: tmpdir() };
  for (let i = 0; i < argv.length; i++) {
    const flag = argv[i];
    if (flag === "all") given.kinds = ALL;
    else if (flag === "selftest") given.kinds = [flag];
    else if (flag === "--keep") given.keep = true;
    else if (flag === "--list") given.list = true;
    else if (flag === "--real-time") given.realTime = true;
    else if (!["script", "--copies", "--runs", "--host", "--dist", "--runtime", "--only"].includes(flag)) refuse(`headless: unknown argument ${flag}\n${USAGE}`, 64);
    else if (!argv[++i]) refuse(`headless: ${flag} needs a value\n${USAGE}`, 64);
    else if (flag === "script") given.kinds = [argv[i]];
    else if (flag === "--copies") given.copies = Math.max(1, Number(argv[i]) || 1);
    else if (flag === "--only") given.only = argv[i];
    else given[flag.slice(2)] = resolve(argv[i]);
  }
  if (given.kinds.length === 0) refuse(USAGE, 64);
  if ((given.only || given.list) && given.kinds.length !== 1) refuse(`headless: --only and --list name sections of one check, not of all\n${USAGE}`, 64);
  return given;
}

const running = new Set();
let stopped = false;

async function clear(group) {
  for (const began = Date.now(); ; ) {
    try {
      process.kill(-group, Date.now() - began > 5000 ? "SIGKILL" : "SIGTERM");
    } catch {
      return;
    }
    await new Promise((done) => setTimeout(done, 100));
  }
}

async function start(program, args, env = process.env, cwd = APP) {
  const child = spawn(program, args, { cwd, env, stdio: ["ignore", "pipe", "pipe"], detached: true });
  running.add(child.pid);
  let out = "";
  let err = "";
  child.stdout.setEncoding("utf8").on("data", (chunk) => (out += chunk));
  child.stderr.setEncoding("utf8").on("data", (chunk) => (err += chunk));
  const ended = new Promise((done) => child.on("close", done));
  const code = await new Promise((done) => child.on("exit", done));
  await clear(child.pid);
  await ended;
  running.delete(child.pid);
  return { code, out, err };
}

process.on("exit", () => {
  for (const group of running) void clear(group);
});
for (const signal of ["SIGINT", "SIGTERM", "SIGHUP"])
  process.on(signal, () => {
    stopped = true;
    for (const group of running) void clear(group);
  });

async function cargo(cwd, name, ...more) {
  const { code, out, err } = await start("cargo", ["build", "--locked", "--message-format=json-render-diagnostics", ...more], process.env, cwd);
  const made = out.split("\n").filter((line) => line.includes('"executable":"')).map((line) => JSON.parse(line));
  return { ok: code === 0, words: err, path: made.find((each) => each.target.name === name)?.executable };
}

async function pages(path) {
  const { code, out, err } = await start("npm", ["run", "build", "--", "--outDir", path]);
  return { ok: code === 0, words: out + err, path };
}

async function copy(kind, n) {
  const began = Date.now();
  const out = join(base, `${kind.replace(/\.mjs$/, "")}-${n}`);
  mkdirSync(out);
  const env = { ...clean(process.env), TMPDIR: out, MAGNESIUM_HEADLESS_DIST: given.dist, MAGNESIUM_TEST_CLOCK: given.realTime ? "" : CLOCK };
  const ran =
    kind === "selftest"
      ? await start("sh", [join(APP, "scripts/selftest.sh"), "--quick", ...only], { ...env, MAGNESIUM_KEEP_WORK: "1", MAGNESIUM_TEST_BINARY: given.runtime, MAGNESIUM_APP_BIN: join(APP, "scripts/headless-app.mjs"), MAGNESIUM_HEADLESS_HOST: given.host })
      : await start(process.execPath, ["--import", join(APP, "scripts/headless-hook.mjs"), join(APP, "scripts", kind), given.host, join(out, "out"), given.runtime, ...only], env);
  writeFileSync(join(out, "said.log"), ran.out + ran.err);
  let steps = 0;
  let skipped = [];
  let problems = ran.err.split("\n").filter(Boolean).slice(0, 12);
  try {
    if (kind === "selftest") {
      const report = JSON.parse(ran.out);
      steps = Object.keys(report.steps ?? {}).length;
      skipped = Object.entries(report.steps ?? {}).filter(([, step]) => step?.skipped).map(([name, step]) => `${name}: ${step.skipped}`);
      problems = [report.failure ?? report.error, ...(report.errors ?? [])].filter(Boolean);
    } else {
      const report = JSON.parse(readFileSync(join(out, "out/run.json"), "utf8"));
      steps = report.steps.length;
      skipped = (report.skipped ?? []).map((each) => `${each.what}: ${each.why}`);
      problems = report.problems.length > 0 ? report.problems : problems;
    }
  } catch {
  }
  if (steps === 0) problems.push("it reported no step");
  const ok = ran.code === 0 && steps > 0;
  if (ok && !given.keep) rmSync(out, { recursive: true, force: true });
  return { kind, copy: n, ok, code: ran.code, steps, skipped, problems: ok ? [] : problems, ms: Date.now() - began, ...(existsSync(out) ? { kept: out } : {}) };
}

const given = options(process.argv.slice(2));
const only = given.only ? ["--only", given.only] : [];
if (given.list) {
  const [kind] = given.kinds;
  const listed = kind === "selftest" ? execFileSync("sh", [join(APP, "scripts/selftest.sh"), "--list"], { cwd: APP, encoding: "utf8" }) : execFileSync(process.execPath, [join(APP, "scripts", kind), "--list"], { cwd: APP, encoding: "utf8" });
  process.stdout.write(listed);
  process.exit(0);
}
const ready = { host: given.host, pages: given.dist && join(given.dist, "index.html"), runtime: given.runtime };
for (const [name, path] of Object.entries(ready)) if (path && !existsSync(path)) refuse(`headless: the ${name} given: nothing at ${path}`);
if (!existsSync(webkit.executablePath())) refuse("headless: Playwright's WebKit is not installed; in app/, run: npx playwright-core install webkit");
mkdirSync(given.runs, { recursive: true });
const base = mkdtempSync(join(given.runs, "headless-"));
const seconds = (from) => `${((Date.now() - from) / 1000).toFixed(1)} s`;
const tidy = () => rmSync(base, { recursive: true, force: true, maxRetries: 5 });

const building = Date.now();
const built = await Promise.all([
  given.host ?? cargo(APP, "mg-headless", "-p", "mg-headless"),
  given.dist ?? pages(join(base, "pages")),
  given.runtime ?? cargo(resolve(APP, ".."), "magnesium"),
]);
const broken = built.filter((each) => each.ok === false);
if (stopped || broken.length > 0) {
  tidy();
  refuse(stopped ? "headless: stopped" : `${broken.map((each) => each.words).join("\n")}\nheadless: the build failed`, stopped ? 130 : 1);
}
[given.host, given.dist, given.runtime] = built.map((each) => each.path ?? each);
const buildTime = seconds(building);

const began = Date.now();
const results = await Promise.all(given.kinds.flatMap((kind) => Array.from({ length: given.copies }, (_, n) => copy(kind, n + 1))));
if (stopped) {
  tidy();
  refuse("headless: stopped", 130);
}
for (const result of results) console.log(JSON.stringify(result));
for (const kind of given.kinds) {
  const own = results.filter((result) => result.kind === kind);
  console.log(`headless ${kind}: ${own.filter((result) => result.ok).length} of ${own.length} passed, the slowest in ${(Math.max(...own.map((result) => result.ms)) / 1000).toFixed(1)} s`);
}
const failed = results.filter((result) => !result.ok);
for (const result of failed) console.log(`headless: ${result.kind} ${result.copy} failed, kept in ${result.kept}`);
if (failed.length === 0 && !given.keep) tidy();
const taken = Object.keys(ready).filter((name) => ready[name]);
console.log(`headless: built in ${buildTime}, ran in ${seconds(began)}, ${given.realTime ? "in real time" : `timers at ${CLOCK} of real time`}${taken.length > 0 ? `; ${taken.join(", ")} given, not built` : ""}`);
process.exit(failed.length > 0 ? 1 : 0);
