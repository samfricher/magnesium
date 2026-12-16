import { spawn, execFileSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync, createWriteStream } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { webkit } from "playwright-core";

const APP = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const ROOT = resolve(APP, "..");
const VIEW = { width: 1040, height: 720 };
const LIMIT_MS = 300_000;

function options(argv) {
  const given = { copies: 1, keep: false, scale: 2, runs: process.env.HEADLESS_RUNS || tmpdir() };
  for (let i = 0; i < argv.length; i++) {
    const flag = argv[i];
    const value = () => argv[++i];
    if (flag === "--copies") given.copies = Math.max(1, Number(value()) || 1);
    else if (flag === "--host") given.host = resolve(value());
    else if (flag === "--dist") given.dist = resolve(value());
    else if (flag === "--runtime") given.runtime = resolve(value());
    else if (flag === "--runs") given.runs = resolve(value());
    else if (flag === "--keep") given.keep = true;
    else if (flag === "--scale") given.scale = Number(value()) || 2;
    else if (flag === "selftest") given.what = "selftest";
    else if (flag === "script") {
      given.what = "script";
      given.script = value();
    }
    else {
      console.error(`headless: unknown argument ${flag}`);
      process.exit(64);
    }
  }
  given.host ??= [join(APP, "target/debug/mg-headless"), join(APP, "target/release/mg-headless")].find(existsSync);
  given.dist ??= join(APP, "dist");
  given.runtime ??= [process.env.MAGNESIUM_TEST_BINARY, join(ROOT, "target/debug/magnesium"), join(ROOT, "target/release/magnesium")].find((path) => path && existsSync(path));
  return given;
}

function tinyPdf(path) {
  const objs = [];
  const add = (body) => objs.push(body);
  add("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>");
  const font = 1;
  const words = ["Selectable words on page one", "Selectable words on page two"];
  const parent = objs.length + 1 + 2 * words.length;
  const kids = [];
  for (const line of words) {
    const stream = `BT /F1 24 Tf 72 700 Td (${line}) Tj ET`;
    add(`<< /Length ${stream.length} >>\nstream\n${stream}\nendstream`);
    const content = objs.length;
    add(`<< /Type /Page /Parent ${parent} 0 R /MediaBox [0 0 612 792] /Contents ${content} 0 R /Resources << /Font << /F1 ${font} 0 R >> >> >>`);
    kids.push(objs.length);
  }
  add(`<< /Type /Pages /Kids [${kids.map((k) => `${k} 0 R`).join(" ")}] /Count ${kids.length} >>`);
  add(`<< /Type /Catalog /Pages ${parent} 0 R >>`);
  const catalog = objs.length;
  let body = "%PDF-1.4\n";
  const offsets = [];
  objs.forEach((obj, n) => {
    offsets.push(body.length);
    body += `${n + 1} 0 obj\n${obj}\nendobj\n`;
  });
  const xref = body.length;
  body += `xref\n0 ${objs.length + 1}\n0000000000 65535 f \n` + offsets.map((o) => `${String(o).padStart(10, "0")} 00000 n \n`).join("");
  body += `trailer\n<< /Size ${objs.length + 1} /Root ${catalog} 0 R >>\nstartxref\n${xref}\n%%EOF\n`;
  writeFileSync(path, Buffer.from(body, "latin1"));
}

