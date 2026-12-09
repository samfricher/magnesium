import { execFileSync, spawn } from "node:child_process";
import { cpSync, existsSync, mkdirSync, openSync, readdirSync, readFileSync, realpathSync, rmSync, statSync, writeFileSync } from "node:fs";
import { basename, join, resolve } from "node:path";
import { gzipSync } from "node:zlib";

import { drive } from "./drive.mjs";
import { APP, openRun, ownCopy, sleep } from "./window.mjs";

const LONG_TITLE = "Standard errors, the long lesson";
const SHORT_TITLE = "Sampling, a short lesson";
const SPACE = "Intro Statistics";

const PAGE = {
  homeDrawn: { drive: `workspace-${SPACE}` },
  openSpace: { click: `workspace-${SPACE}`, by: "drive" },
  spaceDrawn: { text: "Earlier lesson 1" },
  openLong: { click: LONG_TITLE },
  openShort: { click: SHORT_TITLE },
  longDrawn: { text: "Passage 150 ends here" },
  shortDrawn: { text: "Short lesson ends here" },
  closeTab: { key: "w", meta: true },
  backHome: [{ click: "home", by: "drive" }, { menu: ["View", "Home"] }],
  tab: (n) => ({ click: `tab-${n}`, by: "drive" }),
  planToggle: [{ click: "plan-toggle", by: "drive" }, { menu: ["View", "Show Plan"] }],
  planDrawn: { selector: "[aria-label='The plan'], [data-role='plan-panel']" },
  settingsOpen: [{ menu: ["Magnesium", "Settings…"] }, { click: "settings", by: "drive" }],
  settingsDrawn: { text: "Your own words" },
  lessonLine: { target: "composer", by: "drive" },
  send: { key: "Enter", alt: true },
};

const STREAM_WORD = "BENCHSTREAM";
const STREAM_PIECE_S = 0.015;

const args = process.argv.slice(2);
const flag = (name, fallback) => {
  const at = args.indexOf(name);
  return at === -1 ? fallback : args[at + 1];
};
const [binaryArg, outArg] = args.filter((arg, at) => !arg.startsWith("--") && !(at > 0 && args[at - 1].startsWith("--")));
if (!binaryArg || !outArg) {
  console.error("usage: node scripts/bench.mjs <window-binary> <out-dir> [--runs N] [--repeats N] [--only bundle,cold,resume,navigate,session,stream,behind,memory] [--app <app dir>]");
  process.exit(64);
}
const binary = resolve(binaryArg);
if (!existsSync(binary)) {
  console.error(`bench: no window program at ${binary}`);
  process.exit(66);
}
const out = resolve(outArg);
const RUNS = Number(flag("--runs", 5));
const REPEATS = Number(flag("--repeats", 10));
const ONLY = flag("--only", null)?.split(",") ?? null;
const APPDIR = resolve(flag("--app", APP));
const wanted = (phase) => !ONLY || ONLY.includes(phase);
mkdirSync(join(out, "logs"), { recursive: true });

const result = { binary, app: APPDIR, started: new Date().toISOString(), runs: RUNS, repeats: REPEATS, host: hostFacts(), metrics: [], raw: {}, notes: [] };
const save = () => writeFileSync(join(out, "bench.json"), JSON.stringify(result, null, 2));
const say = (line) => console.error(`bench: ${line}`);

function hostFacts() {
  const run = (cmd, a) => {
    try {
      return execFileSync(cmd, a, { encoding: "utf8" }).trim();
    } catch {
      return null;
    }
  };
  return { model: run("sysctl", ["-n", "hw.model"]), os: run("sw_vers", ["-productVersion"]), commit: run("git", ["-C", APPDIR, "rev-parse", "--short", "HEAD"]) };
}

function stats(values) {
  const list = values.filter((v) => typeof v === "number" && Number.isFinite(v)).sort((a, b) => a - b);
  if (list.length === 0) return { n: 0, median: null, p95: null, max: null };
  const at = (p) => list[Math.min(list.length - 1, Math.max(0, Math.ceil((p / 100) * list.length) - 1))];
  const median = list.length % 2 ? list[(list.length - 1) / 2] : (list[list.length / 2 - 1] + list[list.length / 2]) / 2;
  return { n: list.length, median: round(median), p95: round(at(95)), p99: round(at(99)), max: round(list[list.length - 1]) };
}
const round = (n) => (n === null || n === undefined ? n : Math.round(n * 10) / 10);

function metric(group, name, values, unit, how) {
  const s = stats(values);
  result.metrics.push({ group, name, unit, how, ...s, values: values.map(round) });
  save();
  return s;
}
function single(group, name, value, unit, how) {
  result.metrics.push({ group, name, unit, how, n: value === null || value === undefined ? 0 : 1, median: round(value), p95: null, max: null, values: [round(value)] });
  save();
}

const LATE_120 = 1.5 * (1000 / 120);
const LATE_60 = 1.5 * (1000 / 60);

function frameStats(gaps) {
  const list = (gaps ?? []).filter((g) => Number.isFinite(g));
  return {
    frames: list.length,
    ...stats(list),
    over_8_3: list.filter((g) => g > LATE_120).length,
    over_16_7: list.filter((g) => g > LATE_60).length,
    over_50: list.filter((g) => g > 50).length,
  };
}

function workStats(work) {
  const list = (work ?? []).filter((w) => Number.isFinite(w));
  if (list.length === 0) return null;
  const sorted = [...list].sort((a, b) => a - b);
  const at = (p) => sorted[Math.min(sorted.length - 1, Math.floor((p / 100) * sorted.length))];
  return { frames: list.length, median: round(at(50)), p95: round(at(95)), p99: round(at(99)), max: round(sorted[sorted.length - 1]), over_5: list.filter((w) => w > 5).length, over_8_3: list.filter((w) => w > 8.33).length };
}

function workRows(g, w, how) {
  if (!w) return;
  single(g, "main-thread work per frame: median", w.median, "ms", how);
  single(g, "main-thread work per frame: p99", w.p99, "ms", how);
  single(g, "main-thread work per frame: max", w.max, "ms", how);
  single(g, "frames with over 5 ms of work", w.over_5, `of ${w.frames}`, how);
}

const WORK_HOW = "from each frame's rAF timestamp to two message hops after it: rAF callbacks, scroll events, style, layout, paint, and any task posted during the frame (React's render of streamed words)";

const fnv = (text) => {
  let hash = 0xcbf29ce484222325n;
  for (const byte of Buffer.from(text, "utf8")) {
    hash ^= BigInt(byte);
    hash = (hash * 0x100000001b3n) & 0xffffffffffffffffn;
  }
  return hash.toString(16).padStart(16, "0");
};
const transcriptName = (folder) => `${basename(folder).replace(/[^A-Za-z0-9_-]/g, "").slice(0, 32)}-${fnv(folder)}.jsonl`;

const part = (n, k) =>
  `**Step ${n}.${k}.** The standard error of a mean of $n$ values is $s / \\sqrt{n}$, so with $s = ${n}$ and $n = ${16 * k}$ it is $${n} / ${4 * k}$.\n\n- The sample mean $\\bar{x}$ estimates $\\mu$.\n- Its spread shrinks as $1 / \\sqrt{n}$.\n\n$$\\bar{x} \\pm t_{n-1} \\cdot \\frac{s}{\\sqrt{n}}$$`;
