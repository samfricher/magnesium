import { execFileSync, spawn } from "node:child_process";
import { mkdirSync, realpathSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { webkit } from "playwright-core";

const ONCE_LEFT = 'read _; sleep 5; kill -9 -- "-$0"';
const VIEW = { width: 1040, height: 720 };
const hosts = new Set();
let browser = null;
process.on("exit", () => {
  for (const child of hosts) child.kill("SIGKILL");
});

export function clean(env) {
  return Object.fromEntries(Object.entries(env).filter(([key]) => !/^(CLAUDE|ANTHROPIC|MAGNESIUM_APP_)/.test(key)));
}

function scratchEnv(work) {
  const home = join(work, "home");
  const bin = join(work, "bin");
  for (const dir of [home, bin]) mkdirSync(dir, { recursive: true });
  for (const name of ["open", "xdg-open"]) writeFileSync(join(bin, name), `#!/bin/sh\nprintf '%s\\n' "$*" >> '${join(work, "opened.log")}'\n`, { mode: 0o755 });
  return {
    ...clean(process.env),
    HOME: home,
    PATH: `${bin}:${process.env.PATH}`,
    MAGNESIUM_APP_INSTALL_TO: join(work, "installed", "magnesium"),
    MAGNESIUM_HEADLESS_NOTED: join(work, "noted.log"),
  };
}

export function scratchCourse(work, program, script = []) {
  const env = scratchEnv(work);
  const [course, state, magnesium, tutor] = ["Intro-Statistics", "state", "bin/magnesium", "bin/tutor"].map((name) => join(realpathSync(work), name));
  for (const dir of [course, state]) mkdirSync(dir);
  writeFileSync(join(course, "notes.md"), "# Notes\n\nThe slope of a line is its rise over its run.\n");
  writeFileSync(magnesium, `#!/bin/sh\nHOME='${env.HOME}' exec '${program}' "$@"\n`, { mode: 0o755 });
  writeFileSync(tutor, `#!/bin/sh\nPATH='${join(realpathSync(work), "bin")}':"$PATH" exec python3 '${fileURLToPath(new URL("../crates/core/tests/stand_in_agent.py", import.meta.url))}' "$@"\n`, { mode: 0o755 });
  writeFileSync(join(work, "script.json"), JSON.stringify(script));
  execFileSync(magnesium, ["init"], { cwd: course, env, stdio: ["ignore", "ignore", "inherit"] });
  return {
    course,
    magnesium,
    env: {
      ...env,
      MAGNESIUM_APP_HOME: join(work, "window"),
      MAGNESIUM_APP_RUNTIME: magnesium,
      MAGNESIUM_APP_AGENT: tutor,
      MAGNESIUM_APP_FOLDER: course,
      STAND_IN_STATE: state,
      STAND_IN_LOG: join(work, "tutor.log"),
      STAND_IN_SCRIPT: join(work, "script.json"),
    },
  };
}

export async function play(page, answers) {
  const tell = (said) => page.evaluate((data) => window.__TAURI_INTERNALS__.events.dispatchEvent(new MessageEvent("message", { data })), JSON.stringify(said)).catch(() => {});
  await page.route("**/__headless/ask", async (route) => {
    const { id, cmd, args } = route.request().postDataJSON();
    if (!(cmd in answers)) return route.fallback();
    await route.fulfill({ body: "" });
    try {
      const value = await answers[cmd](args);
      await tell(Buffer.isBuffer(value) ? { id, bytes: value.toString("base64") } : { id, value: value ?? null });
    } catch (error) {
      await tell({ id, error: String(error) });
    }
  });
  return { tell };
}

export async function openPage(host, { env, log, port = 0, storageState, before }) {
  const child = spawn(host, ["--dist", process.env.MAGNESIUM_HEADLESS_DIST, "--port", String(port)], { env, detached: true, stdio: ["ignore", "pipe", "pipe"] });
  const guard = spawn("/bin/sh", ["-c", ONCE_LEFT, String(child.pid)], { detached: true, stdio: ["pipe", "ignore", "ignore"] });
  hosts.add(child);
  child.stderr.pipe(log, { end: false });
  const exited = new Promise((done) => child.on("exit", (code) => (hosts.delete(child), guard.stdin.end(), done(code))));
  const url = await new Promise((done, fail) => {
    let seen = "";
    child.stdout.on("data", (chunk) => {
      log.write(chunk);
      seen += chunk;
      const found = /mg-headless (http:\/\/\S+)/.exec(seen);
      if (found) done(found[1]);
    });
    child.on("exit", () => fail(new Error("the host ended before it listened")));
  });
  browser ??= await webkit.launch();
  const context = await browser.newContext({ viewport: VIEW, deviceScaleFactor: 2, storageState });
  if (before) await context.addInitScript(before.script, before.arg);
  const page = await context.newPage();
  page.on("console", (message) => log.write(`page ${message.type()}: ${message.text()}\n`));
  page.on("pageerror", (error) => log.write(`page error: ${error.message}\n`));
  page.on("crash", () => log.write("page crashed\n"));
  await page.goto(url);
  return { child, exited, url, context, page };
}
