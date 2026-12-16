import { execFileSync } from "node:child_process";
import { createWriteStream, mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

import { drive } from "./drive.mjs";
import { openPage, scratchEnv } from "./headless-host.mjs";

export const APP = resolve(dirname(fileURLToPath(import.meta.url)), "..");
export const sleep = (ms) => new Promise((done) => setTimeout(done, ms));
export const ownCopy = (binary) => binary;

for (const signal of ["SIGINT", "SIGTERM"]) process.on(signal, () => process.exit(130));

export function openRun({ binary, out, stem = (name) => name, runtimeProgram, map = false }) {
  mkdirSync(out, { recursive: true });
  const run = { started: new Date().toISOString(), binary, headless: true, steps: [], problems: [], shots: [] };
  const problem = (what) => {
    run.problems.push(what);
    console.error(`${basename(process.argv[1] ?? "window", ".mjs")}: ${what}`);
  };
  const save = () => writeFileSync(join(out, "run.json"), JSON.stringify(run, null, 2));

  const scratch = mkdtempSync(join(tmpdir(), "mg-pages-"));
  run.scratch = scratch;
  const base = scratchEnv(scratch);
  const courseEnv = runtimeProgram ? { ...base, MAGNESIUM_TEST_BINARY: runtimeProgram } : base;
  execFileSync("sh", [join(APP, "scripts/scratch-course.sh"), scratch], { encoding: "utf8", env: courseEnv });
  if (map) execFileSync("python3", [join(APP, "scripts/scratch-map.py"), scratch], { encoding: "utf8", env: courseEnv });
  const runtime = join(scratch, "magnesium");
  const agent = join(scratch, "claude");
  const photo = join(scratch, "working-photo.png");
  execFileSync("cp", [join(APP, "src-tauri/app-icon.png"), photo]);
  writeFileSync(agent, `#!/bin/sh\nexport STAND_IN_LOG='${join(scratch, "model.log")}'\nexec python3 '${join(APP, "crates/core/tests/stand_in_model.py")}' "$@"\n`, { mode: 0o755 });
  const pluginAgent = join(scratch, "claude-plugin");
  mkdirSync(join(scratch, "agent"), { recursive: true });
  writeFileSync(
    pluginAgent,
    `#!/bin/sh\nexport STAND_IN_LOG='${join(scratch, "agent.log")}'\nexport STAND_IN_STATE='${join(scratch, "agent")}'\nexec python3 '${join(APP, "crates/core/tests/stand_in_agent.py")}' "$@"\n`,
    { mode: 0o755 },
  );
  const kept = { port: 0, state: undefined };

  async function launch(name, home, withAgent = agent, more = {}) {
    const driveDir = join(scratch, "drive", name);
    mkdirSync(driveDir, { recursive: true });
    const env = { ...base, MAGNESIUM_APP_HOME: home, MAGNESIUM_APP_RUNTIME: runtime, MAGNESIUM_APP_DRIVE: driveDir, MAGNESIUM_APP_AGENT: withAgent, ...more };
    const log = createWriteStream(join(out, `window-${stem(name)}.log`));
    const { child, exited, url, context, page } = await openPage(binary, { env, log, port: kept.port, storageState: kept.state });
    kept.port = Number(new URL(url).port);
    const queue = (op, options) => drive(driveDir, op, options);
    const window = {
      name,
      child,
      exited,
      driveDir,
      page,
      context,
      op: async (op, options) => {
        if (op.op === "frame") {
          const size = { width: op.width ?? page.viewportSize().width, height: op.height ?? page.viewportSize().height };
          await page.setViewportSize(size);
          await sleep(300);
          return { ok: true, frame: size, inner: await page.evaluate(() => ({ width: window.innerWidth, height: window.innerHeight })) };
        }
        return queue(op, options);
      },
    };
    const start = Date.now();
    for (;;) {
      const answer = await window.op({ op: "ready" }, { timeoutMs: 5_000 });
      if (answer.ok && answer.ready) break;
      if (Date.now() - start > 60_000) {
        problem(`${name}: the window never called ready()`);
        break;
      }
      await sleep(250);
    }
    await step(window, `${name}: settle`, { op: "wait_idle", timeout_ms: 60_000 });
    return window;
  }

  async function step(window, label, op) {
    const answer = await window.op(op);
    run.steps.push({ label, op, answer: op.op === "text" ? "(kept apart)" : answer });
    if (!answer.ok) problem(`${label}: ${answer.error ?? "not ok"}`);
    save();
    return answer;
  }

  async function shoot(window, name, what, schemes = ["dark", "light"]) {
    const files = [];
    for (const scheme of schemes) {
      await window.op({ op: "scheme", scheme });
      await sleep(150);
      const file = join(out, `${stem(name)}-${scheme}.png`);
      try {
        await window.page.screenshot({ path: file });
        files.push(file);
      } catch (error) {
        problem(`photo ${stem(name)}-${scheme}: ${String(error).trim()}`);
      }
    }
    await window.op({ op: "scheme", scheme: "system" });
    run.shots.push({ stem: stem(name), what });
    save();
    return files;
  }

  async function quit(window) {
    await window.op({ op: "quit" }, { timeoutMs: 10_000 });
    kept.state = await window.context.storageState().catch(() => kept.state);
    const code = await Promise.race([window.exited, sleep(15_000).then(() => "timeout")]);
    if (code === "timeout") window.child.kill("SIGKILL");
    await window.context.close().catch(() => {});
  }

  const settle = (window, ms = 500) => {
    run.settled_ms = (run.settled_ms ?? 0) + ms;
    return window.op({ op: "wait", ms });
  };

  async function lineLook(w, look) {
    const opened = await w.op({ op: "menu_click", path: ["Magnesium", "Settings…"] });
    if (!opened.ok) await step(w, `settings for the ${look}`, { op: "click", target: "settings", by: "drive" });
    await step(w, `your line: ${look}`, { op: "click", target: look });
    await step(w, `close Settings after the ${look}`, { op: "key", key: "w", meta: true });
    await settle(w, 300);
  }

  return { run, problem, save, scratch, runtime, agent, pluginAgent, photo, launch, step, shoot, quit, settle, lineLook };
}