const passage = (n) => `${[1, 2, 3, 4].map((k) => part(n, k)).join("\n\n")}\n\nPassage ${n} ends here.`;

const open = new Set();
process.on("exit", () => {
  for (const w of open) w.child.kill("SIGKILL");
});
let run;
let course;
let launches = 0;
let program;

function seedHome(dir) {
  rmSync(dir, { recursive: true, force: true });
  mkdirSync(join(dir, "transcripts"), { recursive: true });
  const base = JSON.parse(readFileSync(join(run.scratch, "window", "state.json"), "utf8"));
  const now = Date.now();
  const sessions = [];
  const turns = [];
  const add = (id, title, count, lastMs, reply) => {
    for (let n = 0; n < count; n++) {
      turns.push({ session: id, ms: lastMs - (count - 1 - n) * 60_000, learner: `Question ${n + 1}`, tutor: reply(n, count), interrupted: false });
    }
    sessions.push([id, { title, opened_ms: lastMs }]);
  };
  for (let k = 4; k >= 1; k--) add(`bench-old-${k}`, `Earlier lesson ${k}`, 6, now - k * 86_400_000, (n) => passage(n + 1).replace(/Passage (\d+) ends here\./, `Earlier passage $1 ends here.`));
  add("bench-short", SHORT_TITLE, 4, now - 2 * 3_600_000, (n, count) => `${part(n + 1, 1)}\n\n${n === count - 1 ? "Short lesson ends here." : `Short passage ${n + 1}.`}`);
  add("bench-long", LONG_TITLE, 150, now - 10 * 60_000, (n) => passage(n + 1));
  turns.sort((a, b) => a.ms - b.ms);
  writeFileSync(join(dir, "transcripts", transcriptName(course)), turns.map((t) => JSON.stringify(t)).join("\n") + "\n");
  base.folders = { [course]: { sessions: Object.fromEntries(sessions) } };
  delete base.window;
  writeFileSync(join(dir, "state.json"), JSON.stringify(base, null, 2));
  return dir;
}

function pidsOf(suffix) {
  try {
    return execFileSync("ps", ["-axo", "pid=,comm="], { encoding: "utf8", timeout: 10_000 })
      .split("\n")
      .map((line) => line.trim().match(/^(\d+)\s+(.*)$/))
      .filter((m) => m && m[2].endsWith(suffix))
      .map((m) => Number(m[1]));
  } catch {
    return [];
  }
}

async function start(name, home, { perf = false, pre = [], env = {}, agentPath } = {}) {
  launches += 1;
  const driveDir = join(run.scratch, "drive", `${name}-${launches}`);
  mkdirSync(join(driveDir, "in"), { recursive: true });
  mkdirSync(join(driveDir, "out"), { recursive: true });
  pre.forEach((op, at) => writeFileSync(join(driveDir, "in", `${at + 1}.json`), JSON.stringify(op)));
  const perfFile = perf ? join(driveDir, "perf.json") : null;
  const childEnv = { ...process.env, MAGNESIUM_APP_HOME: home, MAGNESIUM_APP_RUNTIME: run.runtime, MAGNESIUM_APP_DRIVE: driveDir, MAGNESIUM_APP_AGENT: agentPath ?? run.agent, ...env };
  if (perfFile) childEnv.MAGNESIUM_APP_PERF = perfFile;
  for (const key of Object.keys(childEnv)) if (/^(CLAUDE|ANTHROPIC)/.test(key) || key === "MAGNESIUM_APP_SELFTEST" || key === "MAGNESIUM_APP_FOLDER") delete childEnv[key];
  const webBefore = new Set(pidsOf("com.apple.WebKit.WebContent"));
  const logFile = join(out, "logs", `${name}-${launches}.log`);
  const log = openSync(logFile, "w");
  const spawnAt = Date.now();
  const child = spawn(program, [], { env: childEnv, stdio: ["ignore", log, log] });
  const exited = new Promise((done) => child.on("exit", (code) => done(code)));
  const w = { name, child, exited, driveDir, perfFile, logFile, spawnAt, webBefore, op: (op, options) => drive(driveDir, op, options) };
  open.add(w);
  exited.then(() => open.delete(w));
  for (;;) {
    const answer = await w.op({ op: "ready" }, { timeoutMs: 5_000 });
    if (answer.ok && answer.ready) break;
    if (Date.now() - spawnAt > 60_000) throw new Error(`${name}: the window never called ready()`);
    await sleep(100);
  }
  w.readyAt = Date.now();
  return w;
}

async function quit(w) {
  await w.op({ op: "quit" }, { timeoutMs: 10_000 });
  const code = await Promise.race([w.exited, sleep(15_000).then(() => "timeout")]);
  if (code === "timeout") w.child.kill("SIGKILL");
}

async function must(w, label, op) {
  const answer = await w.op(op);
  if (!answer.ok) throw new Error(`${label}: ${answer.error ?? JSON.stringify(answer).slice(0, 300)}`);
  return answer;
}

async function settle(w, quietMs = 800) {
  await w.op({ op: "wait_idle", timeout_ms: 30_000, quiet_ms: quietMs });
}

async function transition(w, label, actions, until, more = {}) {
  let last = null;
  for (const action of [actions].flat()) {
    last = await w.op({ op: "transition", action, until, ms: 15_000, quiet_ms: 300, ...more });
    if (last.ok || !/nothing visible is named|no item called|the window has no menu|name a click/.test(String(last.error))) break;
  }
  if (!last.ok) throw new Error(`${label}: ${last.error}`);
  return last;
}

function startupNotes(logFile) {
  const notes = {};
  for (const line of readFileSync(logFile, "utf8").split("\n")) {
    const m = line.match(/^\[startup\] (.+): (\d+) ms$/);
    if (m && !(m[1] in notes)) notes[m[1]] = Number(m[2]);
  }
  return notes;
}

function readJson(path) {
  try {
    return JSON.parse(readFileSync(path, "utf8"));
  } catch {
    return null;
  }
}

const bootOf = (w) => must(w, "boot_take", { op: "boot_take" });