function prepare(base, runtime) {
  mkdirSync(base, { recursive: true });
  const work = mkdtempSync(join(base, "selftest-"));
  for (const dir of ["Demo-Course", "home", "window", "agent", "bin", "installed"]) mkdirSync(join(work, dir), { recursive: true });
  for (const name of ["open", "xdg-open"]) writeFileSync(join(work, "bin", name), `#!/bin/sh\nprintf '%s\\n' "$*" >> '${join(work, "opened.log")}'\n`, { mode: 0o755 });
  writeFileSync(
    join(work, "claude"),
    `#!/bin/sh\nexport STAND_IN_LOG='${join(work, "agent.log")}'\nexport STAND_IN_STATE='${join(work, "agent")}'\nexec python3 '${join(APP, "crates/core/tests/stand_in_agent.py")}' "$@"\n`,
    { mode: 0o755 },
  );
  writeFileSync(join(work, "magnesium"), `#!/bin/sh\nHOME='${join(work, "home")}' exec '${runtime}' "$@"\n`, { mode: 0o755 });
  try {
    execFileSync(join(work, "magnesium"), ["init", "--json"], { cwd: join(work, "Demo-Course"), stdio: "ignore", env: { ...clean(process.env), PATH: `${join(work, "bin")}:${process.env.PATH}` } });
  } catch {
  }
  const materials = join(work, "Demo-Course/Study/materials");
  mkdirSync(materials, { recursive: true });
  let notes = "# Week 1 notes\n\n";
  for (let n = 1; n <= 24; n++) notes += `Paragraph ${n} of the notes, a line of plain words about samples and their means.\n\n`;
  notes += "The standard error is the *spread* of the sample mean from sample to sample.\n";
  writeFileSync(join(materials, "Week 1 notes.md"), notes);
  tinyPdf(join(materials, "Week 1 slides.pdf"));
  return work;
}

function clean(env) {
  const kept = { ...env };
  for (const key of Object.keys(kept)) if (/^(CLAUDE|ANTHROPIC)/.test(key) || /^MAGNESIUM_APP_/.test(key)) delete kept[key];
  return kept;
}

function startHost(given, work) {
  const env = {
    ...clean(process.env),
    HOME: join(work, "home"),
    PATH: `${join(work, "bin")}:${process.env.PATH}`,
    MAGNESIUM_APP_SELFTEST: join(work, "report.json"),
    MAGNESIUM_APP_AGENT: join(work, "claude"),
    MAGNESIUM_APP_HOME: join(work, "window"),
    MAGNESIUM_APP_FOLDER: join(work, "Demo-Course"),
    MAGNESIUM_APP_RUNTIME: join(work, "magnesium"),
    MAGNESIUM_APP_INSTALL_TO: join(work, "installed/magnesium"),
    MAGNESIUM_HEADLESS_NOTED: join(work, "noted.log"),
  };
  const log = createWriteStream(join(work, "host.log"));
  const child = spawn(given.host, ["--dist", given.dist], { env, stdio: ["ignore", "pipe", "pipe"] });
  child.stderr.pipe(log);
  const exited = new Promise((done) => child.on("exit", (code, signal) => done({ code, signal })));
  const address = new Promise((done, fail) => {
    let seen = "";
    child.stdout.on("data", (chunk) => {
      log.write(chunk);
      seen += chunk;
      const found = /mg-headless (http:\/\/\S+)/.exec(seen);
      if (found) done(found[1]);
    });
    child.on("exit", () => fail(new Error(`the host ended before it listened: ${readFileSync(join(work, "host.log"), "utf8").slice(-800)}`)));
  });
  return { child, exited, address };
}

async function once(browser, given, n) {
  const started = Date.now();
  const work = prepare(given.runs, given.runtime);
  const host = startHost(given, work);
  const url = await host.address;
  const listening = Date.now();
  const context = await browser.newContext({ viewport: VIEW, deviceScaleFactor: given.scale });
  const page = await context.newPage();
  const console_ = createWriteStream(join(work, "page.log"));
  page.on("console", (message) => console_.write(`${message.type()}: ${message.text()}\n`));
  page.on("pageerror", (error) => console_.write(`pageerror: ${error.message}\n`));
  page.on("crash", () => console_.write("crash\n"));
  await page.goto(url);
  const loaded = Date.now();
  const timer = setTimeout(() => host.child.kill("SIGKILL"), LIMIT_MS);
  const ended = await host.exited;
  clearTimeout(timer);
  const finished = Date.now();
  await context.close().catch(() => {});
  console_.end();
  let report = null;
  try {
    report = JSON.parse(readFileSync(join(work, "report.json"), "utf8"));
  } catch {
  }
  const result = {
    copy: n,
    ok: report?.ok === true,
    failure: report?.failure ?? report?.error ?? (report ? null : `no report; the host ended with ${JSON.stringify(ended)}`),
    errors: report?.errors ?? [],
    steps: report?.steps ? Object.keys(report.steps).length : 0,
    skipped: report?.steps ? Object.entries(report.steps).filter(([, value]) => value && typeof value === "object" && "skipped" in value).map(([name, value]) => `${name}: ${value.skipped}`) : [],
    ms: { listen: listening - started, load: loaded - listening, run: finished - loaded, whole: finished - started },
    work,
  };
  if (result.ok && !given.keep) rmSync(work, { recursive: true, force: true });
  return result;
}

