import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { copyFileSync, createWriteStream, existsSync, mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";

import { scratchCourse } from "./headless-host.mjs";

const { MAGNESIUM_WINDOW: window, MAGNESIUM_TEST_BINARY: program } = process.env;
if (!window || !program) throw new Error("run sh scripts/check.sh --window, or set MAGNESIUM_WINDOW and MAGNESIUM_TEST_BINARY to ready-built parts");

const LESSON = [
  {
    when: "^/magnesium:learn",
    say: 'A line is $y = mx + b$.\n\n```visual\nvisual({ title: "Slope", draw: () => `the slope is ${6 / 2}` });\n```\n\n**Task.** What is the slope from $(0, 0)$ to $(2, 6)$?',
  },
];
const work = mkdtempSync(join(tmpdir(), "mg-window-"));
const { course, env } = scratchCourse(work, program, LESSON);
const drive = join(work, "drive");
for (const side of ["in", "out"]) mkdirSync(join(drive, side), { recursive: true });
const name = `magnesium-check-${process.pid}`;
const copy = join(work, name);
copyFileSync(window, copy);
const log = createWriteStream(join(work, "window.log"));

let asked = 0;
let child = null;
let exited = null;

async function until(what, test, limit = 20_000) {
  for (const began = Date.now(); Date.now() - began < limit; await sleep(50)) {
    const found = await test();
    if (found) return found;
  }
  throw new Error(`never happened: ${what}`);
}
async function ask(op) {
  const n = ++asked;
  const whole = join(drive, `in/${n}.json`);
  writeFileSync(`${whole}.part`, JSON.stringify(op));
  renameSync(`${whole}.part`, whole);
  const answer = join(drive, `out/${n}.json`);
  await until(`an answer to ${JSON.stringify(op)}`, () => existsSync(answer));
  const { ok, value, error } = JSON.parse(readFileSync(answer, "utf8"));
  if (!ok) throw new Error(error);
  return value;
}
const run = (js) => ask({ op: "eval", js });
const shows = (words) => until(`the window shows "${words}"`, () => run(`document.querySelector(".in-front")?.innerText.includes(${JSON.stringify(words)}) ?? false`));
const click = (name) => run(`document.querySelector('.in-front [data-drive="${name}"]').click()`);
const send = async (words) => {
  await until("the line is there", () => run(`document.querySelector('.in-front [data-drive="composer"]') !== null`));
  await run(`(document.querySelector('.in-front [data-drive="composer"]').focus(), document.execCommand("insertText", false, ${JSON.stringify(words)}))`);
  await run(`document.activeElement.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true })) || true`);
};
function open(...folder) {
  child = spawn(copy, folder, { env: { ...env, CFFIXED_USER_HOME: env.HOME, MAGNESIUM_APP_DRIVE: drive } });
  child.stdout.pipe(log, { end: false });
  child.stderr.pipe(log, { end: false });
  exited = new Promise((done) => child.on("exit", () => done(true)));
}
async function quit() {
  await ask({ op: "quit" });
  assert.ok(await Promise.race([exited, sleep(10_000, false, { ref: false })]), "the window did not quit");
  assert.equal(spawnSync("pgrep", ["-f", work]).stdout.toString(), "", "a program the window started is still running");
}

const tidy = () => {
  child?.kill("SIGKILL");
  for (const kept of ["WebKit", "Caches"]) rmSync(join(homedir(), "Library", kept, name), { recursive: true, force: true });
};

try {
  open(course);
  await shows("New session");
  await until("the window is on the screen", () => run('document.visibilityState === "visible"'));
  await click("new-session");
  await send("the slope of a line");
  await shows("What is the slope from");
  await until("the formulas are drawn", () => run(`document.querySelectorAll(".in-front .prose .formula[data-tex]").length > 0`));
  await shows("the slope is 3");
  console.log("  a lesson runs in the real window, with its formulas and its drawing");

  const menu = await ask({ op: "menu" });
  assert.deepEqual(menu.slice(1).map(({ title }) => title), ["File", "Edit", "View", "Go", "Session", "Window", "Help"]);
  await ask({ op: "menu_click", path: ["View", "Show Plan"] });
  await until("the plan opens", () => run(`document.querySelector('.app').dataset.panel === "shown"`));
  await until("the menu follows the page", async () => (await ask({ op: "menu" })).some(({ title, items }) => title === "View" && items.some((item) => item.title === "Hide Plan")));
  console.log("  the menu bar works the page, and follows it");

  await quit();
  open();
  await shows("What is the slope from");
  await send("HISTORY");
  await shows("This is turn 2 of");
  await quit();
  console.log("  the window opens again on the same lesson, and quitting leaves nothing running");
} catch (error) {
  tidy();
  console.error(`FAILED: ${error.stack}\nkept in ${work}`);
  process.exit(1);
}
tidy();
rmSync(work, { recursive: true, force: true });