async function cold() {
  say(`cold launch, ${RUNS} runs after one launch that is not counted`);
  const first = await start("cold-warmup", seedHome(join(run.scratch, "home-cold-warmup")), { pre: [{ op: "boot_watch", until: PAGE.homeDrawn, ms: 20_000, quiet_ms: 500 }] });
  const firstBoot = await bootOf(first);
  result.raw.cold_warmup = { spawn_to_main_ms: firstBoot.started_ms - first.spawnAt, home_drawn_ms: firstBoot.drawn_at === null ? null : firstBoot.drawn_at - firstBoot.started_ms };
  result.notes.push(`Cold launch: the first launch of a freshly copied binary is not counted; it took ${result.raw.cold_warmup.spawn_to_main_ms} ms from spawn to main() and ${round(result.raw.cold_warmup.home_drawn_ms)} ms from main() to Home content.`);
  await quit(first);
  const raw = [];
  for (let i = 0; i < RUNS; i++) {
    const home = seedHome(join(run.scratch, `home-cold-${i}`));
    const w = await start("cold", home, { perf: true, pre: [{ op: "boot_watch", until: PAGE.homeDrawn, ms: 20_000, quiet_ms: 500 }] });
    const boot = await must(w, "boot_take", { op: "boot_take" });
    const ipc = await w.op({ op: "ipc" });
    await sleep(300);
    const perf = readJson(w.perfFile) ?? {};
    const notes = startupNotes(w.logFile);
    const started = boot.started_ms;
    const shown = (ipc.calls ?? []).find((c) => c.cmd === "show_window");
    raw.push({
      spawn_to_main_ms: started - w.spawnAt,
      ready_startup_ms: perf.startup_ms ?? null,
      ready_called_ms: perf.ready_ms ?? null,
      marks: perf.marks ?? {},
      rust: notes,
      home_drawn_ms: boot.drawn_at === null ? null : boot.drawn_at - started,
      home_quiet_ms: boot.quiet_at === null ? null : boot.quiet_at - started,
      watch_from_ms: boot.watch_from - started,
      frames_before_drawn: boot.frames_before_drawn,
      blank_frames: boot.blank_frames,
      shown_ms: shown ? shown.start - started : null,
      shown_before_drawn: shown && boot.drawn_at !== null ? shown.start < boot.drawn_at - 1 : null,
      boot_gaps: frameStats(boot.gaps),
      ipc_calls: (ipc.calls ?? []).filter((c) => c.start <= (boot.drawn_at ?? Infinity)),
    });
    await quit(w);
    say(`cold ${i + 1}: home drawn ${round(raw[i].home_drawn_ms)} ms after main, ready ${raw[i].ready_startup_ms} ms`);
  }
  result.raw.cold = raw;
  const g = "Cold launch";
  const how = "fresh window home per run, page starts on Home; times from the Rust main() start (harness started_ms)";
  metric(g, "process spawn → Rust main()", raw.map((r) => r.spawn_to_main_ms), "ms", "node Date.now() at spawn vs harness_config started_ms");
  for (const note of ["setup start", "setup done", "page load started", "page load finished"]) metric(g, `main → ${note} (Rust)`, raw.map((r) => r.rust[note]), "ms", "stderr [startup] notes, MAGNESIUM_APP_PERF on");
  for (const mark of ["html asked", "html fetched", "html parsed", "script", "page", "core", "first-calls", "home", "home-shown"]) metric(g, `main → mark ${mark}`, raw.map((r) => r.marks[mark]), "ms", "harness mark() relative to started_ms");
  metric(g, "main → Home content in a frame", raw.map((r) => r.home_drawn_ms), "ms", `boot_watch op queued before launch: first rAF where ${JSON.stringify(PAGE.homeDrawn)} is visible and in view, then the paint after it`);
  metric(g, "main → ready() + paint (startup_ms)", raw.map((r) => r.ready_startup_ms), "ms", "harness perf startup_ms");
  metric(g, "main → show_window (window made opaque)", raw.map((r) => r.shown_ms), "ms", "ipc log start of show_window");
  metric(g, "spawn → Home content in a frame", raw.map((r) => (r.home_drawn_ms === null ? null : r.home_drawn_ms + r.spawn_to_main_ms)), "ms", "spawn → main plus main → Home content");
  metric(g, "main → DOM quiet on Home", raw.map((r) => r.home_quiet_ms), "ms", "last mutation before 500 ms without one (the harness's own first-input measurement can land in it)");
  metric(g, "frames before Home content", raw.map((r) => r.frames_before_drawn), "frames", "rAF frames seen by boot_watch before the content held");
  metric(g, "blank frames before Home content", raw.map((r) => r.blank_frames), "frames", "frames whose #root had no element or no text");
  metric(g, "IPC calls before Home content", raw.map((r) => r.ipc_calls.length), "calls", "ipc log entries started before Home content was drawn");
  result.notes.push(`Cold launch: window shown before Home content in ${raw.filter((r) => r.shown_before_drawn).length} of ${raw.length} runs (the window stays transparent until show_window).`);
}

async function primeResume() {
  const home = seedHome(join(run.scratch, "home-resume"));
  const w = await start("resume-prime", home);
  await settle(w);
  await transition(w, "prime: Home → space", PAGE.openSpace, PAGE.spaceDrawn);
  await transition(w, "prime: space → long lesson", PAGE.openLong, PAGE.longDrawn);
  await settle(w);
  await quit(w);
  const saved = readJson(join(home, "state.json"))?.window;
  if (!saved || !JSON.stringify(saved).includes("bench-long")) throw new Error(`resume: the window saved no tab for the long lesson: ${JSON.stringify(saved)?.slice(0, 300)}`);
  return home;
}

async function resume() {
  say(`warm resume, ${RUNS} runs`);
  const home = await primeResume();
  const raw = [];
  for (let i = 0; i < RUNS; i++) {
    const w = await start("resume", home, { perf: true, pre: [{ op: "boot_watch", until: PAGE.longDrawn, ms: 30_000, quiet_ms: 500 }] });
    const boot = await must(w, "boot_take", { op: "boot_take" });
    const ipc = await w.op({ op: "ipc" });
    await sleep(300);
    const perf = readJson(w.perfFile) ?? {};
    const started = boot.started_ms;
    raw.push({
      spawn_to_main_ms: started - w.spawnAt,
      ready_startup_ms: perf.startup_ms ?? null,
      marks: perf.marks ?? {},
      lesson_drawn_ms: boot.drawn_at === null ? null : boot.drawn_at - started,
      lesson_quiet_ms: boot.quiet_at === null ? null : boot.quiet_at - started,
      frames_before_drawn: boot.frames_before_drawn,
      blank_frames: boot.blank_frames,
      boot_gaps: frameStats(boot.gaps),
      ipc_calls: (ipc.calls ?? []).filter((c) => c.start <= (boot.drawn_at ?? Infinity)),
      rust: startupNotes(w.logFile),
    });
    await quit(w);
    say(`resume ${i + 1}: lesson drawn ${round(raw[i].lesson_drawn_ms)} ms after main`);
  }
  result.raw.resume = raw;
  const g = "Warm resume (long lesson in front)";
  metric(g, "main → window shown (Rust)", raw.map((r) => r.rust["window shown, saved image"] ?? r.rust["window shown, page drawn"] ?? r.rust["window shown, page late"] ?? null), "ms", "stderr [startup] notes: the window is made visible, with the image of the window kept at the last quit if one was kept and still fits, otherwise once the page is drawn");
  metric(g, "launches shown first with the kept image", raw.map((r) => ("window shown, saved image" in r.rust ? 1 : 0)), "of 1", "1 when the window was shown with the image kept at the last quit");
  metric(g, "main → long lesson's last reply in a frame", raw.map((r) => r.lesson_drawn_ms), "ms", `saved window state with the 150-reply lesson in front; boot_watch until ${JSON.stringify(PAGE.longDrawn)} visible and in view`);
  metric(g, "spawn → long lesson's last reply in a frame", raw.map((r) => (r.lesson_drawn_ms === null ? null : r.lesson_drawn_ms + r.spawn_to_main_ms)), "ms", "plus spawn → main");
  metric(g, "main → ready() + paint", raw.map((r) => r.ready_startup_ms), "ms", "harness perf startup_ms");
  metric(g, "main → DOM quiet, with 60 keystrokes typed", raw.map((r) => r.lesson_quiet_ms), "ms", "last mutation before 500 ms without one; perf mode types 60 keystrokes into the line once it appears, two frames each, so this tracks the frame rate (see the next group)");
  metric(g, "longest frame gap during launch, with 60 keystrokes typed", raw.map((r) => r.boot_gaps.max), "ms", "rAF gaps from the boot watch start to DOM quiet");
  metric(g, "IPC calls before the lesson was drawn", raw.map((r) => r.ipc_calls.length), "calls", "ipc log");
  const quiet = [];
  for (let i = 0; i < RUNS; i++) {
    const w = await start("resume-untouched", home, { pre: [{ op: "boot_watch", until: PAGE.longDrawn, ms: 30_000, quiet_ms: 500 }] });
    const boot = await must(w, "boot_take", { op: "boot_take" });
    const started = boot.started_ms;
    quiet.push({
      lesson_drawn_ms: boot.drawn_at === null ? null : boot.drawn_at - started,
      lesson_quiet_ms: boot.quiet_at === null ? null : boot.quiet_at - started,
      boot_gaps: frameStats(boot.gaps),
    });
    await quit(w);
    say(`resume untouched ${i + 1}: DOM quiet ${round(quiet[i].lesson_quiet_ms)} ms after main`);
  }
  result.raw.resume_untouched = quiet;
  const u = "Warm resume, nothing typed";
  metric(u, "main → long lesson's last reply in a frame", quiet.map((r) => r.lesson_drawn_ms), "ms", "as above, without the harness's perf mode, so no first-input measurement types into the line");
  metric(u, "main → DOM quiet", quiet.map((r) => r.lesson_quiet_ms), "ms", "last mutation before 500 ms without one; only the window's own work");
  metric(u, "longest frame gap during launch", quiet.map((r) => r.boot_gaps.max), "ms", "rAF gaps from the boot watch start to DOM quiet");
  metric(u, "frames over 25 ms during launch", quiet.map((r) => r.boot_gaps.over_16_7), "frames", "rAF gaps over 25 ms");
}

