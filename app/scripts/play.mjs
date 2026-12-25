import { createWriteStream, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { join, resolve } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";

import { clean, openPage } from "./headless-host.mjs";

const [host, root] = process.argv.slice(2).map((path) => resolve(path));
if (!host || !root || !process.env.MAGNESIUM_HEADLESS_DIST) {
  console.error("usage: MAGNESIUM_HEADLESS_DIST=<built pages> node scripts/play.mjs <mg-headless> <play folder>   (yardstick/play.py starts it)");
  process.exit(64);
}
const given = JSON.parse(readFileSync(join(root, "window.json"), "utf8"));
const log = createWriteStream(join(root, "window.log"), { flags: "a" });
const ahead = () => Number(readFileSync(given.ahead, "utf8"));
const env = { ...clean(process.env), ...given.env };

const PATIENCE = 120;
let quiet = 0;
let open = null;
let page = null;
let kept = {};
let transcript = [];
let errors = [];
let settled = true;

const shiftDates = (first) => {
  window.__ahead = first;
  const Real = Date;
  const now = () => Real.now() + window.__ahead;
  window.Date = class extends Real {
    constructor(...given) {
      if (given.length === 0) super(now());
      else super(...given);
    }
    static now() {
      return now();
    }
  };
};

let blocks = [];
const HEARD = {
  turn_started: () => {
    blocks = [];
    settled = false;
  },
  text_done: ({ text }) => blocks.push(text),
  turn_ended: ({ ok, interrupted, error }) => transcript.push({ kind: "reply", text: blocks.join("\n\n"), ok, interrupted, error }),
  marked: ({ mark }) => transcript.push({ kind: "marked", mark }),
  notice: ({ text }) => transcript.push({ kind: "notice", text }),
  settled: () => (settled = true),
  exited: () => (settled = true),
};

async function idle(limit) {
  for (const began = Date.now(); Date.now() - began < limit; await sleep(100)) if (settled && !(await page.locator('.in-front [data-drive="stop"]').count())) return { ok: true };
  return { ok: false, error: `the tutor was still busy after ${limit} ms` };
}

async function launch() {
  transcript = [];
  errors = [];
  open = await openPage(host, { env, log, ...kept, before: { script: shiftDates, arg: ahead() } });
  page = open.page;
  page.on("pageerror", ({ message }) => errors.push(message));
  await page.exposeFunction("told", (data) => {
    quiet = 0;
    const { event, payload } = JSON.parse(data);
    if (event === "agent") HEARD[payload.type]?.(payload);
  });
  await page.evaluate(() => window.__TAURI_INTERNALS__.events.addEventListener("message", ({ data }) => window.told(data)));
  await page.locator(".in-front").waitFor();
  return idle(60_000);
}

async function close() {
  if (!open) return { ok: true };
  kept = { port: Number(new URL(open.url).port), storageState: await open.context.storageState() };
  page.removeAllListeners("pageerror");
  await page.evaluate(() => void window.__TAURI_INTERNALS__.invoke("close_window"));
  if ((await Promise.race([open.exited, sleep(15_000).then(() => "late")])) === "late") open.child.kill("SIGKILL");
  await open.context.close();
  open = null;
  return { ok: true };
}

async function named({ target, by }) {
  const drive = page.locator(`[data-drive="${target}"]`);
  const places = by === "drive" ? [drive] : [drive, page.getByText(target, { exact: true }), page.getByText(target), page.getByLabel(target)];
  for (const place of places) {
    const shown = place.filter({ visible: true }).first();
    if (await shown.count()) return shown;
  }
  throw `nothing visible is named ${target}`;
}

const OPS = {
  transcript: () => ({ transcript }),
  errors: () => ({ errors }),
  text: async () => ({ text: await page.locator("body").innerText() }),
  wait: ({ ms }) => sleep(ms),
  wait_idle: ({ timeout_ms }) => idle(timeout_ms),
  click: async (op) => (await named(op)).click(),
  focus: async (op) => (await named(op)).focus(),
  type: async ({ text, replace }) => {
    if (replace) await page.keyboard.press("ControlOrMeta+A");
    await page.keyboard.type(text);
  },
  key: ({ key }) => page.keyboard.press(key),
};

const MOVES = {
  op: ({ op }) => OPS[op.op](op),
  photo: ({ path }) => page.screenshot({ path }).then(() => ({ path })),
  drawn: () =>
    page.evaluate(() => {
      const words = (each) => (each.textContent ?? "").trim().slice(0, 120);
      const all = (what) => Array.from(document.querySelectorAll(what)).filter((each) => each.checkVisibility());
      return {
        formulas: all(".formula").length,
        undrawn: all(".formula:not([data-tex])").map(words),
        failed: all('[data-role="visual"][data-failed]').map((each) => each.dataset.failed || words(each)),
        wide: document.documentElement.scrollWidth > window.innerWidth + 1 ? [document.title || "the window"] : [],
      };
    }),
  clock: () => page.evaluate((now) => void (window.__ahead = now), ahead()),
  close,
  open: launch,
  stop: () => close().then(() => void setTimeout(() => process.exit(0), 100)),
};

function leave(code) {
  rmSync(join(root, "player.json"), { force: true });
  setTimeout(() => process.exit(code), 30_000);
  return close().finally(() => process.exit(code));
}

const server = createServer(async (request, response) => {
  let text = "";
  for await (const chunk of request) text += chunk;
  const asked = JSON.parse(text);
  quiet = 0;
  const answer = await Promise.resolve()
    .then(() => MOVES[asked.move](asked))
    .then(
      (said) => ({ ok: true, ...said }),
      (error) => ({ ok: false, error: String(error) }),
    );
  quiet = 0;
  response.end(JSON.stringify(answer));
});

for (const signal of ["SIGINT", "SIGTERM"]) process.on(signal, () => leave(130));

setInterval(() => {
  quiet += 1;
  if (quiet === PATIENCE) leave(0);
}, 60_000);

const first = await launch().catch((error) => ({ ok: false, error: String(error) }));
server.listen(0, "127.0.0.1", () => {
  const beside = join(root, "player.json.new");
  writeFileSync(beside, JSON.stringify({ port: server.address().port, pid: process.pid, first }));
  renameSync(beside, join(root, "player.json"));
});
