import { mkdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";
import { webkit } from "playwright-core";
import { createServer } from "vite";

import { play } from "./headless-host.mjs";
import { sceneOf, SMOKE, VIEWS } from "./scenes.mjs";

const USAGE = `usage: node scripts/webkit-check.mjs [--smoke | --all] [--only <part of a name>] [--scheme light|dark] [--out <folder for pictures>] [--workers <n>]
       opens the pages in WebKit with no window, each in a known state, and says what is broken, too wide or cut off`;
const { values: given } = parseArgs({
  options: {
    smoke: { type: "boolean" },
    all: { type: "boolean" },
    only: { type: "string" },
    scheme: { type: "string" },
    out: { type: "string" },
    workers: { type: "string", default: "4" },
    help: { type: "boolean", short: "h" },
  },
});
if (given.help) {
  console.log(USAGE);
  process.exit(0);
}

const chosen = VIEWS.filter(({ name }) => (given.only ? name.includes(given.only) : given.all || SMOKE.includes(name)));
const jobs = chosen.flatMap((view) => (given.scheme ? [given.scheme] : ["light", "dark"]).map((scheme) => ({ ...view, scheme })));
if (jobs.length === 0) {
  console.error(`webkit-check: no view is named ${given.only}\n${USAGE}`);
  process.exit(64);
}
if (given.out) mkdirSync(given.out, { recursive: true });

const began = Date.now();
const shim = readFileSync(new URL("../crates/headless/src/shim.js", import.meta.url), "utf8");
const SILENT = 'window.EventSource = class extends EventTarget { constructor() { super(); queueMicrotask(() => this.dispatchEvent(new Event("open"))); } };';
const server = await createServer({ root: fileURLToPath(new URL("..", import.meta.url)), server: { port: 0, strictPort: false }, logLevel: "error" });
await server.listen();
const [address] = server.resolvedUrls.local;
const browser = await webkit.launch();

const CONTROLS =
  "a[href], button, input:not([type=hidden]), textarea, select, summary, math-field, [contenteditable]:not([contenteditable=false]), [role=link], [role=checkbox], [role=radio], [role=switch], [role=option], [role=menuitem], [role=slider], [role=textbox]";

function layoutFaults(controls) {
  const faults = [];
  const wide = document.documentElement.scrollWidth - window.innerWidth;
  if (wide > 2) faults.push(`the page is ${wide}px too wide`);
  for (const image of document.querySelectorAll("img[src]")) if (image.complete && image.naturalWidth === 0) faults.push(`broken image ${image.src}`);
  for (const control of document.querySelectorAll(controls)) {
    if (control.closest("[inert]") || !control.checkVisibility({ checkOpacity: true, checkVisibilityCSS: true, contentVisibilityAuto: true })) continue;
    const clips = [];
    for (let up = control.parentElement; up; up = up.parentElement) {
      const { overflowX, overflowY } = getComputedStyle(up);
      const held = { ...(/hidden|clip/.test(overflowX) && { left: up.scrollLeft }), ...(/hidden|clip/.test(overflowY) && { top: up.scrollTop }) };
      if (Object.keys(held).length > 0) clips.push({ up, held });
    }
    control.scrollIntoView({ block: "nearest", inline: "nearest", behavior: "instant" });
    for (const { up, held } of clips) up.scrollTo({ ...held, behavior: "instant" });
    const box = control.getBoundingClientRect();
    if ([box, ...clips.map(({ up }) => up.getBoundingClientRect())].some(({ width, height }) => width <= 1 || height <= 1)) continue;
    const cut = { left: -box.left, right: box.right - window.innerWidth, top: -box.top, bottom: box.bottom - window.innerHeight };
    const words = control.getAttribute("aria-label") || control.innerText || control.title;
    for (const [edge, by] of Object.entries(cut))
      if (by >= 1 && box.width <= window.innerWidth && box.height <= window.innerHeight) faults.push(`the window's ${edge} edge cuts ${Math.round(by)}px off ${control.dataset.drive ?? control.tagName} "${words}"`);
  }
  return faults;
}

const problems = [];
async function look({ name, scene, size, prefs, scheme }) {
  const say = (problem) => problems.push(`${name} (${scheme}): ${problem}`);
  const context = await browser.newContext({ viewport: size, deviceScaleFactor: 2, colorScheme: scheme });
  const page = await context.newPage();
  page.setDefaultTimeout(10_000);
  page.on("pageerror", ({ message }) => say(message));
  page.on("console", (message) => message.type() === "error" && say(message.text()));
  await page.addInitScript(`${SILENT}\n${shim}`);
  if (prefs) await page.addInitScript((prefs) => localStorage.setItem("mg.prefs.2", JSON.stringify(prefs)), prefs);
  const { steps, answers } = sceneOf(scene);
  const { tell } = await play(page, new Proxy(answers, { has: () => true, get: (known, cmd) => known[cmd] ?? (() => null) }));
  const click = (what) => page.locator(`.in-front ${what}, .layer ${what}`).last().evaluate((control) => control.click());
  const type = async (words) => {
    await page.locator('.in-front [data-drive="composer"]').focus();
    await page.keyboard.type(words);
  };
  const send = async (words) => {
    const sent = page.waitForRequest((request) => /"cmd":"send/.test(request.postData()));
    await type(words);
    await page.keyboard.press("Enter");
    await sent;
  };
  const settled = () =>
    page.evaluate(async () => {
      const moving = () => document.getAnimations().filter((each) => each.playState === "running" && each.effect.getTiming().iterations !== Infinity);
      const until = performance.now() + 2000;
      while (moving().length > 0 && performance.now() < until) await Promise.race([Promise.allSettled(moving().map((each) => each.finished)), new Promise((done) => setTimeout(done, 100))]);
    });
  const photograph = () => given.out && page.screenshot({ path: join(given.out, `${name}-${scheme}.png`) });
  try {
    await page.goto(address);
    await page.locator(".in-front").waitFor();
    for (const step of steps) {
      await settled();
      await step({ page, answers, tell, say: (payload) => tell({ event: "agent", payload }), click, type, send });
    }
    await page.waitForTimeout(700);
    await page.evaluate(() => document.fonts.ready);
    await photograph();
    (await page.evaluate(layoutFaults, CONTROLS)).forEach(say);
  } catch (error) {
    say(error.message);
    await photograph();
  }
  await context.close();
}

const waiting = [...jobs];
await Promise.all(
  Array.from({ length: Number(given.workers) }, async () => {
    while (waiting.length > 0) await look(waiting.shift());
  }),
);
await browser.close();
await server.close();
const took = `${jobs.length} views in ${((Date.now() - began) / 1000).toFixed(1)} s`;
if (problems.length > 0) {
  console.error(`webkit-check: ${problems.length} problem(s), ${took}\n${problems.join("\n")}`);
  process.exit(1);
}
console.log(`webkit-check: ${took}, no problem`);