function chain(calls, from, to) {
  const inside = calls.filter((c) => c.start >= from - 0.5 && c.start <= to).sort((a, b) => a.start - b.start);
  const depth = new Map();
  const before = new Map();
  for (const c of inside) {
    let best = 0;
    let prev = null;
    for (const p of inside) {
      if (p === c || p.end > c.start) continue;
      if ((depth.get(p) ?? 0) > best) {
        best = depth.get(p);
        prev = p;
      }
    }
    depth.set(c, best + 1);
    before.set(c, prev);
  }
  let tail = null;
  for (const c of inside) if (!tail || depth.get(c) > depth.get(tail) || (depth.get(c) === depth.get(tail) && c.end > tail.end)) tail = c;
  const path = [];
  for (let c = tail; c; c = before.get(c)) path.unshift(c);
  const inFlight = (() => {
    const spans = inside.map((c) => [c.start, Math.min(c.end, to)]).sort((a, b) => a[0] - b[0]);
    let total = 0;
    let open = null;
    let close = null;
    for (const [s, e] of spans) {
      if (open === null || s > close) {
        if (open !== null) total += Math.max(0, close - open);
        open = s;
        close = e;
      } else close = Math.max(close, e);
    }
    return open === null ? 0 : total + Math.max(0, close - open);
  })();
  return {
    window_ms: round(to - from),
    calls: inside.length,
    critical_path: path.length,
    critical_path_ms: round(path.reduce((sum, c) => sum + c.ms, 0)),
    ipc_in_flight_ms: round(inFlight),
    path: path.map((c) => ({ cmd: c.cmd, at_ms: round(c.start - from), ms: c.ms, bytes: c.bytes })),
    all: inside.map((c) => ({ cmd: c.cmd, at_ms: round(c.start - from), ms: c.ms, bytes: c.bytes, failed: c.failed })),
  };
}

function byCommand(calls) {
  const by = {};
  for (const c of calls) {
    by[c.cmd] ??= { cmd: c.cmd, count: 0, bytes: [], ms: [] };
    by[c.cmd].count += 1;
    by[c.cmd].bytes.push(c.bytes);
    by[c.cmd].ms.push(c.ms);
  }
  return Object.values(by)
    .map((e) => ({ cmd: e.cmd, count: e.count, bytes_max: Math.max(...e.bytes), bytes_total: e.bytes.reduce((a, b) => a + b, 0), ms_median: stats(e.ms).median, ms_max: stats(e.ms).max }))
    .sort((a, b) => b.bytes_total - a.bytes_total);
}

async function navigate() {
  say(`Home → space → session, ${REPEATS} rounds`);
  const home = seedHome(join(run.scratch, "home-navigate"));
  const w = await start("navigate", home, { pre: [{ op: "boot_watch", until: PAGE.homeDrawn, ms: 20_000, quiet_ms: 500 }] });
  const boot = await must(w, "boot_take", { op: "boot_take" });
  await settle(w);
  const space = [];
  const session = [];
  let ipc = null;
  for (let i = 0; i < REPEATS; i++) {
    const a = await transition(w, `round ${i + 1}: Home → space`, PAGE.openSpace, PAGE.spaceDrawn);
    const b = await transition(w, `round ${i + 1}: space → long lesson`, PAGE.openLong, PAGE.longDrawn);
    if (i === 0) {
      const taken = await w.op({ op: "ipc" });
      const calls = taken.calls ?? [];
      const started = boot.started_ms;
      ipc = {
        launch: chain(calls, started, boot.drawn_at),
        home_to_space: chain(calls, a.started_at, a.started_at + a.drawn_ms),
        space_to_session: chain(calls, b.started_at, b.started_at + b.drawn_ms),
        launch_to_session_by_command: byCommand(calls.filter((c) => c.start <= b.started_at + b.drawn_ms)),
        all: calls.map((c) => ({ ...c, at_ms: round(c.start - started) })),
      };
    }
    space.push(a);
    session.push(b);
    await settle(w, 500);
    await transition(w, `round ${i + 1}: close the lesson`, PAGE.closeTab, { ...PAGE.longDrawn, gone: true });
    await transition(w, `round ${i + 1}: back to Home`, PAGE.backHome, PAGE.homeDrawn);
    await settle(w, 500);
    say(`round ${i + 1}: space ${a.drawn_ms} ms, session ${b.drawn_ms} ms (settled ${b.settled_ms})`);
  }
  await quit(w);
  result.raw.navigate = { space, session: session.map(({ gaps, ...rest }) => ({ ...rest, gaps_count: gaps.length })) };
  result.raw.ipc = ipc;
  for (const [g, list, first] of [
    ["Home → space", space, "the first round runs on a page the window has not drawn before"],
    ["Space → long lesson", session, "each round closes the lesson tab and goes back Home"],
  ]) {
    const how = `transition op: harness click, rAF poll for the target condition, then DOM quiet for 300 ms; ${first}`;
    metric(g, "action → work done (script, style, layout)", list.map((t) => t.work_ms ?? null), "ms", "from the click to the end of the handlers, React's commit and a forced layout");
    metric(g, "action → first paint", list.map((t) => t.paint_ms), "ms", how);
    metric(g, "action → target drawn (paint)", list.map((t) => t.drawn_ms), "ms", how);
    metric(g, "action → DOM quiet", list.map((t) => t.settled_ms), "ms", "time of the last mutation before 300 ms of none");
    metric(g, "longest frame until quiet", list.map((t) => frameStats(t.gaps_until_settled).max), "ms", "rAF gap, including action → first paint");
    metric(g, "gaps > 25 ms (missed 60 Hz vsync) until quiet", list.map((t) => frameStats(t.gaps_until_settled).over_16_7), "frames", "rAF gaps over 25 ms: at least one 60 Hz vsync missed");
    metric(g, "gaps > 12.5 ms (missed 120 Hz vsync) until quiet", list.map((t) => frameStats(t.gaps_until_settled).over_8_3), "frames", "rAF gaps over 12.5 ms: at least one 120 Hz vsync missed");
  }
  if (ipc) {
    const g = "IPC (launch → Home → space → session)";
    single(g, "launch: calls before Home drawn", ipc.launch.calls, "calls", "ipc log, calls started before Home content");
    single(g, "launch: sequential round trips (critical path)", ipc.launch.critical_path, "calls", "longest chain of calls each starting after the previous ended");
    single(g, "Home → space: calls", ipc.home_to_space.calls, "calls", "calls started between the click and the space drawn");
    single(g, "Home → space: critical path", ipc.home_to_space.critical_path, "calls", "as above");
    single(g, "Home → space: IPC in flight", ipc.home_to_space.ipc_in_flight_ms, "ms", "union of call spans inside the window");
    single(g, "space → session: calls", ipc.space_to_session.calls, "calls", "calls started between the click and the replies drawn");
    single(g, "space → session: critical path", ipc.space_to_session.critical_path, "calls", "as above");
    single(g, "space → session: IPC in flight", ipc.space_to_session.ipc_in_flight_ms, "ms", "union of call spans inside the window");
    const turns = ipc.launch_to_session_by_command.filter((c) => c.cmd === "lesson_turns" || c.cmd === "lesson_page");
    if (turns.length > 0) single(g, "lesson turns payload (150-reply lesson)", turns.reduce((sum, c) => sum + c.bytes_total, 0), "bytes", "UTF-8 length of every JSON result that carried the lesson's turns before its last reply was drawn");
  }
}

