import { createWriteStream, mkdirSync, readFileSync, renameSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { join, resolve } from "node:path";

import { drive } from "./drive.mjs";
import { clean, openPage } from "./headless-host.mjs";

const [host, root] = process.argv.slice(2).map((path) => resolve(path));
if (!host || !root || !process.env.MAGNESIUM_HEADLESS_DIST) {
  console.error("usage: MAGNESIUM_HEADLESS_DIST=<built pages> node scripts/play.mjs <mg-headless> <play folder>   (yardstick/play.py starts it)");
  process.exit(64);
}
const given = JSON.parse(readFileSync(join(root, "window.json"), "utf8"));
const log = createWriteStream(join(root, "window.log"), { flags: "a" });
const ahead = () => Number(readFileSync(given.ahead, "utf8"));
const sleep = (ms) => new Promise((done) => setTimeout(done, ms));
const kept = { port: 0, state: undefined, opened: 0 };
let open = null;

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

async function launch() {
  const driveDir = join(root, "drive", String(++kept.opened));
  mkdirSync(driveDir, { recursive: true });
  const env = { ...clean(process.env), ...given.env, MAGNESIUM_APP_DRIVE: driveDir };
  const { child, exited, url, context, page } = await openPage(host, { env, log, port: kept.port, storageState: kept.state, before: { script: shiftDates, arg: ahead() } });
  kept.port = Number(new URL(url).port);
  open = { child, exited, context, page, driveDir };
  for (const began = Date.now(); ; await sleep(200)) {
    const answer = await drive(driveDir, { op: "ready" }, { timeoutMs: 5_000 });
    if (answer.ok && answer.ready) break;
    if (Date.now() - began > 60_000) throw new Error("the window never became ready");
  }
  return drive(driveDir, { op: "wait_idle", timeout_ms: 60_000 });
}

async function close() {
  if (!open) return;
  const { child, exited, context, driveDir } = open;
  open = null;
  await drive(driveDir, { op: "quit" }, { timeoutMs: 10_000 });
  kept.state = await context.storageState().catch(() => kept.state);
  if ((await Promise.race([exited, sleep(15_000).then(() => "late")])) === "late") child.kill("SIGKILL");
  await context.close().catch(() => {});
}

const moves = {
  op: ({ op }) => drive(open.driveDir, op),
  photo: async ({ path }) => {
    await open.page.screenshot({ path });
    return { ok: true, path };
  },
  drawn: async () => ({
    ok: true,
    ...(await open.page.evaluate(() => {
      const words = (each) => (each.textContent ?? "").trim().slice(0, 120);
      const all = (what) => Array.from(document.querySelectorAll(what)).filter((each) => each.checkVisibility());
      return {
        formulas: all(".formula").length,
        undrawn: all(".formula:not([data-tex])").map(words),
        failed: all('[data-role="visual"][data-failed]').map((each) => each.dataset.failed || words(each)),
        wide: document.documentElement.scrollWidth > window.innerWidth + 1 ? [document.title || "the window"] : [],
      };
    })),
  }),
  clock: async () => {
    await open.page.evaluate((now) => (window.__ahead = now), ahead());
    return { ok: true };
  },
  close: async () => {
    await close();
    return { ok: true };
  },
  open: launch,
};

const server = createServer(async (request, response) => {
  let text = "";
  for await (const chunk of request) text += chunk;
  let answer;
  let ending = false;
  try {
    const asked = JSON.parse(text);
    ending = asked.move === "stop";
    if (ending) await close();
    answer = ending ? { ok: true } : await moves[asked.move](asked);
  } catch (error) {
    answer = { ok: false, error: String(error) };
  }
  response.end(JSON.stringify(answer));
  if (ending) setTimeout(() => process.exit(0), 100);
});

for (const signal of ["SIGINT", "SIGTERM"]) process.on(signal, () => close().finally(() => process.exit(130)));

const first = await launch().catch((error) => ({ ok: false, error: String(error) }));
server.listen(0, "127.0.0.1", () => {
  const beside = join(root, "player.json.new");
  writeFileSync(beside, JSON.stringify({ port: server.address().port, pid: process.pid, first }));
  renameSync(beside, join(root, "player.json"));
});
