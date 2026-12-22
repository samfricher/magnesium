import { spawn } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { webkit } from "playwright-core";

const VIEW = { width: 1040, height: 720 };
const hosts = new Set();
let browser = null;
process.on("exit", () => {
  for (const child of hosts) child.kill("SIGKILL");
});

export function clean(env) {
  return Object.fromEntries(Object.entries(env).filter(([key]) => !/^(CLAUDE|ANTHROPIC|MAGNESIUM_APP_)/.test(key)));
}

export function scratchEnv(work) {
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

export async function openPage(host, { env, log, port = 0, storageState, before }) {
  const child = spawn(host, ["--dist", process.env.MAGNESIUM_HEADLESS_DIST, "--port", String(port)], { env, stdio: ["ignore", "pipe", "pipe"] });
  hosts.add(child);
  child.stderr.pipe(log, { end: false });
  const exited = new Promise((done) => child.on("exit", (code) => (hosts.delete(child), done(code))));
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