async function sessionPage() {
  say("session page: tabs, plan, settings, typing, scrolling");
  const home = seedHome(join(run.scratch, "home-session"));
  const w = await start("session", home);
  await settle(w);
  await transition(w, "Home → space", PAGE.openSpace, PAGE.spaceDrawn);
  await transition(w, "space → long lesson", PAGE.openLong, PAGE.longDrawn);
  await settle(w, 500);
  await transition(w, "back to the space tab", PAGE.tab(1), PAGE.spaceDrawn);
  await transition(w, "space → short lesson", PAGE.openShort, PAGE.shortDrawn);
  await settle(w, 500);
  const toLong = [];
  const toShort = [];
  for (let i = 0; i < REPEATS; i++) {
    toLong.push(await transition(w, `switch to the long lesson ${i + 1}`, PAGE.tab(2), PAGE.longDrawn));
    await settle(w, 300);
    toShort.push(await transition(w, `switch to the short lesson ${i + 1}`, PAGE.tab(3), PAGE.shortDrawn));
    await settle(w, 300);
  }
  await transition(w, "the long lesson in front", PAGE.tab(2), PAGE.longDrawn);
  await settle(w, 500);
  const planOpen = [];
  const planClose = [];
  for (let i = 0; i < REPEATS; i++) {
    planOpen.push(await transition(w, `plan open ${i + 1}`, PAGE.planToggle, PAGE.planDrawn));
    await settle(w, 300);
    planClose.push(await transition(w, `plan close ${i + 1}`, PAGE.planToggle, { ...PAGE.planDrawn, gone: true }));
    await settle(w, 300);
  }
  const settings = [];
  for (let i = 0; i < REPEATS; i++) {
    settings.push(await transition(w, `settings ${i + 1}`, PAGE.settingsOpen, PAGE.settingsDrawn));
    await settle(w, 300);
    await transition(w, `settings closed ${i + 1}`, PAGE.closeTab, { ...PAGE.settingsDrawn, gone: true });
    await must(w, `the long lesson again ${i + 1}`, { op: "transition", action: PAGE.tab(2), until: PAGE.longDrawn, allow_already: true, ms: 15_000, quiet_ms: 300 });
    await settle(w, 300);
  }
  await must(w, "focus the line", { op: "focus", ...PAGE.lessonLine });
  const typing = [];
  for (let i = 0; i < 3; i++) typing.push(await must(w, "typing", { op: "perf" }));
  await w.op({ op: "scroll", to: "bottom" });
  await settle(w, 300);
  const scroll = await must(w, "scroll", { op: "smooth", ms: 6000, scroll_by: 40 });
  await quit(w);
  result.raw.session = { toLong: toLong.map(({ gaps, ...r }) => r), toShort: toShort.map(({ gaps, ...r }) => r), planOpen: planOpen.map(({ gaps, ...r }) => r), planClose: planClose.map(({ gaps, ...r }) => r), settings: settings.map(({ gaps, ...r }) => r), typing, scroll: { ...scroll, gaps: undefined, work: undefined, stats: frameStats(scroll.gaps ?? []), workStats: workStats(scroll.work) } };
  for (const [g, list] of [
    ["Tab switch → long lesson", toLong],
    ["Tab switch → short lesson", toShort],
    ["Plan panel open", planOpen],
    ["Plan panel close", planClose],
    ["Settings open", settings],
  ]) {
    const how = "transition op; click or menu, rAF poll for the target, DOM quiet for 300 ms";
    metric(g, "action → work done (script, style, layout)", list.map((t) => t.work_ms ?? null), "ms", "from the click to the end of the handlers, React's commit and a forced layout");
    metric(g, "of which script (handlers and React)", list.map((t) => t.script_ms ?? null), "ms", "from the click to the end of the handlers and React's commit, before the forced layout");
    metric(g, "target in the first frame after the action", [list.some((t) => typeof t.first_frame === "boolean") ? list.filter((t) => t.first_frame === true).length : null], "of " + list.length, "the target already holds in the first rAF after the action");
    metric(g, "action → first paint", list.map((t) => t.paint_ms), "ms", how);
    metric(g, "action → target drawn (paint)", list.map((t) => t.drawn_ms), "ms", how + "; the poll starts one frame after the first paint, so a target drawn in the first frame counts that frame too");
    metric(g, "longest frame until quiet", list.map((t) => frameStats(t.gaps_until_settled).max), "ms", "rAF gap, including action → first paint");
    metric(g, "gaps > 25 ms (missed 60 Hz vsync) until quiet", list.map((t) => frameStats(t.gaps_until_settled).over_16_7), "frames", "rAF gaps over 25 ms");
  }
  const g = "Typing in the long lesson's line";
  metric(g, "keystroke → paint, median of each 60-key run", typing.map((t) => t.median_ms), "ms", "harness perf op: keydown, insert, keyup, then rAF + message (3 runs × 60 keys)");
  metric(g, "keystroke → paint, p95 of each run", typing.map((t) => t.p95_ms), "ms", "as above");
  metric(g, "keystroke → paint, max of each run", typing.map((t) => t.max_ms), "ms", "as above");
  const keyHow = "keydown, insert and keyup handlers with their microtasks, plus the next frame's work from its rAF timestamp to two message hops after it";
  metric(g, "keystroke → work done, median of each run", typing.map((t) => t.work_median_ms ?? null), "ms", keyHow);
  metric(g, "keystroke → work done, p95 of each run", typing.map((t) => t.work_p95_ms ?? null), "ms", keyHow);
  metric(g, "keystroke → work done, max of each run", typing.map((t) => t.work_max_ms ?? null), "ms", keyHow);
  const s = frameStats(scroll.gaps ?? []);
  result.notes.push(`Frame rate: while scrolling, requestAnimationFrame ran with a median gap of ${s.median} ms (about ${Math.round(1000 / s.median)} Hz), so a gap above ${round(LATE_60)} ms is a missed 60 Hz frame and one above ${round(LATE_120)} ms a missed 120 Hz frame.`);
  const gs = "Scrolling the long lesson";
  single(gs, "frame gap median", s.median, "ms", "smooth op, 40 px per frame for 6 s, bouncing at the ends");
  single(gs, "frame gap p99", s.p99, "ms", "as above");
  single(gs, "frame gap max", s.max, "ms", "as above");
  single(gs, "gaps > 12.5 ms (missed 120 Hz vsync)", s.over_8_3, `of ${s.frames}`, "gaps over 12.5 ms (a missed 120 Hz vsync)");
  single(gs, "gaps > 25 ms (missed 60 Hz vsync)", s.over_16_7, `of ${s.frames}`, "gaps over 25 ms (a missed 60 Hz vsync)");
  single(gs, "gaps > 50 ms", s.over_50, `of ${s.frames}`, "gaps over 50 ms");
  workRows(gs, workStats(scroll.work), WORK_HOW);
}

