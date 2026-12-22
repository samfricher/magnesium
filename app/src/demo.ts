import type { Actions } from "./App";
import { demoAfterTurn, demoBaseReply, demoChangePlan, demoMarked, demoMayMark, demoPlan } from "./demoBase";
import { tinyPdf } from "./demoPdf";
import { CHECKS_WORDS, STUCK } from "./lesson";
import type { Account, Added, AgentEvent, Card, Core, Engine, Home, LessonInfo, Mark, ModelAt, ModelChoice, ModelOption, Opened, Paper, PaperSitting, Payment, Permissions, Pick, RuntimeSetup, Setup, Signals, Source, StandingChange, StandingWish, Turn, Workspace } from "./types";
import { boxOf } from "./lineBox";
import { pageOf } from "./ahead";

const wait = (ms: number) => new Promise<void>((done) => window.setTimeout(done, ms));

const address = () => decodeURIComponent(window.location.hash.replace(/^#/, ""));
const state = address();
const has = (...names: string[]) => names.includes(state);

const FOLDER = "/Users/you/Study/Biochemistry";
const GOAL = "Reading $V_{max}$ and $K_m$ from a Lineweaver–Burk plot";
const paperB: Paper = { target: "midterm-1", name: "Paper B", path: "Study/midterm-1/papers/Paper B.pdf", minutes: 50, sat: false };
const paperA: Paper = { target: "midterm-1", name: "Paper A", path: "Study/midterm-1/papers/Paper A.pdf", minutes: 50, sat: true };

const week = has("s5-week", "s5-week-next", "s5-week-check");
const posesHomeCheck = has("s5-week-check");
const HOME_CHECK = "An enzyme has $K_m = 2$ mM. At $[S] = 6$ mM, what fraction of $V_{max}$ does it reach?";
const firstOpen = has("s1-cold-first");
let signedIn = !has("setup-signed-out");
let payment: Payment = "plan";
let permissions: Permissions = "auto";
let engineChosen: Engine = "direct";
const ALL_EFFORTS = ["low", "medium", "high", "xhigh", "max"];
const MODEL_LIST: ModelOption[] = [
  { value: "default", resolved: "claude-opus-5-5", name: "Default (recommended)", description: "Use the default model (currently Opus 5.5)", efforts: ALL_EFFORTS, current: true },
  { value: "opus", resolved: "claude-opus-5-5", name: "Opus 5.5", description: "Best for everyday, complex tasks", efforts: ALL_EFFORTS, current: true },
  { value: "fable", resolved: "claude-fable-5-2", name: "Fable 5.2", description: "Most capable for your hardest and longest-running tasks", efforts: ALL_EFFORTS, current: true },
  { value: "sonnet", resolved: "claude-sonnet-5-5", name: "Sonnet 5.5", description: "Efficient for routine tasks", efforts: ALL_EFFORTS, current: true },
  { value: "haiku", resolved: "claude-haiku-5-5", name: "Haiku 5.5", description: "Fastest for quick answers", efforts: ["low", "medium", "high"], current: true },
  { value: "claude-fable-5-1", resolved: "claude-fable-5-1", name: "Fable 5.1", description: "Newer version available · select fable for Fable 5.2", efforts: ALL_EFFORTS, current: false },
  { value: "claude-opus-4-6", resolved: "claude-opus-4-6", name: "Opus 4.6", description: "Newer version available · select opus for Opus 5.5", efforts: ["low", "medium", "high", "max"], current: false },
  { value: "claude-haiku-4-5", resolved: "claude-haiku-4-5", name: "Haiku 4.5", description: "Newer version available · select haiku for Haiku 5.5", current: false },
];
let modelsNone = has("model-first-run", "model-list-first-run", "model-failed", "model-list-failed", "model-asking");
const modelsFailed = has("model-failed", "model-list-failed");
let pick: Pick | null = has("model-first-run", "model-list-first-run", "model-asking")
  ? null
  : has("model-not-offered")
    ? { model: "claude-fable-4", name: "Fable 4" }
    : has("model-effort", "record-unopened", "model-lesson", "model-lesson-effort", "model-lesson-word", "model-lesson-refused")
      ? { model: "claude-sonnet-5-5", name: "Sonnet 5.5", effort: "low" }
      : has("record-unopened-usual")
        ? { model: "claude-haiku-5-5", name: "Haiku 5.5" }
        : { model: "claude-fable-5-2", name: "Fable 5.2" };
const sessionsOn: Record<string, { model: string; effort?: string }> = {};
const onKey = (at: ModelAt) => at.session ?? (at.live ? "live" : null);
const sessionChoice = (at: ModelAt): ModelChoice => {
  const key = onKey(at);
  if (key && !sessionsOn[key] && pick) sessionsOn[key] = { model: pick.model, ...(pick.effort ? { effort: pick.effort } : {}) };
  const on = key ? sessionsOn[key] : undefined;
  return { ...modelChoice(), on: on ? { ...on, live: at.live } : null };
};
async function modelListOpen() {
  const at = (selector: string) => document.querySelector<HTMLElement>(selector);
  for (let tries = 0; tries < 20; tries++) {
    if (!at(".line-menu")) at(".line.lesson:not(.for-answer) [data-drive='more']")?.click();
    await wait(100);
    at(".line-menu [data-drive='model']")?.click();
    await wait(150);
    if (at(".model-list")) return;
  }
  throw new Error("the list of models did not open");
}
const modelChoice = (): ModelChoice => {
  const models = modelsNone ? [] : MODEL_LIST;
  const offered = models.length === 0 || pick === null || models.some((m) => (m.resolved ?? m.value) === pick!.model || m.value === pick!.model);
  return { models, failed: modelsFailed, pick, not_offered: !offered, waiting: has("model-list-waiting") ? ["Opus 5.6", "Sonnet 5.6"] : [] };
};
const sittingAgo: Record<string, number> = { paper: 12, "paper-long": 12, "paper-last": 49.5, "paper-over": 64, "paper-hours": 50 + 190, "paper-days": 50 + 2 * 1440 + 30 };
let sitting: PaperSitting | null =
  state in sittingAgo
    ? {
        target: "midterm-1",
        name: has("paper-long") ? "Paper B, the full midterm from last year with every part of question four" : "Paper B",
        path: paperB.path,
        minutes: 50,
        started_ms: Date.now() - sittingAgo[state] * 60_000,
      }
    : null;
let upgraded = !has("upgrade");
let notSetUp = has("not-set-up");
let folders = firstOpen ? [] : [FOLDER, "/Users/you/Study/Linear-Algebra", "/Users/you/Study/Statistics"];
let open: string | null = FOLDER;
const DAY_MS = 86_400_000;
let requests: StandingWish[] = [];
const requested = (change?: StandingChange): StandingWish[] => {
  const ended = change?.end ?? change?.move;
  const words = change?.add ?? requests.find((wish) => wish.id === change?.move)?.words;
  requests = requests.filter((wish) => wish.id !== ended);
  if (words) requests = [...requests, { id: `${change?.every_course ? "e" : "s"}${Date.now()}`, words, every_course: change?.every_course === true, at_ms: Date.now() }];
  return requests;
};
const openedMs: Record<string, number> = {
  [FOLDER]: Date.now() - (week ? 7 : 2) * DAY_MS,
  "/Users/you/Study/Linear-Algebra": Date.now() - (week ? 9 : 3) * DAY_MS,
  "/Users/you/Study/Statistics": Date.now() - 12 * DAY_MS,
};
const sessionsOf = (folder: string): LessonInfo[] => {
  if (firstOpen) return [];
  const at = openedMs[folder] ?? Date.now();
  const info = (session: string, title: string | null, opening: string, ms: number, current: boolean): LessonInfo => ({
    session,
    first_ms: ms - 40 * 60_000,
    last_ms: ms,
    turns: 6,
    opening,
    current,
    title,
    opened_ms: ms,
  });
  if (folder === FOLDER)
    return [
      info("demo", GOAL, "I'm back. Let's continue.", at, true),
      info("demo-0", null, "Let's work on taking reciprocals of the rate equation.", at - 3 * DAY_MS, false),
    ];
  if (folder.endsWith("Linear-Algebra")) return [info("la-1", "Diagonalising a matrix with a repeated eigenvalue", "Teach me diagonalising", at, true)];
  return [];
};
let stoppedAt: string | null = week ? "The slope of the same line is 0.5 s. What is $K_m$?" : "step 3, what the y-intercept gives";
let materialNames = ["Week 4 slides.pdf", "enzyme-kinetics-notes.md", "Problem set 3.pdf"];
const holdStream = has("s3-before");

if (week) demoChangePlan();

const marks: Mark[] = [
  { id: "m0", at: "2026-11-04 18:02", label: "what $V_{max}$ means", mark: "right", help: "none", cold: true, paper: null, pass: 3 },
  { id: "m1", at: "2026-11-06 18:20", label: "units of a rate", mark: "right", help: "none", cold: true, paper: null, pass: 1 },
  { id: "m2", at: "2026-11-09 18:26", label: "the slope gives $K_m / V_{max}$", mark: "wrong", help: "none", cold: true, paper: null },
  { id: "m3", at: "2026-11-10 17:02", label: "taking reciprocals of the rate equation", mark: "right", help: "hint", cold: false, paper: null },
  { id: "m4", at: "2026-11-05 18:40", label: "reading $V_{max}$ from the y-intercept", mark: "wrong", help: "none", cold: true, paper: null },
];
let markCount = marks.length;
let helpAsked = false;

let task: "vmax" | "km" = week ? "km" : "vmax";

const VMAX_TASK = "A Lineweaver-Burk line meets the y-axis at $0.25$ s/µM. What is $V_{max}$, with its units?";
const KM_TASK = "A Lineweaver-Burk line meets the y-axis at $0.25$ s/µM, so $V_{max} = 4$ µM/s, and its slope is $0.5$ s. What is $K_m$?";
const CHECK_TASK = "A line meets the y-axis at $0.2$ s/µM. What is $V_{max}$?";
const NEXT_TASK = "A Lineweaver-Burk line meets the y-axis at $0.5$ s/µM. What is its $V_{max}$?";
const TASKS = [VMAX_TASK, KM_TASK, CHECK_TASK, NEXT_TASK, HOME_CHECK];

const OPENING =
  "You had the reciprocal form last time:\n\n$$\\frac{1}{v} = \\frac{K_m}{V_{max}}\\cdot\\frac{1}{[S]} + \\frac{1}{V_{max}}$$\n\n" +
  "It is a straight line in $\\frac{1}{[S]}$, so each part of the line means something. Where it meets the y-axis, $\\frac{1}{[S]} = 0$, and what is left is $\\frac{1}{V_{max}}$ (see [Week 4 slides, p. 12](Study/materials/Week%204%20slides.pdf#page=2)).\n\n" +
  VMAX_TASK;

const WEEK_OPENING = `Quick check 1: ${CHECK_TASK}`;

const RIGHT =
  "Yes. The intercept is $\\frac{1}{V_{max}}$, so $V_{max} = \\frac{1}{0.25} = 4$ µM/s; the units come from taking the reciprocal of s/µM.\n\n" +
  "The slope is the other half of the line. It is $\\frac{K_m}{V_{max}}$, so it carries both constants at once.\n\n" +
  KM_TASK;

const WRONG =
  "Not quite. The intercept is $\\frac{1}{V_{max}}$, not $V_{max}$ itself, so take the reciprocal: $V_{max} = \\frac{1}{0.25}$.\n\n" + KM_TASK;

const KM_RIGHT = "Yes: $K_m = 0.5 \\times 4 = 2$ µM. You read both constants off one line.\n\n" + NEXT_TASK;

const HINT = "The slope is $\\frac{K_m}{V_{max}}$, and you have $V_{max}$ already. What do you multiply the slope by?";

const LOST = "Let's find where it slipped. When you look at the line, which part do you read first: where it crosses the y-axis, or how steep it is?";

const BACK_TO = () => `Back to it.\n\n${task === "km" ? KM_TASK : VMAX_TASK}`;

function home(folder: string | null = open): Home {
  if (folder === null) throw new Error("No course is open.");
  if (folder !== FOLDER) {
    const name = folder.split("/").pop() ?? folder;
    return {
      folder,
      name,
      state: name === "Statistics" ? "empty" : "ready",
      message: null,
      exam: null,
      last: name === "Statistics" ? null : { days_ago: 1, goal: "Diagonalising a matrix with a repeated eigenvalue", stopped_at: null, next_action: "Find the eigenvectors for $\\lambda = 2$." },
      checks_due: 0,
      opening: null,
      papers: [],
      can_resume: name !== "Statistics",
      sitting: null,
      block_minutes: 50,
    };
  }
  const plan = demoPlan();
  const day = (iso: string) => new Date(`${iso}T12:00:00`).toLocaleDateString("en-GB", { weekday: "short", day: "numeric", month: "short" }).replace(",", "");
  return {
    folder: FOLDER,
    name: "Biochemistry",
    state: !upgraded ? "needs_upgrade" : notSetUp ? "not_set_up" : "ready",
    message: !upgraded
      ? "This space was set up by an earlier version of Magnesium. Upgrade it to study here. Your whole record is kept."
      : notSetUp
        ? "This space isn’t set up for Magnesium yet. Setting it up adds a hidden folder for the record of your answers and leaves your own files as they are."
        : null,
    exam: plan.exam_date ? { target: "midterm-1", title: "Midterm 1", date: plan.exam_date, day: day(plan.exam_date), days_left: 5 } : null,
    last: upgraded ? { days_ago: week ? 7 : has("reopen") ? 0 : 2, goal: GOAL, stopped_at: stoppedAt, next_action: "Find $V_{max}$ from the intercept 0.25." } : null,
    checks_due: week ? 1 : 0,
    checks_alone: week ? 1 : 0,
    opening: week ? { checks: 1 } : null,
    next_up: week ? { name: "reading $V_{max}$ from the y-intercept", why: "again", day: dayFromNow(-7), block: null } : null,
    pace_minutes: week ? 4 : null,
    first_check: week ? HOME_CHECK : null,
    can_count_today: week ? 2 : 0,
    papers: [paperB, paperA],
    can_resume: true,
    sitting,
    block_minutes: 50,
  };
}

const card = (folder: string, more: Partial<Card>): Card => ({
  folder,
  name: folder.split("/").pop() ?? folder,
  state: "ready",
  exam: null,
  goal: null,
  days_ago: null,
  due: 0,
  sitting: null,
  ...more,
});

function library(): Card[] {
  return folders.map((folder) =>
    folder === FOLDER
      ? card(folder, { goal: GOAL, days_ago: 2, sitting })
      : folder.endsWith("Linear-Algebra")
        ? card(folder, { goal: "Diagonalising a matrix with a repeated eigenvalue", days_ago: 1 })
        : card(folder, { state: "empty" }),
  );
}

function runtime(): RuntimeSetup {
  const program = (version: string) => ({ shown_path: "~/.local/bin/magnesium", version });
  const bundled = program("0.3.0+4f1c2ad9e0b7");
  if (has("setup-replace")) return { state: "different", installed: program("0.2.0"), bundled, installed_now: false, message: null };
  if (has("setup-replace-newer")) return { state: "different", installed: program("0.4.1"), bundled, installed_now: false, message: null };
  if (has("setup-too-old")) {
    return {
      state: "too_old",
      installed: program("0.2.0"),
      bundled,
      installed_now: false,
      message: "The magnesium program on this Mac, version 0.2.0, is older than this window needs. Replace it with the copy inside this app, version 0.3.0. Until then no lesson starts.",
    };
  }
  return { state: "ready", installed: bundled, bundled, installed_now: firstOpen, message: null };
}

function account(): Account {
  const base: Account = { name: "Claude Code", installed: true, signed_in: true, paid_with: "plan", detail: "your Claude Max plan", problem: null, install_page: null };
  if (has("setup-no-claude")) {
    return { ...base, installed: false, signed_in: false, paid_with: null, detail: null, problem: "Claude Code is not on this Mac, or the window cannot find it.", install_page: "https://code.claude.com/docs/en/setup" };
  }
  if (!signedIn) return { ...base, signed_in: false, paid_with: null, detail: null, problem: null };
  if (payment === "api_key") return { ...base, paid_with: "api_key", detail: "your Anthropic Console sign-in, per use" };
  return base;
}

const setup = (): Setup => ({ runtime: runtime(), account: account(), payment, permissions });

function savedTurns(folder: string | null = open, session = "demo"): Turn[] {
  if (folder !== FOLDER || firstOpen) return [];
  const noted = (task: string | null, posed = false) => ({ noted: true, task, posed });
  if (session === "demo-0") {
    const at = Date.now() - 5 * DAY_MS;
    const RECIPROCAL = "Take the reciprocal of both sides.";
    return [
      { session, ms: at, learner: "Let's work on taking reciprocals of the rate equation.", tutor: `Start from $v = \\frac{V_{max}[S]}{K_m + [S]}$. ${RECIPROCAL}`, interrupted: false, ...noted(RECIPROCAL, true) },
      { session, ms: at + 60_000, learner: "1/v = (K_m + [S]) / (V_max [S])", tutor: "Right. Split the fraction and you have a straight line in $\\frac{1}{[S]}$.", interrupted: false, signals: { answer: true }, ...noted(null) },
    ];
  }
  const at = Date.now() - (week ? 7 : 2) * 86_400_000;
  const turn = (n: number, learner: string, tutor: string, more: Partial<Turn> = {}): Turn => ({ session: "demo", ms: at + n * 60_000, learner, tutor, interrupted: false, ...more });
  const FORM = "Write $\\frac{1}{v}$ in terms of $\\frac{1}{[S]}$.";
  const turns = [
    turn(0, "I'm back. Let's continue.", `Last time ended at the rate equation. Take reciprocals of both sides and see what kind of line it gives.\n\n${FORM}`, noted(FORM, true)),
    turn(1, "1/v = (K_m/V_max)(1/[S]) + 1/V_max", "Right, and that is the whole of the Lineweaver–Burk form: a straight line, slope $\\frac{K_m}{V_{max}}$, intercept $\\frac{1}{V_{max}}$.", { signals: { answer: true }, ...noted(null) }),
  ];
  if (has("reopen")) turns.push(turn(2, "I'm back. Let's continue. I stopped at: step 3, what the y-intercept gives", OPENING, noted(VMAX_TASK, true)));
  if (week) {
    turns.push(
      turn(2, "I'm back. Let's continue. I stopped at: step 3, what the y-intercept gives", OPENING, noted(VMAX_TASK, true)),
      turn(3, "V_max = 4 µM/s", RIGHT, { signals: { answer: true }, ...noted(KM_TASK, true) }),
      turn(4, "I skipped three days and the midterm moved, change the plan", demoBaseReply("change the plan") ?? "", noted(KM_TASK)),
    );
  }
  return turns;
}

function keptMarks(): Mark[] {
  const minute = (ms: number) => {
    const d = new Date(ms);
    const pad = (n: number) => String(n).padStart(2, "0");
    return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
  };
  return ["demo", "demo-0"].flatMap((session) =>
    savedTurns(FOLDER, session)
      .filter((turn) => turn.signals?.answer)
      .map((turn, n) => ({ id: `k-${session}-${n}`, at: minute(turn.ms), label: n === 0 ? "taking reciprocals of the rate equation" : "reading $V_{max}$ from the y-intercept", mark: "right", help: "none", cold: true, paper: null })),
  );
}

let emit: (event: AgentEvent) => void = () => {};
let openTask: string | null = null;
let replying = false;
let unopenedSaid = false;
let holdRelease: (() => void) | null = null;

export const STREAM_ASK = "stream the fixed reply";
export const STREAM_PIECES = 50;
export const STREAM_REPLY = [
  "## Reading the plot",
  "A Lineweaver–Burk plot puts $1/v$ against $1/[S]$, so the rate equation becomes a straight line.",
  "Start from the rate equation and take reciprocals of both sides:",
  "$$\\begin{aligned}\nv &= \\frac{V_{max}[S]}{K_m + [S]} \\\\\n\\frac{1}{v} &= \\frac{K_m + [S]}{V_{max}[S]} \\\\\n\\frac{1}{v} &= \\frac{K_m}{V_{max}} \\cdot \\frac{1}{[S]} + \\frac{1}{V_{max}}\n\\end{aligned}$$",
  "Three things can be read straight off the line:",
  "1. The **y-intercept** is $1/V_{max}$.\n2. The **slope** is $K_m/V_{max}$.\n3. The **x-intercept** is $-1/K_m$, where $1/v = 0$.",
  "| Read from the plot | Equals | So |\n|---|---|---|\n| y-intercept $0.25$ | $1/V_{max}$ | $V_{max} = 4$ |\n| slope $0.5$ | $K_m/V_{max}$ | $K_m = 2$ |",
  "> A competitive inhibitor changes the slope and leaves the y-intercept where it was.",
  "With an inhibitor the slope is multiplied by a factor $\\alpha$:",
  "\\[\n\\alpha = 1 + \\frac{[I]}{K_i}\n\\]",
  "```text\nslope      = Km / Vmax\ny-intercept = 1 / Vmax\n```",
  "### Now you",
  "A plot has y-intercept $0.2$ and slope $0.8$. Find $V_{max}$ and $K_m$, and say which one an uncompetitive inhibitor would change.",
].join("\n\n");

function inPieces(text: string, count: number): string[] {
  const size = Math.ceil(text.length / count);
  return text.match(new RegExp(`[\\s\\S]{1,${size}}`, "g")) ?? [];
}

async function reply(text: string, after?: () => void, hold = false, count?: number) {
  replying = true;
  emit({ type: "turn_started" });
  await wait(has("working") ? 400 : 160);
  if (has("working")) {
    emit({ type: "working", doing: "searching your material" });
    await new Promise<void>(() => {});
  }
  let shown = "";
  const pieces = count ? inPieces(text, count) : (text.match(/[\s\S]{1,14}/g) ?? []);
  for (let i = 0; i < pieces.length; i++) {
    if (hold && i === Math.floor(pieces.length * 0.55)) await new Promise<void>((done) => (holdRelease = done));
    shown += pieces[i];
    emit({ type: "text_delta", text: pieces[i] });
    await wait(count ? 50 : 8);
  }
  emit({ type: "text_done", text: shown });
  emit({ type: "turn_ended", ok: true, interrupted: false, error: null });
  replying = false;
  if (has("record-unopened", "record-unopened-usual") && !unopenedSaid) {
    unopenedSaid = true;
    const unopened = "This lesson started without opening your record, so its answers may not be marked.";
    emit(
      has("record-unopened")
        ? { type: "notice", kind: "record_unopened_at_effort", text: `${unopened} It ran at low effort.` }
        : { type: "notice", kind: "record_unopened", text: `${unopened} It ran on Haiku 5.5 at Claude Code’s usual effort.` },
    );
  }
  const posed = TASKS.find((each) => text.trim().endsWith(each)) ?? null;
  if (posed) openTask = posed;
  emit({ type: "open_task", task: openTask, posed: posed !== null, ...(openTask && has("check") ? { check: true } : {}) });
  window.setTimeout(() => emit({ type: "settled" }), 500);
  after?.();
}

function answerReply(text: string): { words: string; mark: Mark["mark"] | null } {
  const lower = text.toLowerCase().replace(/\s+/g, "");
  if (task === "vmax") {
    if (/=?4/.test(lower) && !lower.includes("0.25")) {
      task = "km";
      return { words: RIGHT, mark: "right" };
    }
    task = "km";
    return { words: WRONG, mark: "wrong" };
  }
  if (/2/.test(lower)) return { words: KM_RIGHT, mark: "right" };
  return { words: `Not quite: multiply the slope by $V_{max}$. $K_m = 0.5 \\times 4$.\n\n${KM_TASK}`, mark: "wrong" };
}

async function respond(text: string, signals?: Signals) {
  if (text.trim() === STREAM_ASK) return reply(STREAM_REPLY, undefined, false, STREAM_PIECES);
  const lower = text.toLowerCase();
  const base = demoBaseReply(text);
  if (lower.includes("into my plan")) {
    emit({ type: "turn_started" });
    if (has("permission-command"))
      emit({
        type: "permission",
        id: "p1",
        title: "The tutor asks to run a command",
        detail: "Build the lab report as a PDF",
        exact: "latexmk -pdf Study/midterm-1/lab-report.tex",
        can_always: true,
        always: "Always allow latexmk commands",
      });
    else if (has("permission-unknown"))
      emit({
        type: "permission",
        id: "p1",
        title: "The tutor asks to use a tool this window doesn’t know",
        detail: "Adds an event to your calendar",
        exact: 'create_event {"title":"Lab report due","date":"2026-11-20"}',
        can_always: false,
      });
    else emit({ type: "permission", id: "p1", title: "The tutor asks to change your plan", detail: "Midterm 1", can_always: true, always: "Allow changes to files this session" });
    return;
  }
  if (lower.includes("nomodel")) {
    emit({ type: "turn_started" });
    emit({ type: "notice", kind: "model_unavailable", text: "Opus 4.6 isn’t available to you. Pick another model, then send your message again." });
    emit({ type: "turn_ended", ok: false, interrupted: false, error: null });
    return;
  }
  if (text.trim() === STUCK.hint) {
    helpAsked = true;
    return reply(HINT);
  }
  if (text.trim() === STUCK.lost) {
    helpAsked = true;
    return reply(LOST);
  }
  if (text.trim() === STUCK.unknown) {
    await reply(`That's fine. The slope is $\\frac{K_m}{V_{max}}$, so $K_m = 0.5 \\times 4 = 2$ µM.\n\n${KM_TASK.replace("0.5", "0.25")}`);
    return addMark("declined");
  }
  if (lower.includes("back to")) return reply(BACK_TO());
  if (base) return reply(base, () => demoAfterTurn(text, emit), holdStream && lower.includes("change the plan"));
  if (demoMayMark(text) && (signals?.answer || (/\d/.test(text) && !text.trim().endsWith("?")))) {
    const { words, mark } = answerReply(text);
    await reply(words);
    if (mark) addMark(mark);
    return;
  }
  return reply(`You said: ${text}\n\nYour task is still open when you want it.`);
}

function demoReceipt(): { receipt?: string } {
  if (task !== "km") return {};
  const days = Math.max(1, Math.round((Date.now() - new Date(2026, 10, 5, 12).getTime()) / 86_400_000));
  return { receipt: `Not right on Thu 5 Nov: reading $V_{max}$ from the y-intercept. It held through the ${days === 1 ? "day" : `${days} days`} since you last answered it.` };
}

function addMark(mark: Mark["mark"]) {
  window.setTimeout(() => {
    markCount += 1;
    const row: Mark = {
      id: `m${markCount}:item`,
      at: new Date().toISOString().slice(0, 16).replace("T", " "),
      label: task === "km" ? "reading $V_{max}$ from the y-intercept" : "reading $K_m$ from the slope",
      mark,
      help: helpAsked ? "hint" : "none",
      cold: !helpAsked,
      record: true,
      paper: null,
      ...(mark === "right" && !helpAsked && !marks.some((kept) => kept.pass && kept.label === (task === "km" ? "reading $V_{max}$ from the y-intercept" : "reading $K_m$ from the slope")) ? { pass: 1, needed: 2, next_day: dayFromNow(1), ...demoReceipt() } : {}),
    };
    helpAsked = false;
    marks.push(row);
    demoMarked(row, emit);
  }, 220);
}

export function demoCore(): Core {
  const plan = (folder?: string) => {
    if ((folder ?? open) !== FOLDER) return { target: null, title: null, exam_date: null, goal: null, steps: [], items: [], text: null, path: null, changed_ms: null };
    const kept = demoPlan();
    const steps = task === "km" ? kept.steps.map((step, at) => ({ ...step, status: at < 3 ? "done" : at === 3 ? "doing" : "todo" })) : kept.steps;
    return { ...kept, goal: GOAL, steps };
  };
  const workspaces = (): Workspace[] =>
    folders
      .map((folder) => ({ folder, name: folder.split("/").pop() ?? folder, opened_ms: openedMs[folder] ?? null, latest: sessionsOf(folder)[0] ?? null }))
      .sort((a, b) => (b.opened_ms ?? 0) - (a.opened_ms ?? 0));
  return {
    initialFolder: async () => null,
    recent: async () => [...folders],
    library: async () => library(),
    workspaces: async () => workspaces(),
    forgetFolder: async (path) => {
      folders = folders.filter((folder) => folder !== path);
    },
    findFolders: async () => 0,
    activity: async () => ({ today: "2026-11-12", days: [], run: 0, studied_today: false }),
    pickFolder: async () => FOLDER,
    pickFiles: async () => ["/Users/you/Desktop/working.jpg"],
    pickMaterial: async () => ["/Users/you/Downloads/Week 5 slides.pdf"],
    pickNewFolder: async () => null,
    openFolder: async (path) => {
      open = path;
      if (!folders.includes(path)) folders = [path, ...folders];
      return home();
    },
    visitFolder: async (path) => {
      if (!folders.includes(path)) folders = [path, ...folders];
      return home(path);
    },
    newFolder: async (path) => {
      open = path;
      return home();
    },
    home: async (folder) => home(folder ?? open),
    setUp: async (folder) => {
      notSetUp = false;
      return home(folder ?? open);
    },
    upgradeFolder: async (folder) => {
      upgraded = true;
      return home(folder ?? open);
    },
    setup: async () => setup(),
    replaceRuntime: async () => runtime(),
    keepRuntime: async () => runtime(),
    account: async () => account(),
    setPayment: async (chosen) => {
      payment = chosen;
      return account();
    },
    setPermissions: async (chosen) => {
      permissions = chosen;
    },
    engine: async () => ({ chosen: engineChosen, conversation: engineChosen }),
    models: async () => modelChoice(),
    askModels: async () => {
      await wait(has("model-asking") ? 600_000 : 400);
      if (!modelsFailed) {
        modelsNone = false;
        pick ??= { model: "claude-opus-5-5", name: "Opus 5.5" };
      }
      return modelChoice();
    },
    setPick: async (model, effort) => {
      const row = MODEL_LIST.find((m) => m.value === model || m.resolved === model);
      pick = { model: row?.resolved ?? model, name: row?.name ?? pick?.name, ...(effort ? { effort } : {}) };
      return modelChoice();
    },
    sessionModels: async (at) => sessionChoice(at),
    setSessionModel: async (at, model, effort) => {
      await wait(120);
      if (has("model-lesson-refused") && at.live) throw new Error("Claude Code did not change the model: Model 'claude-opus-4-6' not found.");
      const row = MODEL_LIST.find((m) => m.value === model || m.resolved === model);
      pick = { model: row?.resolved ?? model, name: row?.name ?? pick?.name, ...(effort ? { effort } : {}) };
      const key = onKey(at);
      if (key) sessionsOn[key] = { model: pick.model, ...(effort ? { effort } : {}) };
      return sessionChoice(at);
    },
    setEngine: async (chosen) => {
      engineChosen = chosen;
      return { chosen, conversation: null };
    },
    signIn: async () => {
      signedIn = true;
    },
    about: async () => ({ version: "0.3.0", commit: "4f1c2ad9e0b7" }),
    showWindow: async () => {},
    firstFrame: async () => {},
    closeWindow: async () => {},
    visualMemory: async () => null,
    turns: async () => savedTurns(),
    lessons: async (folder) => sessionsOf(folder),
    lessonPage: async (folder, session, before, limit) => pageOf(savedTurns(folder, session), before, limit),
    touchSession: async () => {},
    renameSession: async () => {},
    shareFile: async () => {
      throw new Error("Sharing works in the window on the Mac, not in this demo.");
    },
    openSession: async (resume, where): Promise<Opened> => {
      if (where?.folder) open = where.folder;
      return { resumed: resume, turns: resume ? savedTurns(open, where?.session ?? "demo") : [], engine: engineChosen };
    },
    send: async (text, signals) => {
      void respond(text, signals);
    },
    sendNewLesson: async (goal) => {
      if (/^(I'm back|No checks|Let's work on)/.test(goal)) void reply(week ? WEEK_OPENING : OPENING);
      else if (posesHomeCheck && goal === CHECKS_WORDS) void reply(`Quick check 1: ${HOME_CHECK}`, undefined, false, 24);
      else void respond(goal);
    },
    sendShown: async (shown) => {
      void reply(`Marking ${shown.slice(0, 40)}…`);
    },
    interrupt: async () => {
      if (replying) emit({ type: "turn_ended", ok: true, interrupted: true, error: null });
      replying = false;
    },
    decide: async () => {
      void reply("Thank you. The plan is changed.");
    },
    answer: async () => {},
    stop: async (line) => {
      stoppedAt = line;
    },
    plan: async (folder) => plan(folder),
    setBlockMinutes: async () => {},
    attach: async (path, group) => `Study/handed-in/${group}/2026-11-12/${path.split("/").pop()}`,
    attachBytes: async (name, _bytes, group) => `Study/handed-in/${group}/2026-11-12/${name}`,
    cameraDevices: async () => [],
    takePhoto: async () => [],
    onPhotos: async () => () => {},
    addMaterial: async (paths): Promise<Added> => {
      const names = paths.map((path) => path.split("/").pop() ?? path);
      materialNames = [...names, ...materialNames];
      return { saved: names.map((name) => `Study/materials/${name}`), keys: 0, lines: [`Added ${names.join(", ")} to the material. The tutor's search can read it.`] };
    },
    addPastedText: async (): Promise<Added> => ({ saved: ["Study/materials/Pasted text 10.41.txt"], keys: 0, lines: ["Kept the pasted text with the material."] }),
    materialList: async () => ({ names: materialNames, files: materialNames.length + 4, keys: 1 }),
    marks: async () => [...keptMarks(), ...marks],
    strike: async (_folder, session, answer, struck) => {
      for (const mark of marks) if (mark.id.split(":")[0] === answer) mark.struck = struck;
      return { session, marks: [...keptMarks(), ...marks.map((mark) => ({ ...mark }))], task: { task: openTask } };
    },
    courseMap: async () => null,
    strikeLine: async () => {},
    standing: async (_folder, change) => requested(change),
    loggedMessage: async () => Promise.reject(new Error("that message is not in this folder’s log")),
    answersOnly: async () => has("answers-only"),
    onDrop: async () => () => {},
    source: async (path): Promise<Source> => {
      if (/key|solution/i.test(path)) throw new Error("That looks like an answer key, so the window does not open it.");
      return { name: path.split("/").pop() ?? path, kind: path.endsWith(".pdf") ? "pdf" : "text", text: path.endsWith(".pdf") ? null : "Notes.", truncated: false, image: null };
    },
    sourcePdf: async () => tinyPdf(["The rate equation", "Where the line meets the y-axis: 1/Vmax", "The slope: Km/Vmax"]).buffer as ArrayBuffer,
    openFile: async () => {},
    openUrl: async () => {},
    image: async () => "",
    paperStart: async (paper, minutes) => {
      sitting = { target: paper.target, name: paper.name, path: paper.path, minutes, started_ms: Date.now() };
      return sitting;
    },
    paperEnd: async (files) => {
      sitting = null;
      return files.length > 0 ? { shown: `Mark my Paper B. My work: ${files.join(", ")}`, sent: "Mark my Paper B." } : null;
    },
    windowState: async () => null,
    setWindowState: async () => {},
    setMenu: async () => {},
    onMenu: async () => () => {},
    onEvent: async (handler) => {
      emit = handler;
      return () => {
        emit = () => {};
      };
    },
    selftest: async () => false,
    selftestReport: async () => {},
    glassState: async () => ({ can: false, liquid: false, reduce: false }),
    setGlass: async () => {},
  };
}

async function settle(ms = 500) {
  await wait(120);
  while (replying) await wait(40);
  await wait(ms);
}

const session = (actions: Actions) => {
  const handle = actions.session();
  if (!handle) throw new Error("no session is in front");
  return handle;
};

async function lesson(actions: Actions) {
  actions.continueRecent();
  for (let n = 0; n < 60 && !actions.session(); n++) await wait(50);
  await settle();
}

async function answered(actions: Actions) {
  await lesson(actions);
  await session(actions).say("$V_{max}$ = 4 µM/s", "answer");
  await settle(700);
}

async function changed(actions: Actions, hold = false) {
  await answered(actions);
  await session(actions).say("I skipped three days and the midterm moved, change the plan");
  if (!hold) await settle(700);
  else await wait(500);
}

async function offPlan(actions: Actions) {
  await changed(actions);
  await session(actions).say("By the way, why do some courses use a Hanes–Woolf plot instead?");
  await settle();
}

function dayFromNow(days: number): string {
  const date = new Date();
  date.setDate(date.getDate() + days);
  return `${date.getFullYear()}-${String(date.getMonth() + 1).padStart(2, "0")}-${String(date.getDate()).padStart(2, "0")}`;
}

export async function startFromAddress(actions: Actions): Promise<void> {
  await wait(60);
  switch (state) {
    case "s2-start":
    case "s5-week-next":
      return lesson(actions);
    case "s2-answer":
    case "narrow-lesson":
      return answered(actions);
    case "panel":
      await answered(actions);
      return actions.run("plan");
    case "panel-changed":
      await changed(actions);
      return actions.run("plan");
    case "help-row":
      return lesson(actions);
    case "symbols":
      await lesson(actions);
      actions.run("symbols");
      return;
    case "attach":
      await lesson(actions);
      actions.run("attach");
      return wait(200);
    case "settings":
      return actions.run("settings");
    case "settings-keys":
      return actions.run("keys-help");
    case "settings-colour":
      actions.run("settings");
      await wait(150);
      document.querySelector<HTMLElement>("[data-drive='colour-ink-light']")?.click();
      await wait(100);
      document.querySelector<HTMLElement>(".colour-picker")?.scrollIntoView({ block: "center" });
      return wait(100);
    case "material":
      actions.goWorkspace(FOLDER);
      await wait(300);
      document.querySelector<HTMLElement>("[data-drive='material']")?.click();
      await wait(50);
      document.querySelector<HTMLElement>(".file-row")?.click();
      return wait(400);
    case "workspace":
      return actions.goWorkspace(FOLDER);
    case "new-session":
    case "model-first-run":
    case "model-failed":
    case "model-not-offered":
      actions.newSession(FOLDER);
      return wait(300);
    case "model-list":
    case "model-effort":
    case "model-older":
    case "model-list-first-run":
    case "model-list-failed":
    case "model-list-waiting":
    case "model-asking":
      actions.newSession(FOLDER);
      await wait(300);
      await modelListOpen();
      if (has("model-older")) document.querySelector<HTMLElement>("[data-drive='model-older']")?.click();
      return wait(150);
    case "first-more":
      actions.newSession(FOLDER);
      await wait(300);
      document.querySelector<HTMLElement>(".line.lesson [data-drive='more']")?.click();
      return wait(150);
    case "line-stuck":
    case "line-stuck-typing":
      await answered(actions);
      if (has("line-stuck-typing")) {
        const field = document.querySelector<HTMLElement>(".line.lesson [data-drive='composer']");
        if (field) {
          boxOf(field)!.put("Kₘ = 4 × 0.5 =");
        }
        await wait(100);
      }
      document.querySelector<HTMLElement>(".line.lesson [data-drive='stuck']")?.click();
      return wait(150);
    case "line-more-typing": {
      await answered(actions);
      const field = document.querySelector<HTMLElement>(".line.lesson [data-drive='composer']");
      if (field) {
        boxOf(field)!.put("Kₘ = 4 × 0.5 =");
      }
      await wait(100);
      document.querySelector<HTMLElement>(".line.lesson [data-drive='more']")?.click();
      return wait(150);
    }
    case "line-more":
    case "model-lesson-word":
      await answered(actions);
      document.querySelector<HTMLElement>(".line.lesson [data-drive='more']")?.click();
      return wait(150);
    case "model-lesson":
    case "model-lesson-effort":
    case "model-lesson-refused":
      await answered(actions);
      await wait(200);
      await modelListOpen();
      if (has("model-lesson-effort")) {
        document.querySelector<HTMLElement>("[data-drive='model-effort'][data-level='high']")?.click();
        await wait(300);
      }
      if (has("model-lesson-refused")) {
        document.querySelector<HTMLElement>("[data-drive='model-row'][data-value='claude-opus-4-6']")?.click();
        document.querySelector<HTMLElement>("[data-drive='model-older']")?.click();
        await wait(150);
        document.querySelector<HTMLElement>("[data-drive='model-row'][data-value='claude-opus-4-6']")?.click();
        await wait(400);
      }
      return wait(150);
    case "record-unopened":
    case "record-unopened-usual":
      actions.newSession(FOLDER, { kind: "start" });
      await wait(200);
      return settle();
    case "new-session-start":
      actions.newSession(FOLDER, { kind: "start" });
      await wait(200);
      return settle();
    case "paper":
    case "paper-last":
    case "paper-over":
    case "paper-hours":
    case "paper-days":
    case "paper-long":
      return actions.goWorkspace(FOLDER);
    case "upgrade":
      return actions.goWorkspace(FOLDER);
    case "session-earlier":
    case "answers-only":
      actions.openSession(FOLDER, "demo-0", "Taking reciprocals of the rate equation");
      return wait(300);
    case "tabs":
      await answered(actions);
      actions.openSession(FOLDER, "demo-0", "Taking reciprocals of the rate equation");
      await wait(200);
      actions.run("settings");
      return actions.run("tab", actions.tabs()[1].key);
    case "source":
      actions.newSession(FOLDER, { kind: "start" });
      await wait(200);
      await settle();
      await session(actions).say("V_max = 4 µM/s", "answer");
      await settle(700);
      document.querySelector<HTMLElement>(".tutor a.source[href*='Week']")?.click();
      return wait(300);
    case "s3-before":
      return changed(actions, true);
    case "s3-after":
      return changed(actions);
    case "s4-offplan":
      return offPlan(actions);
    case "s4-return":
      await offPlan(actions);
      await session(actions).say("OK, back to the task");
      return settle();
    case "working":
      await lesson(actions);
      void session(actions).say("Why is the intercept the reciprocal?");
      return wait(900);
    case "permission":
    case "permission-command":
    case "permission-unknown":
      await lesson(actions);
      await session(actions).say("Can you write the lab report into my plan for Friday?");
      return;
    case "model-unavailable":
      await lesson(actions);
      await session(actions).say("NOMODEL Why is the intercept the reciprocal?");
      return wait(200);
    case "not-set-up":
      return actions.goWorkspace(FOLDER);
    case "commands":
      return actions.run("commands");
    case "switch":
      actions.run("commands");
      await wait(80);
      document.querySelector<HTMLElement>("[data-drive='command-switch']")?.click();
      return;
    default:
      return;
  }
}

export function releaseStream(): void {
  holdRelease?.();
}
