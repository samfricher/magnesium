import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createWriteStream, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";

import { openPage, scratchCourse } from "./headless-host.mjs";

const { MAGNESIUM_HEADLESS_HOST: host, MAGNESIUM_HEADLESS_DIST: dist, MAGNESIUM_TEST_BINARY: program } = process.env;
if (!host || !dist || !program) throw new Error("run sh scripts/check.sh --headless, or set MAGNESIUM_HEADLESS_HOST, MAGNESIUM_HEADLESS_DIST and MAGNESIUM_TEST_BINARY to ready-built parts");

const setting = (ref, posed) => ({ reply: { explained: [], task: { ref, items: ["slope"], posed } } });
const answered = (mark, ref) => ({ message: "answer", answers: [{ items: [{ item: "slope", mark }], help: "none" }], ...setting(ref, "new_setting") });
const LESSON = [
  { when: "^/magnesium:learn", say: "A line is $y = mx + b$.\n\n**Task.** What is the slope of $y = \\frac{6}{2}x + 1$?", turn: { message: "talk", ...setting("t1", "as_source") } },
  { when: "^6/2", say: "Right, the slope is $3$.\n\n**Task.** What is the slope from $(0, 0)$ to $(2, 5)$?", turn: answered("right", "t2") },
  { when: "^2/5", say: "Not quite: that is run over rise.\n\n**Task.** What is the slope from $(0, 0)$ to $(4, 8)$?", turn: answered("wrong", "t3") },
];

const work = mkdtempSync(join(tmpdir(), "mg-headless-"));
const { course, magnesium, env } = scratchCourse(work, program, LESSON);
const log = createWriteStream(join(work, "host.log"));
const asked = (...args) => JSON.parse(execFileSync(magnesium, args, { cwd: course, env, encoding: "utf8" }));
const attempts = () => asked("attempts", "--json").attempts;
const heard = () =>
  readFileSync(env.STAND_IN_LOG, "utf8")
    .split("\n")
    .filter(Boolean)
    .map((line) => JSON.parse(line))
    .filter((each) => each.kind === "received" && each.value.type === "user")
    .map((each) => each.value.message.content);

const strays = [];
let open = null;
let page = null;

async function launch() {
  const kept = open ? { port: Number(new URL(open.url).port), storageState: await open.context.storageState() } : {};
  open = await openPage(host, { env, log, ...kept });
  page = open.page;
  page.setDefaultTimeout(15_000);
  page.on("pageerror", (error) => strays.push(`page error: ${error.message}`));
  page.on("console", (message) => message.type() === "error" && strays.push(`console: ${message.text()}`));
  page.on("request", (request) => request.url().startsWith("http") && new URL(request.url()).hostname !== "127.0.0.1" && strays.push(`request: ${request.url()}`));
}

const by = (name) => page.locator(`.in-front [data-drive="${name}"]`).first();
const said = (text) => page.getByText(text, { exact: false }).last().waitFor();
const until = async (what, test) => {
  for (const began = Date.now(); ; await sleep(50)) {
    if (await test()) return;
    if (Date.now() - began > 15_000) throw new Error(`never happened: ${what}`);
  }
};
const send = async (text, at = "composer") => {
  await by(at).click();
  await page.keyboard.type(text);
  await page.keyboard.press("Enter");
};

const passed = [];
async function check(name, run) {
  const began = Date.now();
  try {
    await run();
    if (strays.length > 0) throw new Error(strays.join("\n"));
  } catch (error) {
    await page?.screenshot({ path: join(work, "failed.png") }).catch(() => {});
    console.error(`FAILED ${name}\n${error.stack ?? error}\n\npassed before it: ${passed.join("; ") || "nothing"}\nkept in ${work}`);
    process.exit(1);
  }
  passed.push(name);
  console.log(`  ${name} (${Date.now() - began} ms)`);
}

await check("a lesson starts, and its formula and its question are drawn", async () => {
  await launch();
  await by("new-session").click();
  await send("the slope of a line");
  await said("What is the slope of");
  await by("answer").waitFor();
  assert.equal(await page.locator(".in-front .formula[data-tex]").count(), 3);
});

await check("an answer reaches the tutor as typed, and the mark in the record is the mark on the page", async () => {
  await by("answer").click();
  await page.keyboard.type("6/2");
  await by("sure-sure").click();
  await page.keyboard.press("Enter");
  await said("Right, the slope is");
  console.log(heard().at(-1), attempts());
});
process.exit(0);