function streamingAgent() {
  const source = readFileSync(join(APPDIR, "crates/core/tests/stand_in_model.py"), "utf8");
  const plain = 'return step["tutor"] + fence(step["turn"]), False';
  if (!source.includes(plain)) return null;
  const dir = join(run.scratch, "stream-agent");
  mkdirSync(dir, { recursive: true });
  const copy = join(dir, "stand_in_model.py");
  writeFileSync(copy, source.replace(plain, 'return step["tutor"] + fence(step["turn"]), step.get("slow", False)').replace('learner.startswith(step["starts"])', 'step["starts"] in learner'));
  const reply = `${[1, 2, 3, 4, 5, 6].map((k) => part(200 + k, k)).join("\n\n")}\n\nThe streamed passage ends here.`;
  const script = join(dir, "script.json");
  writeFileSync(script, JSON.stringify([{ starts: STREAM_WORD, tutor: reply, turn: { message: "talk" }, slow: STREAM_PIECE_S }]));
  const agent = join(dir, "claude");
  writeFileSync(agent, `#!/bin/sh\nexport STAND_IN_LOG='${join(dir, "model.log")}'\nexec python3 '${copy}' "$@"\n`, { mode: 0o755 });
  return { agent, script, chars: reply.length };
}

async function stream() {
  const made = streamingAgent();
  if (!made) {
    result.notes.push("Streaming: the stand-in's script reply line has changed, so no paced maths reply could be made; not measured.");
    return;
  }
  say(`streaming a ${made.chars}-character maths reply at ${STREAM_PIECE_S * 1000} ms per 5 characters`);
  const home = seedHome(join(run.scratch, "home-stream"));
  const w = await start("stream", home, { agentPath: made.agent, env: { STAND_IN_SCRIPT: made.script } });
  await settle(w);
  await transition(w, "Home → space", PAGE.openSpace, PAGE.spaceDrawn);
  await transition(w, "space → long lesson", PAGE.openLong, PAGE.longDrawn);
  await settle(w, 500);
  const runs = [];
  const expectMs = (made.chars / 5) * STREAM_PIECE_S * 1000;
  for (let i = 0; i < 3; i++) {
    await must(w, "focus the line", { op: "focus", ...PAGE.lessonLine });
    await must(w, "type", { op: "type", text: `${STREAM_WORD} ${i + 1}: go on` });
    await w.op({ op: "scroll", to: "bottom" });
    await must(w, "send", { op: "key", ...PAGE.send });
    await w.op({ op: "wait_reply", timeout_ms: 20_000 });
    const smooth = await must(w, "smooth while streaming", { op: "smooth", ms: Math.round(expectMs * 0.9) });
    await settle(w, 1500);
    const said = await w.op({ op: "transcript" });
    const reply = [...(said.transcript ?? [])].reverse().find((e) => e.kind === "reply");
    runs.push({ ...smooth, gaps: undefined, work: undefined, stats: frameStats(smooth.gaps ?? []), workStats: workStats(smooth.work), gapsAll: smooth.gaps, workAll: smooth.work, reply_chars: reply?.text?.length ?? 0 });
    say(`stream ${i + 1}: ${runs[i].stats.frames} frames, max gap ${runs[i].stats.max} ms, reply ${runs[i].reply_chars} chars`);
  }
  await quit(w);
  result.raw.stream = runs.map(({ gapsAll, workAll, ...r }) => r);
  const all = runs.flatMap((r) => r.gapsAll ?? []);
  const s = frameStats(all);
  const g = "Streaming a long maths reply (long lesson)";
  const how = `paced stand-in: ${made.chars} chars of markdown with inline and display maths, 5 chars every ${STREAM_PIECE_S * 1000} ms; smooth op measures rAF gaps for 90% of the expected stream time; 3 replies pooled`;
  single(g, "frame gap median", s.median, "ms", how);
  single(g, "frame gap p99", s.p99, "ms", how);
  single(g, "frame gap max", s.max, "ms", how);
  single(g, "gaps > 12.5 ms (missed 120 Hz vsync)", s.over_8_3, `of ${s.frames}`, "gaps over 12.5 ms (a missed 120 Hz vsync)");
  single(g, "gaps > 25 ms (missed 60 Hz vsync)", s.over_16_7, `of ${s.frames}`, "gaps over 25 ms (a missed 60 Hz vsync)");
  single(g, "gaps > 50 ms", s.over_50, `of ${s.frames}`, "gaps over 50 ms");
  workRows(g, workStats(runs.flatMap((r) => r.workAll ?? [])), WORK_HOW);
  if (runs.some((r) => r.reply_chars < made.chars * 0.5)) result.notes.push(`Streaming: a reply was shorter than the scripted one (${runs.map((r) => r.reply_chars).join(", ")} of ${made.chars} chars); the stand-in may not have matched.`);
}

