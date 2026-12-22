import { existsSync } from "node:fs";
import { mkdir, readdir } from "node:fs/promises";
import { homedir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { chromium, webkit } from "playwright-core";
import { createServer } from "vite";

const APP = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const WIDE = { width: 1040, height: 720 };
const NARROW = { width: 720, height: 560 };
const BOTH = ["light", "dark"];
const PREFS_KEY = "mg.prefs.2";

const SMOKE = [
  ["s1-cold", "s1-cold", WIDE, BOTH, null],
  ["s2-answer", "s2-answer", WIDE, BOTH, null],
  ["narrow-lesson", "narrow-lesson", NARROW, BOTH, null],
  ["workspace", "workspace", WIDE, BOTH, null],
  ["new-session-bare", "new-session", WIDE, BOTH, "bare"],
  ["panel", "panel", WIDE, BOTH, null],
  ["panel-narrow", "panel", NARROW, BOTH, null],
  ["settings", "settings", WIDE, BOTH, null],
  ["line-stuck-narrow-bare", "line-stuck", NARROW, BOTH, "bare"],
  ["paper-long", "paper-long", NARROW, BOTH, null],
  ["symbols-bare", "symbols", WIDE, BOTH, "bare"],
  ["narrow-lesson-ruled", "narrow-lesson", NARROW, BOTH, "ruled"],
];

const ALL = [
  ["s1-cold", "s1-cold"],
  ["s1-cold-first", "s1-cold-first"],
  ["s2-start", "s2-start"],
  ["s2-answer", "s2-answer"],
  ["s3-before", "s3-before"],
  ["s3-after", "s3-after"],
  ["s4-offplan", "s4-offplan"],
  ["s4-return", "s4-return"],
  ["s5-week", "s5-week"],
  ["s5-week-next", "s5-week-next"],
  ["narrow-lesson", "narrow-lesson", NARROW],
  ["workspace", "workspace"],
  ["new-session", "new-session"],
  ["new-session-start", "new-session-start"],
  ["session-earlier", "session-earlier"],
  ["answers-only", "answers-only"],
  ["settings", "settings"],
  ["settings-keys", "settings-keys"],
  ["settings-colour", "settings-colour"],
  ["material", "material"],
  ["panel", "panel"],
  ["panel-changed", "panel-changed"],
  ["panel-narrow", "panel", NARROW],
  ["help-row", "help-row"],
  ["first-more", "first-more"],
  ["line-stuck", "line-stuck"],
  ["line-stuck-typing", "line-stuck-typing"],
  ["line-stuck-narrow", "line-stuck", NARROW],
  ["line-more", "line-more"],
  ["line-more-typing", "line-more-typing"],
  ["symbols", "symbols"],
  ["attach", "attach"],
  ["model-list", "model-list"],
  ["model-list-waiting", "model-list-waiting"],
  ["model-effort", "model-effort"],
  ["model-asking", "model-asking"],
  ["model-list-failed", "model-list-failed"],
  ["model-lesson", "model-lesson"],
  ["model-lesson-effort", "model-lesson-effort"],
  ["model-lesson-refused", "model-lesson-refused"],
  ["model-lesson-narrow", "model-lesson", NARROW],
  ["tabs", "tabs"],
  ["commands", "commands"],
  ["switch", "switch"],
  ["source", "source"],
  ["working", "working"],
  ["permission", "permission"],
  ["permission-command", "permission-command"],
  ["permission-unknown", "permission-unknown"],
  ["model-unavailable", "model-unavailable"],
  ["paper", "paper"],
  ["paper-last", "paper-last"],
  ["paper-over", "paper-over"],
  ["paper-hours", "paper-hours"],
  ["paper-days", "paper-days"],
  ["paper-long", "paper-long", NARROW],
  ["upgrade", "upgrade"],
  ["not-set-up", "not-set-up"],
  ["setup-signed-out", "setup-signed-out"],
  ["setup-no-claude", "setup-no-claude"],
  ["setup-replace", "setup-replace"],
  ["setup-replace-newer", "setup-replace-newer"],
  ["setup-too-old", "setup-too-old"],
  ["new-session-bare", "new-session", WIDE, BOTH, "bare"],
  ["help-row-bare", "help-row", WIDE, BOTH, "bare"],
  ["line-stuck-bare", "line-stuck", WIDE, BOTH, "bare"],
  ["line-stuck-typing-bare", "line-stuck-typing", WIDE, BOTH, "bare"],
  ["line-stuck-narrow-bare", "line-stuck", NARROW, BOTH, "bare"],
  ["line-more-typing-bare", "line-more-typing", WIDE, BOTH, "bare"],
  ["symbols-bare", "symbols", WIDE, BOTH, "bare"],
  ["attach-bare", "attach", WIDE, BOTH, "bare"],
  ["model-lesson-bare", "model-lesson", WIDE, BOTH, "bare"],
  ["permission-bare", "permission", WIDE, BOTH, "bare"],
  ["permission-command-bare", "permission-command", WIDE, BOTH, "bare"],
  ["permission-unknown-bare", "permission-unknown", WIDE, BOTH, "bare"],
  ["model-unavailable-bare", "model-unavailable", WIDE, BOTH, "bare"],
  ["narrow-lesson-bare", "narrow-lesson", NARROW, BOTH, "bare"],
  ["new-session-ruled", "new-session", WIDE, BOTH, "ruled"],
  ["help-row-ruled", "help-row", WIDE, BOTH, "ruled"],
  ["line-stuck-ruled", "line-stuck", WIDE, BOTH, "ruled"],
  ["line-stuck-narrow-ruled", "line-stuck", NARROW, BOTH, "ruled"],
  ["attach-ruled", "attach", WIDE, BOTH, "ruled"],
  ["narrow-lesson-ruled", "narrow-lesson", NARROW, BOTH, "ruled"],
];

const options = {
  all: false,
  only: null,
  schemes: null,
  out: null,
  workers: 4,
  engine: "webkit",
  overflow: true,
};

const args = process.argv.slice(2);
for (let i = 0; i < args.length; i++) {
  const arg = args[i];
  const next = () => {
    if (i + 1 >= args.length) {
      console.error(`webkit-check: ${arg} requires a value`);
      process.exit(64);
    }
    return args[++i];
  };
  if (arg === "--all") options.all = true;
  else if (arg === "--smoke") options.all = false;
  else if (arg === "--only") options.only = next();
  else if (arg === "--scheme") {
    const val = next();
    options.schemes = val === "both" ? BOTH : [val];
  } else if (arg === "--out") options.out = resolve(next());
  else if (arg === "--workers") options.workers = Math.max(1, Number(next()) || 6);
  else if (arg === "--engine") options.engine = next();
  else if (arg === "--no-overflow") options.overflow = false;
  else if (arg === "-h" || arg === "--help") {
    console.log("usage: node scripts/webkit-check.mjs [--smoke|--all] [--only <substr>] [--scheme light|dark|both] [--out <dir>] [--workers N] [--engine webkit|chrome]");
    process.exit(0);
  } else if (!arg.startsWith("-") && !options.only) {
    options.only = arg;
  } else {
    console.error(`webkit-check: unknown argument ${arg}`);
    process.exit(64);
  }
}

async function findCachedWebkit() {
  const roots = [
    process.env.PLAYWRIGHT_BROWSERS_PATH,
    join(homedir(), "Library", "Caches", "ms-playwright"),
    join(homedir(), ".cache", "ms-playwright"),
  ].filter(Boolean);
  for (const root of roots) {
    if (!existsSync(root)) continue;
    const entries = (await readdir(root)).filter((e) => e.startsWith("webkit-")).sort().reverse();
    for (const entry of entries) {
      for (const rel of ["pw_run.sh", "Playwright.app/Contents/MacOS/Playwright", "minibrowser-gtk/MiniBrowser"]) {
        const candidate = join(root, entry, rel);
        if (existsSync(candidate)) return candidate;
      }
    }
  }
  return null;
}

async function launchBrowser() {
  if (options.engine === "chrome") {
    return { browser: await chromium.launch({ channel: "chrome", headless: true }), engine: "chrome" };
  }
  const causes = [];
  for (const find of [() => undefined, findCachedWebkit]) {
    const executablePath = await find();
    if (executablePath === null) continue;
    try {
      const browser = await webkit.launch({ executablePath, headless: true });
      return { browser, engine: executablePath ? `webkit (${executablePath})` : "webkit" };
    } catch (error) {
      causes.push(String(error?.message ?? error).split("╔")[0].trim());
    }
  }
  console.error(
    [
      "webkit-check: WebKit could not start, so nothing was checked",
      ...causes,
      `install it: cd ${APP} && npx playwright-core install webkit`,
      "to check in Chrome instead, which is not the window's engine: --engine chrome",
    ].join("\n"),
  );
  process.exit(1);
}

const started = performance.now();
const baseList = options.all || options.only ? ALL : SMOKE;
const selected = baseList.filter(([name]) => !options.only || name.includes(options.only));
const jobs = [];
for (const entry of selected) {
  const [name, address, viewport = WIDE, defaultSchemes = BOTH, look = null] = entry;
  for (const scheme of options.schemes ?? defaultSchemes) {
    jobs.push({ name, address, viewport, scheme, look });
  }
}

if (!["webkit", "chrome"].includes(options.engine)) {
  console.error(`webkit-check: no engine is named ${options.engine}`);
  process.exit(64);
}

if (jobs.length === 0) {
  console.error(`webkit-check: no states matched ${options.only ?? ""}`);
  process.exit(64);
}

if (options.out) await mkdir(options.out, { recursive: true });

const { browser, engine } = await launchBrowser();
const server = await createServer({
  root: APP,
  server: { host: "127.0.0.1", port: 0, strictPort: false },
  logLevel: "error",
});
await server.listen();
const baseUrl = server.resolvedUrls.local[0];

const problems = [];
let completed = 0;
let cursor = 0;

const CONTROLS = [
  "a[href], button, input:not([type=hidden]), textarea, select, summary, math-field, [contenteditable]:not([contenteditable=false])",
  ...["button", "link", "checkbox", "radio", "switch", "tab", "option", "menuitem", "slider", "textbox", "combobox"].map((role) => `[role=${role}]`),
].join(", ");

function cutControls(controls) {
  const size = { left: window.innerWidth, right: window.innerWidth, top: window.innerHeight, bottom: window.innerHeight };
  const holder = (element, style) => (style.position === "fixed" ? null : style.position === "absolute" ? element.offsetParent : element.parentElement);
  const past = (box) => ({ left: -box.left, right: box.right - size.right, top: -box.top, bottom: box.bottom - size.bottom });
  const scrolls = (overflow) => overflow === "auto" || overflow === "scroll";
  const found = [];
  for (const control of document.querySelectorAll(controls)) {
    if (control.closest("[inert]") || !control.checkVisibility({ checkOpacity: true, checkVisibilityCSS: true, contentVisibilityAuto: true })) continue;
    const box = control.getBoundingClientRect();
    const shown = { left: box.left, right: box.right, top: box.top, bottom: box.bottom };
    const cut = past(box);
    const reach = (element, start, end, at, whole, part) => {
      cut[start] -= element[at];
      cut[end] -= element[whole] - element[part] - element[at];
    };
    let seen = true;
    let style = getComputedStyle(control);
    let up = holder(control, style);
    for (; up && up !== document.body; up = holder(up, style)) {
      style = getComputedStyle(up);
      const edge = up.getBoundingClientRect();
      const beyond = past(edge);
      for (const [overflow, start, end, ...scroll] of [
        [style.overflowX, "left", "right", "scrollLeft", "scrollWidth", "clientWidth"],
        [style.overflowY, "top", "bottom", "scrollTop", "scrollHeight", "clientHeight"],
      ]) {
        if (overflow === "visible") continue;
        if (edge[end] - edge[start] <= 1) seen = false;
        if (scrolls(overflow)) reach(up, start, end, ...scroll);
        else {
          if (beyond[start] < 0) shown[start] = Math.max(shown[start], edge[start]);
          if (beyond[end] < 0) shown[end] = Math.min(shown[end], edge[end]);
        }
      }
    }
    if (!seen || shown.right - shown.left <= 1 || shown.bottom - shown.top <= 1) continue;
    if (up) {
      const html = getComputedStyle(document.documentElement);
      const page = html.overflowX === "visible" && html.overflowY === "visible" ? getComputedStyle(up) : html;
      if (page.overflowX === "visible" || scrolls(page.overflowX)) reach(document.scrollingElement, "left", "right", "scrollLeft", "scrollWidth", "clientWidth");
      if (page.overflowY === "visible" || scrolls(page.overflowY)) reach(document.scrollingElement, "top", "bottom", "scrollTop", "scrollHeight", "clientHeight");
    }
    const tag = control.tagName.toLowerCase();
    const words = (control.getAttribute("aria-label") || control.innerText || control.title || "").replace(/\s+/g, " ").trim().slice(0, 60);
    const drive = control.getAttribute("data-drive");
    const name = [tag, drive && `[data-drive=${drive}]`, words && ` "${words}"`].filter(Boolean).join("");
    for (const edge of ["left", "right", "top", "bottom"]) {
      if (cut[edge] < 1 || cut[edge] > size[edge]) continue;
      const long = edge === "left" || edge === "right" ? box.width : box.height;
      found.push(`the window's ${edge} edge cuts ${Math.round(Math.min(cut[edge], long))} of ${Math.round(long)}px off ${name}`);
    }
  }
  return found;
}

async function runOne(job) {
  const context = await browser.newContext({
    viewport: job.viewport,
    deviceScaleFactor: 2,
    colorScheme: job.scheme,
  });
  const page = await context.newPage();
  if (job.look) {
    await page.addInitScript(([key, line]) => window.localStorage.setItem(key, JSON.stringify({ line })), [PREFS_KEY, job.look]);
  }
  const tag = `${job.name} (${job.scheme})`;
  page.on("pageerror", (error) => problems.push(`${tag}: pageerror: ${error.message}`));
  page.on("console", (message) => {
    if (message.type() === "error") problems.push(`${tag}: console.error: ${message.text()}`);
  });
  try {
    await page.goto(`${baseUrl}#${job.address}`, { waitUntil: "domcontentloaded", timeout: 15_000 });
    await page.waitForSelector("html[data-shot=ready]", { timeout: 12_000 });
    const audit = await page.evaluate(async (checkOverflow) => {
      await document.fonts.ready;
      await new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
      const mgErrors = Array.isArray(window.__mgErrors) ? [...window.__mgErrors] : [];
      const field = document.documentElement.dataset.field ?? null;
      const overflowPx = checkOverflow ? Math.round(document.documentElement.scrollWidth - window.innerWidth) : 0;
      const brokenImgs = Array.from(document.querySelectorAll("img[src]"))
        .filter((img) => img.complete && img.naturalWidth === 0)
        .map((img) => img.getAttribute("src") ?? "img");
      return { mgErrors, field, overflowPx, brokenImgs };
    }, options.overflow);
    if (job.look && audit.field !== job.look) {
      problems.push(`${tag}: expected line=${job.look}, got ${audit.field}`);
    }
    for (const err of audit.mgErrors) problems.push(`${tag}: ${err}`);
    for (const cut of await page.evaluate(cutControls, CONTROLS)) problems.push(`${tag}: ${cut}`);
    for (const src of audit.brokenImgs) problems.push(`${tag}: broken image ${src}`);
    if (options.overflow && audit.overflowPx > 2) {
      problems.push(`${tag}: horizontal overflow ${audit.overflowPx}px at ${job.viewport.width}x${job.viewport.height}`);
    }
    if (options.out) {
      await page.screenshot({ path: join(options.out, `${job.name}-${job.scheme}.png`) });
    }
  } catch (error) {
    problems.push(`${tag}: ${error instanceof Error ? error.message : String(error)}`);
  } finally {
    await context.close();
    completed += 1;
  }
}

const workerCount = Math.min(options.workers, jobs.length);
await Promise.all(
  Array.from({ length: workerCount }, async () => {
    for (;;) {
      const idx = cursor++;
      if (idx >= jobs.length) break;
      await runOne(jobs[idx]);
    }
  }),
);

await browser.close();
await server.close();

const elapsed = ((performance.now() - started) / 1000).toFixed(2);
if (problems.length > 0) {
  console.error(`webkit-check (${engine}): ${problems.length} problem(s) across ${completed} views in ${elapsed}s:\n` + problems.join("\n"));
  process.exit(1);
}
console.log(`webkit-check (${engine}): ${completed} views passed in ${elapsed}s${options.out ? ` -> ${options.out}` : ""}`);