function script(given, n) {
  const started = Date.now();
  mkdirSync(given.runs, { recursive: true });
  const out = mkdtempSync(join(given.runs, `${given.script.replace(/\.mjs$/, "")}-`));
  const env = { ...clean(process.env), MAGNESIUM_HEADLESS_RUNS: out, MAGNESIUM_HEADLESS_DIST: given.dist };
  const child = spawn(process.execPath, ["--import", join(APP, "scripts/headless-hook.mjs"), join(APP, "scripts", given.script), given.host, join(out, "out"), given.runtime], { cwd: APP, env, stdio: ["ignore", "pipe", "pipe"] });
  const log = createWriteStream(join(out, "script.log"));
  let said = "";
  child.stdout.on("data", (chunk) => log.write(chunk));
  child.stderr.on("data", (chunk) => {
    log.write(chunk);
    said += chunk;
  });
  return new Promise((done) =>
    child.on("exit", (code) => {
      let steps = 0;
      let skipped = [];
      try {
        const kept = JSON.parse(readFileSync(join(out, "out/run.json"), "utf8"));
        steps = kept.steps.length;
        skipped = (kept.skipped ?? []).map((each) => `${each.what}: ${each.why}`);
      } catch {
      }
      const result = { copy: n, script: given.script, ok: code === 0, code, steps, skipped, problems: said.trim().split("\n").filter(Boolean).slice(0, 12), ms: Date.now() - started, out };
      if (result.ok && !given.keep) rmSync(out, { recursive: true, force: true });
      done(result);
    }),
  );
}

const given = options(process.argv.slice(2));
if (given.what !== "selftest" && given.what !== "script") {
  console.error("usage: node scripts/headless.mjs selftest|script <name.mjs> [--copies N] [--runs <dir>] [--host <mg-headless>] [--dist <dir>] [--runtime <magnesium>] [--keep]");
  process.exit(64);
}
for (const [name, path] of [["host", given.host], ["pages", given.dist && join(given.dist, "index.html")], ["runtime", given.runtime]]) {
  if (!path || !existsSync(path)) {
    console.error(`headless: no ${name} found (${path ?? "none"})`);
    process.exit(1);
  }
}
const began = Date.now();
if (given.what === "script") {
  const done = await Promise.all(Array.from({ length: given.copies }, (_, n) => script(given, n + 1)));
  for (const result of done) console.log(JSON.stringify(result));
  const passed = done.filter((result) => result.ok).length;
  console.log(`headless ${given.script}: ${passed} of ${done.length} passed in ${((Date.now() - began) / 1000).toFixed(1)} s`);
  process.exit(passed === done.length ? 0 : 1);
}
const browser = await webkit.launch({ headless: true });
const results = await Promise.all(Array.from({ length: given.copies }, (_, n) => once(browser, given, n + 1)));
await browser.close();
for (const result of results) console.log(JSON.stringify(result));
const passed = results.filter((result) => result.ok).length;
console.log(`headless self-test: ${passed} of ${results.length} passed in ${((Date.now() - began) / 1000).toFixed(1)} s`);
process.exit(passed === results.length ? 0 : 1);