async function behind() {
  const made = streamingAgent();
  if (!made) {
    result.notes.push("Streaming behind: the stand-in's script reply line has changed; not measured.");
    return;
  }
  const home = seedHome(join(run.scratch, "home-behind"));
  const w = await start("behind", home, { agentPath: made.agent, env: { STAND_IN_SCRIPT: made.script } });
  await settle(w);
  await transition(w, "Home → space", PAGE.openSpace, PAGE.spaceDrawn);
  await transition(w, "space → long lesson", PAGE.openLong, PAGE.longDrawn);
  await settle(w, 500);
  await transition(w, "back to the space tab", PAGE.tab(1), PAGE.spaceDrawn);
  await transition(w, "space → short lesson", PAGE.openShort, PAGE.shortDrawn);
  await settle(w, 500);
  const runs = [];
  const expectMs = (made.chars / 5) * STREAM_PIECE_S * 1000;
  for (let i = 0; i < 3; i++) {
    await must(w, `the long lesson ${i + 1}`, { op: "transition", action: PAGE.tab(2), until: { selector: ".session.in-front .line.lesson" }, allow_already: true, ms: 15_000, quiet_ms: 300 });
    await must(w, "focus the line", { op: "focus", ...PAGE.lessonLine });
    await must(w, "type", { op: "type", text: `${STREAM_WORD} ${i + 1}: go on` });
    await must(w, "send", { op: "key", ...PAGE.send });
    await w.op({ op: "wait_reply", timeout_ms: 20_000 });
    await must(w, `the short lesson ${i + 1}`, { op: "transition", action: PAGE.tab(3), until: PAGE.shortDrawn, allow_already: true, ms: 15_000, quiet_ms: 100 });
    const smooth = await must(w, "frames while the long lesson streams behind", { op: "smooth", ms: Math.round(expectMs * 0.8) });
    runs.push({ gaps: smooth.gaps ?? [], work: smooth.work ?? [] });
    await settle(w, Math.round(expectMs * 0.3) + 1500);
  }
  await quit(w);
  const gaps = runs.flatMap((r) => r.gaps);
  const work = workStats(runs.flatMap((r) => r.work));
  const s = frameStats(gaps);
  result.raw.behind = { stats: s, workStats: work };
  const g = "A long maths reply streaming in another tab";
  const how = "the front tab is the short lesson; the long lesson streams the paced stand-in reply behind it; smooth op, no input, 80% of the stream; 3 replies pooled";
  single(g, "frame gap median", s.median, "ms", how);
  single(g, "frame gap max", s.max, "ms", how);
  single(g, "gaps > 12.5 ms (missed 120 Hz vsync)", s.over_8_3, `of ${s.frames}`, how);
  workRows(g, work, WORK_HOW);
}

function cpuSeconds(pid) {
  try {
    const text = execFileSync("ps", ["-o", "time=", "-p", String(pid)], { encoding: "utf8", timeout: 10_000 }).trim();
    const parts = text.split(/[-:]/).map(Number);
    return parts.reduce((total, part) => total * 60 + part, 0);
  } catch {
    return null;
  }
}

function memoryOf(pid) {
  const facts = { pid };
  try {
    facts.rss_mb = round(Number(execFileSync("ps", ["-o", "rss=", "-p", String(pid)], { encoding: "utf8", timeout: 10_000 }).trim()) / 1024);
  } catch {
    facts.rss_mb = null;
  }
  try {
    const text = execFileSync("top", ["-l", "1", "-pid", String(pid), "-stats", "pid,mem"], { encoding: "utf8", stdio: ["ignore", "pipe", "pipe"], timeout: 20_000 });
    const row = text.split("\n").map((line) => line.trim().split(/\s+/)).find((cols) => cols[0] === String(pid));
    const m = row?.[1]?.match(/^([\d.]+)([BKMG])?\+?-?$/);
    const scale = { B: 1 / 1024 ** 2, K: 1 / 1024, M: 1, G: 1024 }[m?.[2] ?? "B"];
    facts.footprint_mb = m ? round(Number(m[1]) * scale) : null;
  } catch (error) {
    facts.footprint_mb = null;
    facts.footprint_error = String(error.stderr ?? error).trim().slice(0, 200);
  }
  return facts;
}

async function idleCpu(pids, seconds = 10) {
  const before = pids.map(cpuSeconds);
  const t0 = Date.now();
  await sleep(seconds * 1000);
  const wall = (Date.now() - t0) / 1000;
  return pids.map((pid, at) => (before[at] === null || cpuSeconds(pid) === null ? null : round(((cpuSeconds(pid) - before[at]) / wall) * 100)));
}

async function memory() {
  say("memory and idle CPU");
  const home = seedHome(join(run.scratch, "home-memory"));
  const w = await start("memory", home);
  await settle(w);
  await sleep(1500);
  const fresh = pidsOf("com.apple.WebKit.WebContent").filter((pid) => !w.webBefore.has(pid));
  const web = fresh.length === 1 ? fresh[0] : null;
  const pids = [w.child.pid, ...(web ? [web] : [])];
  const onHome = { window: memoryOf(w.child.pid), web: web ? memoryOf(web) : null, cpu: await idleCpu(pids) };
  await transition(w, "Home → space", PAGE.openSpace, PAGE.spaceDrawn);
  await transition(w, "space → long lesson", PAGE.openLong, PAGE.longDrawn);
  await settle(w, 1500);
  await sleep(1500);
  const onLesson = { window: memoryOf(w.child.pid), web: web ? memoryOf(web) : null, cpu: await idleCpu(pids) };
  await transition(w, "back to the space tab", PAGE.tab(1), PAGE.spaceDrawn);
  await transition(w, "space → short lesson", PAGE.openShort, PAGE.shortDrawn);
  await settle(w, 500);
  await transition(w, "the long lesson in front again", PAGE.tab(2), PAGE.longDrawn);
  await settle(w, 1500);
  await sleep(1500);
  const threeTabs = { window: memoryOf(w.child.pid), web: web ? memoryOf(web) : null, cpu: await idleCpu(pids) };
  await quit(w);
  let webExited = null;
  if (web) {
    for (let i = 0; i < 50 && webExited === null; i++) {
      if (!pidsOf("com.apple.WebKit.WebContent").includes(web)) webExited = true;
      else await sleep(200);
    }
    webExited ??= false;
  }
  result.raw.memory = { new_web_content_pids: fresh, attributed: web, web_exited_after_quit: webExited, onHome, onLesson, threeTabs };
  const g = "Memory and idle CPU";
  const sure = web && webExited;
  if (!web) result.notes.push(`Memory: ${fresh.length} WebContent processes started during the launch, so none was attributed to the window.`);
  else if (!webExited) result.notes.push(`Memory: WebContent pid ${web} was new at launch but did not exit with the window, so its numbers may belong to another app.`);
  const how = (what) => `${what}; window = the spawned binary; WebContent = the one new com.apple.WebKit.WebContent pid since spawn${sure ? ", confirmed by its exit when the window quit" : " (not confirmed)"}`;
  for (const [label, at] of [["on Home", onHome], ["long lesson open", onLesson], ["space, long and short lessons in tabs, long in front", threeTabs]]) {
    single(g, `window process footprint, ${label}`, at.window.footprint_mb, "MB", how("top -stats mem (phys_footprint)"));
    single(g, `window process RSS, ${label}`, at.window.rss_mb, "MB", how("ps rss"));
    single(g, `WebContent footprint, ${label}`, at.web?.footprint_mb ?? null, "MB", how("top -stats mem (phys_footprint)"));
    single(g, `WebContent RSS, ${label}`, at.web?.rss_mb ?? null, "MB", how("ps rss"));
    single(g, `window process idle CPU, ${label}`, at.cpu[0], "%", how("ps cputime delta over 10 s"));
    single(g, `WebContent idle CPU, ${label}`, at.cpu[1] ?? null, "%", how("ps cputime delta over 10 s"));
  }
}

const B64 = Object.fromEntries([..."ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"].map((c, i) => [c, i]));
function segments(line) {
  const out = [];
  for (const piece of line.split(",")) {
    if (!piece) continue;
    const values = [];
    let value = 0;
    let shift = 0;
    for (const c of piece) {
      const digit = B64[c];
      value += (digit & 31) << shift;
      if (digit & 32) shift += 5;
      else {
        values.push(value & 1 ? -(value >>> 1) : value >>> 1);
        value = 0;
        shift = 0;
      }
    }
    out.push(values);
  }
  return out;
}

function composition(code, map) {
  const lines = code.split("\n");
  const bytes = {};
  let source = 0;
  map.mappings.split(";").forEach((line, row) => {
    let column = 0;
    const segs = segments(line).map((values) => {
      column += values[0];
      if (values.length > 1) source += values[1];
      return { column, source: values.length > 1 ? source : null };
    });
    const length = (lines[row] ?? "").length;
    segs.forEach((seg, at) => {
      const end = at + 1 < segs.length ? segs[at + 1].column : length;
      const name = seg.source === null ? "(unmapped)" : map.sources[seg.source];
      bytes[name] = (bytes[name] ?? 0) + Math.max(0, end - seg.column);
    });
  });
  const group = (path) => {
    const m = path.match(/node_modules\/((?:@[^/]+\/)?[^/]+)/);
    if (m) return m[1];
    const s = path.match(/(src\/.*)$/);
    return s ? s[1] : path;
  };
  const grouped = {};
  for (const [path, n] of Object.entries(bytes)) grouped[group(path)] = (grouped[group(path)] ?? 0) + n;
  return Object.entries(grouped)
    .sort((a, b) => b[1] - a[1])
    .map(([name, n]) => ({ name, bytes: n }));
}

function entryFiles(dist) {
  const html = readFileSync(join(dist, "index.html"), "utf8");
  const scripts = [...html.matchAll(/<script[^>]+src="([^"]+)"/g)].map((m) => m[1]).filter((src) => !/^[a-z][a-z0-9+.-]*:/i.test(src));
  const preloads = [...html.matchAll(/<link[^>]+rel="modulepreload"[^>]+href="([^"]+)"/g)].map((m) => m[1]);
  const styles = [...html.matchAll(/<link[^>]+rel="stylesheet"[^>]+href="([^"]+)"/g)].map((m) => m[1]);
  const file = (href) => join(dist, href.replace(/^\//, ""));
  return { js: [...scripts, ...preloads].map(file), css: styles.map(file) };
}

function walk(dir) {
  return readdirSync(dir, { withFileTypes: true }).flatMap((e) => (e.isDirectory() ? walk(join(dir, e.name)) : [join(dir, e.name)]));
}

async function bundle() {
  say("bundle sizes");
  const dist = join(APPDIR, "dist");
  if (!existsSync(join(dist, "index.html"))) {
    result.notes.push(`Bundle: no ${dist}/index.html; build the window first.`);
    return;
  }
  const files = walk(dist);
  const total = files.reduce((sum, f) => sum + statSync(f).size, 0);
  const js = files.filter((f) => f.endsWith(".js"));
  const { js: entryJs, css } = entryFiles(dist);
  const sized = (list) => list.map((f) => ({ file: f.slice(dist.length + 1), raw: statSync(f).size, gzip: gzipSync(readFileSync(f)).length }));
  const entry = sized(entryJs);
  const styles = sized(css);
  const g = "Bundle (dist/)";
  single(g, "dist total", total / 1024, "KiB", `${files.length} files in ${dist}`);
  single(g, "all JS chunks", js.reduce((s, f) => s + statSync(f).size, 0) / 1024, "KiB", `${js.length} chunks, most loaded on demand`);
  single(g, "entry JS loaded at startup, raw", entry.reduce((s, e) => s + e.raw, 0) / 1024, "KiB", entry.map((e) => e.file).join(", "));
  single(g, "entry JS loaded at startup, gzip", entry.reduce((s, e) => s + e.gzip, 0) / 1024, "KiB", "zlib default level");
  single(g, "CSS loaded at startup, raw", styles.reduce((s, e) => s + e.raw, 0) / 1024, "KiB", styles.map((e) => e.file).join(", "));
  single(g, "CSS loaded at startup, gzip", styles.reduce((s, e) => s + e.gzip, 0) / 1024, "KiB", "zlib default level");
  const mapped = join(run.scratch, "vite-map");
  let parts = null;
  try {
    execFileSync("npx", ["vite", "build", "--sourcemap", "--outDir", mapped, "--emptyOutDir", "--logLevel", "error"], { cwd: APPDIR, stdio: ["ignore", "ignore", "pipe"], timeout: 300_000 });
    const mappedEntry = entryFiles(mapped).js;
    parts = mappedEntry.map((f) => ({ file: basename(f), parts: existsSync(`${f}.map`) ? composition(readFileSync(f, "utf8"), JSON.parse(readFileSync(`${f}.map`, "utf8"))).slice(0, 25) : null }));
  } catch (error) {
    result.notes.push(`Bundle: the sourcemap build failed: ${String(error.stderr ?? error).slice(0, 300)}`);
  }
  result.raw.bundle = { total, entry, styles, composition: parts };
  if (parts) {
    for (const p of parts) {
      const sum = (p.parts ?? []).reduce((s, x) => s + x.bytes, 0);
      result.notes.push(`Entry chunk ${p.file}, largest contributors (minified bytes from its sourcemap): ${(p.parts ?? []).slice(0, 10).map((x) => `${x.name} ${round(x.bytes / 1024)} KiB`).join("; ")} (top 25 sum ${round(sum / 1024)} KiB).`);
    }
  }
  save();
}

function table() {
  const fmt = (v) => (v === null || v === undefined ? "–" : String(v));
  const rows = [];
  let group = null;
  for (const m of result.metrics) {
    if (m.group !== group) {
      group = m.group;
      rows.push(`| **${group}** | | | | |`);
    }
    const spread = m.n > 1 ? `${fmt(m.p95)} / ${fmt(m.max)}` : "";
    rows.push(`| ${m.name} | ${fmt(m.median)} | ${spread} | ${m.unit} | ${m.n} |`);
  }
  const hows = [...new Map(result.metrics.map((m) => [`${m.group}: ${m.name}`, m.how])).entries()];
  return [
    `# Window benchmark`,
    ``,
    `Binary: \`${result.binary}\`  `,
    `Commit of the app dir: ${result.host.commit} · ${result.host.model} · macOS ${result.host.os} · ${result.started}  `,
    `Launch runs: ${RUNS} · in-page repeats: ${REPEATS}`,
    ``,
    `| Metric | Median | p95 / max | Unit | Samples |`,
    `|---|---|---|---|---|`,
    ...rows,
    ``,
    `## Notes`,
    ``,
    ...result.notes.map((n) => `- ${n}`),
    ``,
    `## How each number was taken`,
    ``,
    ...hows.map(([name, how]) => `- ${name}: ${how}`),
    ``,
  ].join("\n");
}

async function main() {
  run = openRun({ binary, out: join(out, "openrun"), keep: false });
  program = ownCopy(binary);
  course = realpathSync(join(run.scratch, "Intro-Statistics"));
  result.scratch = run.scratch;
  save();
  const phases = [
    ["bundle", bundle],
    ["cold", cold],
    ["resume", resume],
    ["navigate", navigate],
    ["session", sessionPage],
    ["stream", stream],
    ["behind", behind],
    ["memory", memory],
  ];
  for (const [name, phase] of phases) {
    if (!wanted(name)) continue;
    try {
      await phase();
    } catch (error) {
      result.notes.push(`${name}: stopped: ${String(error.message ?? error)}`);
      say(`${name} stopped: ${error.stack ?? error}`);
      for (const w of [...open]) await quit(w);
    }
    save();
    writeFileSync(join(out, "bench.md"), table());
  }
  writeFileSync(join(out, "bench.md"), table());
  say(`wrote ${join(out, "bench.md")}`);
  process.exit(0);
}

await main();
