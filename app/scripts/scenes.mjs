import assert from "node:assert/strict";
import { setTimeout as sleep } from "node:timers/promises";

const FOLDER = "/Users/you/Study/Biochemistry";
const DAY = 86_400_000;
const ago = (days, minutes = 0) => Date.now() - days * DAY + minutes * 60_000;
const day = (ms) => new Date(ms - new Date(ms).getTimezoneOffset() * 60_000).toISOString();

const VMAX = "A Lineweaver-Burk line meets the y-axis at $0.25$ s/µM. What is $V_{max}$, with its units?";
const KM = "A Lineweaver-Burk line meets the y-axis at $0.25$ s/µM, so $V_{max} = 4$ µM/s, and its slope is $0.5$ s. What is $K_m$?";
const FORM = "Write $\\frac{1}{v}$ in terms of $\\frac{1}{[S]}$.";
const RECIPROCAL = "Take the reciprocal of both sides.";
const OPENING = `You had the reciprocal form last time:

$$\\frac{1}{v} = \\frac{K_m}{V_{max}}\\cdot\\frac{1}{[S]} + \\frac{1}{V_{max}}$$

It is a straight line in $\\frac{1}{[S]}$, so each part of the line means something. Where it meets the y-axis, $\\frac{1}{[S]} = 0$, and what is left is $\\frac{1}{V_{max}}$ (see [Week 4 slides, p. 12](Study/materials/Week%204%20slides.pdf#page=1)).

${VMAX}`;
const RIGHT = `Yes. The intercept is $\\frac{1}{V_{max}}$, so $V_{max} = \\frac{1}{0.25} = 4$ µM/s; the units come from taking the reciprocal of s/µM.

The slope is the other half of the line. It is $\\frac{K_m}{V_{max}}$, so it carries both constants at once.

${KM}`;
const CHANGED = `Done. Midterm 1 is now on Tue 24 Nov, and Paper B moves after the cold redos so the redos come first.

Nothing is lost by the days off: the plan starts from where you are. Your open task is still here when you want it.`;
const ASIDE = `Good question, and it is not on this plan, so nothing here is marked. A Hanes–Woolf plot puts $[S]/v$ against $[S]$; its slope is $1/V_{max}$ and its x-intercept is $-K_m$. It spreads the points more evenly than Lineweaver–Burk, which is why some courses prefer it.

Say when you want to go back to the task.`;
const BACK = "Back to it. You were on step 3.\n\n**Task.** The line meets the y-axis at $0.25$ s/µM. What is $V_{max}$, with its units?";

const turn = (session, ms, learner, tutor, task, answer = false) => ({
  session,
  ms,
  learner,
  tutor,
  interrupted: false,
  noted: true,
  task,
  posed: task !== null && tutor.endsWith(task),
  signals: answer ? { answer: true } : null,
});
const reciprocals = [
  turn("demo-0", ago(5), "Let's work on taking reciprocals of the rate equation.", `Start from $v = \\frac{V_{max}[S]}{K_m + [S]}$. ${RECIPROCAL}`, RECIPROCAL),
  turn("demo-0", ago(5, 1), "1/v = (K_m + [S]) / (V_max [S])", "Right. Split the fraction and you have a straight line in $\\frac{1}{[S]}$.", null, true),
];
const plot = [
  turn("demo", ago(2), "I'm back. Let's continue.", `Last time ended at the rate equation. Take reciprocals of both sides and see what kind of line it gives.\n\n${FORM}`, FORM),
  turn("demo", ago(2, 1), "1/v = (K_m/V_max)(1/[S]) + 1/V_max", "Right, and that is the whole of the Lineweaver–Burk form: a straight line, slope $\\frac{K_m}{V_{max}}$, intercept $\\frac{1}{V_{max}}$.", null, true),
];
const page = (turns, from = 0) => {
  const { task } = turns.at(-1) ?? { task: null };
  return { from, turns, last_noted: { task } };
};
const LONG = Array.from({ length: 60 }, (_, n) => turn("demo", ago(2, n), `Question ${n}`, Array(4 + (n % 5) * 3).fill(OPENING).join("\n\n"), null));
const longPage = ({ before, limit }) => {
  const end = before ? LONG.findIndex(({ ms }) => ms === before) : LONG.length;
  const from = Math.max(0, end - limit);
  return { ...page(LONG.slice(from, end), from), before_ms: LONG[from - 1]?.ms };
};
const markOf = ({ ms, session }, more = {}) => ({
  id: `${session}-${ms}`,
  at: day(ms).slice(0, 16).replace("T", " "),
  label: "taking reciprocals of the rate equation",
  mark: "right",
  help: "none",
  cold: true,
  paper: null,
  ...more,
});

const efforts = ["low", "medium", "high", "xhigh", "max"];
const model = (value, resolved, name, description, more = {}) => ({ value, resolved, name, description, efforts, current: true, ...more });
const MODELS = [
  model("default", "claude-opus-5-5", "Default (recommended)", "Use the default model (currently Opus 5.5)"),
  model("opus", "claude-opus-5-5", "Opus 5.5", "Best for everyday, complex tasks"),
  model("fable", "claude-fable-5-2", "Fable 5.2", "Most capable for your hardest and longest-running tasks"),
  model("sonnet", "claude-sonnet-5-5", "Sonnet 5.5", "Efficient for routine tasks"),
  model("haiku", "claude-haiku-5-5", "Haiku 5.5", "Fastest for quick answers", { efforts: efforts.slice(0, 3) }),
  model("claude-fable-5-1", "claude-fable-5-1", "Fable 5.1", "Newer version available · select fable for Fable 5.2", { current: false }),
  model("claude-opus-4-6", "claude-opus-4-6", "Opus 4.6", "Newer version available · select opus for Opus 5.5", { current: false }),
];
const fable = { model: "claude-fable-5-2", name: "Fable 5.2" };
const sonnet = { model: "claude-sonnet-5-5", name: "Sonnet 5.5", effort: "low" };
const choice = (pick, { models = MODELS, failed = false, ...more } = {}) => ({ provider: "claude", catalogs: { claude: { models, failed } }, pick, not_offered: false, waiting: [], ...more });
const runningOn = (pick, more) => ({ session_models: () => choice(pick, { ...more, on: pick && { ...pick, live: true } }) });

const paper = (name, sat) => ({ target: "midterm-1", name, path: `Study/midterm-1/papers/${name}.pdf`, minutes: 50, sat });
const plan = (exam_date, names) => ({
  title: "Midterm 1",
  exam_date,
  items: names.map((title, at) => ({ id: title, title, status: at === 0 ? "done" : "todo", solutions_given: at < 2 ? 2 - at : 0 })),
  text: `# Midterm 1: study plan\n\n| # | Block |\n|---|---|\n${names.map((title, at) => `| ${at + 1} | ${title} |\n`).join("")}`,
});
const REPAIR = "Repair: reading $V_{max}$ and $K_m$";
const PLANNED = plan("2026-11-17", ["Diagnostic paper", REPAIR, "Paper B", "Cold redos of the gap log", "Paper C"]);
const MOVED = plan("2026-11-24", ["Diagnostic paper", REPAIR, "Cold redos of the gap log", "Paper B", "Paper C"]);

export const pdf = (lines, squares) => {
  const own = 4 + lines.length * 2;
  const pages = lines.map((line, n) => {
    const words = `BT /F1 30 Tf 60 700 Td (Week 4 slides) Tj ET BT /F1 22 Tf 60 640 Td (${line}) Tj ET${squares ? " BT /F2 100 Tf 60 500 Td (n) Tj ET" : ""}`;
    return `${4 + n * 2} 0 obj <</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents ${5 + n * 2} 0 R/Resources<</Font<</F1 3 0 R/F2 ${own} 0 R>>>>>> endobj\n${5 + n * 2} 0 obj <</Length ${words.length}>> stream\n${words}\nendstream endobj\n`;
  });
  if (squares) {
    const font = squares.toString("hex");
    pages.push(
      `${own} 0 obj <</Type/Font/Subtype/Type1/BaseFont/AAAAAA+Squares/FirstChar 110/LastChar 110/Widths[761]/Encoding<</Differences[110/a73]>>/FontDescriptor ${own + 1} 0 R>> endobj\n`,
      `${own + 1} 0 obj <</Type/FontDescriptor/FontName/AAAAAA+Squares/Flags 4/FontFile3 ${own + 2} 0 R>> endobj\n`,
      `${own + 2} 0 obj <</Subtype/Type1C/Filter/ASCIIHexDecode/Length ${font.length}>> stream\n${font}\nendstream endobj\n`,
    );
  }
  const kids = lines.map((_, n) => `${4 + n * 2} 0 R`).join(" ");
  return `%PDF-1.4\n1 0 obj <</Type/Catalog/Pages 2 0 R>> endobj\n2 0 obj <</Type/Pages/Kids[${kids}]/Count ${lines.length}>> endobj\n3 0 obj <</Type/Font/Subtype/Type1/BaseFont/Helvetica>> endobj\n${pages.join("")}trailer <</Root 1 0 R>>\n%%EOF`;
};

const info = (session, title, opened_ms) => ({ session, title, opened_ms });
const space = (name, opened_ms, latest = null) => ({ folder: `/Users/you/Study/${name}`, name, opened_ms, latest });
const spaces = [
  space("Biochemistry", ago(2), info("demo", "Reading $V_{max}$ and $K_m$ from a Lineweaver–Burk plot", ago(2))),
  space("Linear-Algebra", ago(3), info("la-1", "Diagonalising a matrix with a repeated eigenvalue", ago(3))),
  space("Statistics", ago(12)),
];
const HOME = {
  folder: FOLDER,
  name: "Biochemistry",
  state: "ready",
  message: null,
  checks_due: 0,
  next_up: null,
  papers: [paper("Paper B", false), paper("Paper A", true)],
};
const ACCOUNT = { installed: true, signed_in: true, problem: null };
const SETUP = { runtime: { state: "ready", version: "0.3.0+4f1c2ad9e0b7" }, accounts: { claude: ACCOUNT }, payment: "plan", permissions: "auto" };

const KINETICS = "Study/materials/enzyme-kinetics-notes.md";
const mapItem = (id, parent, title, evidence, more = {}) => ({
  id,
  parent,
  title,
  kind: "idea",
  file: KINETICS,
  anchor_start: 12,
  anchor_end: 30,
  leaf: parent !== null,
  uses: [],
  used_by: [],
  evidence: { answers: 0, passes: 0, shown: 0, due: false, ...evidence },
  ...more,
});
const noticed = (line, saw, words, more = {}) => ({ line, saw, words, day: "2026-11-05", event: `e${line}`, ...more });
const untried = (n, coming_up = null) => ({ item: `q${n}`, title: `Problem ${n}: read $K_m$ from the slope`, idea: null, section: null, file: "Study/materials/Problem set 3.pdf", page: n, coming_up, solution_given: n === 4 });
const MAP = {
  target: "midterm-1",
  label: "Midterm 1",
  files: [{ file: KINETICS }],
  targets: [{ target: "midterm-1", label: "Midterm 1" }, { target: "final", label: "Final" }],
  cuts: [{ ref: "c1", title: "Hanes–Woolf plots", reason: "not on this test", agreed: true }, { ref: "c2", title: "Study/materials/week-9.pdf", reason: null, agreed: false }],
  items: [
    mapItem("w4", null, "Week 4: the Lineweaver–Burk plot"),
    mapItem("recip", "w4", "taking reciprocals of $v = \\frac{V_{max}[S]}{K_m + [S]}$", { answers: 4, passes: 2, helped: 1, missed: 1, last_day: "2026-11-05", due: true, note: "dropped the constant", noticed: [noticed(1, "gap", "why divide by $V_{max}$?"), noticed(2, "used", "split the fraction", { in_an_answer: true, credit: "pass" }), noticed(3, "explained", "the intercept is $1/V_{max}$")] }, { used_by: ["slope"] }),
    mapItem("slope", "w4", "what the slope means", { answers: 1, missed: 1, last_day: "2026-11-05", tests: [{ test: "Paper A", mark: "partly", day: "2026-11-02" }] }, { uses: ["recip", "gone"] }),
    mapItem("inhibit", "w4", "competitive inhibitors", { shown: 2, last_shown_day: "2026-11-05" }),
    mapItem("hill", "w4", "the Hill equation", { choice: "cut" }),
    mapItem("extra", null, "units of $k_{cat}$", {}, { leaf: true, file: null }),
  ],
  carrying: [{ task: "b", title: "Paper B", carries: [{ item: "recip", title: "taking reciprocals" }] }],
  not_tried: { count: 14, planned: true, items: Array.from({ length: 14 }, (_, n) => untried(n + 1, n < 3 ? { n: 2, title: "Paper B" } : null)) },
  noticed_beside: [{ id: "steady-state", title: null, noticed: [noticed(9, "used", "the steady state")] }],
  sureness: [{ said: "sure", parts: 5, right: 4, asked_later: 3, held: 2 }, { said: "guess", parts: 1, right: 0, asked_later: 0, held: 0 }],
  errors: { slips: 1, gaps: 2, unsaid: 1, latest_slips: [{ item: "recip", title: "taking reciprocals", note: "a sign", day: "2026-11-05" }] },
};
const RECORD = {
  course_map: () => MAP,
  marks: () => [1, 2, 3, 4, 5].map((n) => markOf({ ms: ago(n), session: "demo" }, { id: `e${n}:recip`, mark: ["right", "partly", "wrong", "partly", "right"][n - 1] })),
  standing: () => [{ id: "r1", words: "Show me where a formula comes from before we use it", every_course: true, at_ms: ago(3) }, { id: "r2", words: "Units every time", every_course: false, at_ms: ago(1) }],
  logged_message: () => ({ speaker: "learner", text: "why divide by V_max?" }),
};

const windowOf = (...tabs) => ({ window_state: () => ({ tabs, active: tabs.length - 1, panel: false, seen_ms: Date.now() }) });
const homeTab = (folder = null) => ({ key: `home-${folder}`, kind: "home", folder });
const sessionTab = (session, title) => ({ key: session, kind: "session", folder: FOLDER, session, title });
const atHome = windowOf(homeTab());
const inCourse = windowOf(homeTab(FOLDER));
const inLesson = windowOf(homeTab(), sessionTab("demo", "Reading $V_{max}$ and $K_m$ from a Lineweaver–Burk plot"));
const ofThree = windowOf(homeTab(), sessionTab("demo-0", "Taking reciprocals of the rate equation"), sessionTab("demo", "Reading $V_{max}$ and $K_m$ from a Lineweaver–Burk plot"));
const inEarlier = windowOf(homeTab(), sessionTab("demo-0", "Taking reciprocals of the rate equation"));

const COURSE = {
  workspaces: () => spaces,
  home: ({ folder }) => (folder === FOLDER ? HOME : { ...HOME, folder, name: folder.split("/").pop(), papers: [] }),
  setup: () => SETUP,
  ask_models: () => null,
  about: () => ({ version: "0.3.0", commit: "4f1c2ad9e0b7" }),
  lessons: () => [spaces[0].latest, info("demo-0", "Taking reciprocals of the rate equation", ago(5))],
  lesson_page: ({ session }) => page(session === "demo-0" ? reciprocals : plot),
  marks: () => [plot[1], reciprocals[1]].map((each) => markOf(each)),
  plan: () => PLANNED,
  material_list: () => ({ names: ["Week 4 slides.pdf", "enzyme-kinetics-notes.md", "Problem set 3.pdf"], files: 7, keys: 1 }),
  standing: () => [],
  source: () => ({ kind: "pdf", text: null, truncated: false, image: null }),
  source_pdf: () => Buffer.from(pdf(["The rate equation", "Where the line meets the y-axis: 1/Vmax", "The slope: Km/Vmax"])),
  attach: ({ path, group }) => `Study/handed-in/${group}/2026-11-12/${path.split("/").pop()}`,
  "plugin:dialog|open": () => ["/Users/you/Desktop/working.jpg"],
  ...runningOn(fable),
};

const menu = (command) => (on) => on.tell({ event: "menu", payload: { command, arg: null } });
const click = (drive) => (on) => on.click(`[data-drive="${drive}"]`);
const writes =
  (words, reply, { task = null, cut = reply.length, mark } = {}) =>
  async (on) => {
    await on.send(words);
    await on.say({ type: "turn_started" });
    await on.say({ type: "text_delta", text: reply.slice(0, cut) });
    if (cut < reply.length) return;
    await on.say({ type: "text_done", text: reply });
    await on.say({ type: "turn_ended", ok: true, interrupted: false, error: null });
    await on.say({ type: "open_task", task: task !== null && reply.endsWith(task) ? reply : task, posed: task !== null && reply.endsWith(task) });
    await on.say({ type: "settled" });
    if (mark) await on.say({ type: "marked", mark: markOf({ ms: Date.now(), session: "now" }, mark) });
  };
const goesOn = writes("", OPENING, { task: VMAX });
const receipt = "Not right on Thu 5 Nov: reading $V_{max}$ from the y-intercept. It held through the 7 days since you last answered it.";
const answers = writes("V_max = 4 µM/s", RIGHT, { task: KM, mark: { label: "reading $V_{max}$ from the y-intercept", pass: 1, needed: 2, next_day: day(ago(-1)).slice(0, 10), receipt } });
const changes = async (on) => {
  await writes("I skipped three days and the midterm moved, change the plan", CHANGED, { task: KM })(on);
  on.answers.plan = () => MOVED;
  await on.say({ type: "plan_changed" });
};
const asksAside = writes("By the way, why do some courses use a Hanes–Woolf plot instead?", ASIDE, { task: KM });
const asks = (more) => async (on) => {
  await on.send("Can you write the lab report into my plan for Friday?");
  await on.say({ type: "turn_started" });
  await on.say({ type: "permission", id: "p1", exact: null, ...more });
};
const listsModels = [click("more"), click("model")];
const typed = (on) => on.type("Kₘ = 4 × 0.5 =");

const opened = (on) => on.page.locator('.in-front [data-drive="composer"]').waitFor();
const lesson = (...steps) => ({ ...inLesson, steps: [opened, ...steps] });
const answered = (...steps) => lesson(answers, ...steps);
const fresh = (...steps) => ({ ...inCourse, steps: [click("new-session"), ...steps] });
const without = (account) => ({ ...atHome, setup: () => ({ ...SETUP, accounts: { claude: { ...ACCOUNT, signed_in: false, ...account } } }) });
const NO_MODELS = { models: [], failed: true };
const refuses = () => {
  throw "Claude Code did not change the model: Model 'claude-opus-4-6' not found.";
};

const readsBack = (steps) => async ({ page }) => {
  await page.mouse.move(520, 360);
  const { finger, text, worst } = await page.evaluate(async (steps) => {
    const view = document.querySelector(".in-front .surface");
    const drawn = () => new Promise((done) => requestAnimationFrame(() => setTimeout(done)));
    const seen = () => [200, 300, 400, 500].map((y) => document.elementFromPoint(520, y)?.closest(".prose > *, .you")).find(Boolean);
    let [finger, text, worst] = [0, 0, 0];
    for (let n = 0; n < steps + 5; n++) {
      const from = view.scrollTop;
      const held = seen();
      const was = held?.getBoundingClientRect().top;
      if (n < steps) view.scrollBy(0, -120);
      const by = from - view.scrollTop;
      await drawn();
      if (!held) continue;
      finger += by;
      const moved = held.getBoundingClientRect().top - was;
      text += moved;
      worst = Math.max(worst, Math.abs(moved - by));
    }
    return { finger, text, worst };
  }, steps);
  if (Math.abs(text - finger) > 120) throw new Error(`the words moved ${Math.round(text)}px while the reader scrolled ${finger}px`);
  if (worst > 2) throw new Error(`the words were ${Math.round(worst)}px out of place for a moment`);
};
const keepsThePlace = async (on) => {
  await on.page.evaluate(() => {
    const view = document.querySelector(".in-front .surface");
    view.scrollTop = view.scrollHeight - view.clientHeight - 6000;
  });
  await on.page.waitForTimeout(500);
  const top = await on.page.evaluateHandle(() => {
    const line = document.querySelector(".in-front .surface").getBoundingClientRect().top;
    const drawn = [...document.querySelectorAll(".in-front .prose > *")].filter((piece) => piece.checkVisibility({ contentVisibilityAuto: true }));
    const held = drawn.find((piece) => piece.getBoundingClientRect().bottom > line);
    const lesson = document.querySelector(".in-front .now");
    const lengths = new Set();
    new ResizeObserver(() => lengths.add(lesson.offsetHeight)).observe(lesson);
    return { held, was: held.getBoundingClientRect().top, lengths };
  });
  const stayed = async (when) => {
    await on.page.waitForTimeout(1000);
    const moved = await top.evaluate(({ held, was }) => held.getBoundingClientRect().top - was);
    if (Math.abs(moved) > 2) throw new Error(`the words moved ${Math.round(moved)}px ${when}`);
  };
  await menu("plan")(on);
  await stayed("as the plan opened");
  const steps = await top.evaluate(({ lengths }) => lengths.size);
  if (steps > 8) throw new Error(`the page changed length ${steps} times as the plan opened`);
  const tab = (n) => on.page.locator(`[data-drive="tab-${n}"]`).click();
  await tab(2);
  await on.page.evaluate(() => document.documentElement.style.setProperty("--size", "20px"));
  await on.page.waitForTimeout(300);
  await tab(3);
  await stayed("as the text got larger under another tab");
  await readsBack(60)(on);
};

const front = (on, what) => on.page.locator(`.in-front ${what}`);
const line = (on) => front(on, '[data-drive="composer"]');
const inWindow = async (on, what) => {
  const { width, height } = on.page.viewportSize();
  const box = await front(on, what).boundingBox();
  assert.ok(box && box.x >= 0 && box.y >= 0 && box.x + box.width <= width && box.y + box.height <= height, `${what} is out of sight: ${JSON.stringify(box)}`);
};

const failsToStart = async (on) => {
  on.answers.send_new_lesson = async () => {
    await on.say({ type: "ready", session_id: "begun", problems: [], plugin_missing: false });
    await sleep(100);
    throw "The tutor could not be reached.";
  };
  await on.send("the slope of the line");
  await on.page.getByText("could not be reached").waitFor();
  assert.equal(await line(on).innerText(), "the slope of the line", "the words come back to the line");
  let kept = [];
  on.answers.set_window_state = ({ value }) => void (kept = value.tabs);
  await menu("plan")(on);
  await on.page.waitForTimeout(1500);
  assert.equal(kept.at(-1)?.session, null, "the lesson that never began is not kept");
  const again = on.page.waitForRequest((request) => /"cmd":"send/.test(request.postData()));
  await line(on).press("Enter");
  await again;
};
const startsAgainInVain = async (on) => {
  await on.say({ type: "notice", kind: "record_unopened", text: "The record could not be opened." });
  on.answers.open_session = () => {
    throw "Claude Code is not on this Mac.";
  };
  await front(on, '[data-drive="start-again"]').click();
  await on.page.getByText("is not on this Mac").waitFor();
  assert.equal(await front(on, ".turn").count(), 3, "the lesson stays on the page");
};
const refusesWhileBusy = async (on) => {
  const [turns, refused] = [front(on, ".turn"), "The tutor is still answering. Send your message again when it finishes."];
  const before = await turns.count();
  on.answers.send = async () => {
    await on.say({ type: "turn_started" });
    await on.say({ type: "text_delta", text: "The plan is " });
    await sleep(200);
    throw refused;
  };
  await on.send("and the units?");
  await on.page.getByText(refused).waitFor();
  assert.equal(await line(on).innerText(), "and the units?", "the words are back in the box");
  await turns.last().getByText("The plan is").waitFor({ timeout: 1000 });
  await on.say({ type: "text_done", text: "The plan is ready." });
  await on.say({ type: "turn_ended", ok: true, interrupted: false, error: null });
  await on.say({ type: "settled" });
  await turns.last().getByText("The plan is ready.").waitFor();
  assert.deepEqual([await turns.count(), await turns.last().locator(".you").count()], [before + 1, 0], "the reply stands as a turn of its own");
  on.answers.send = () => null;
  const again = on.page.waitForRequest((request) => /"cmd":"send/.test(request.postData()));
  await line(on).press("Enter");
  await again;
};
const startsDuringAReply = async (on) => {
  let opened = 0;
  on.answers.open_session = () => void (opened += 1);
  await on.send("why divide?");
  await on.say({ type: "turn_started" });
  await on.say({ type: "text_delta", text: "Because the line " });
  await menu("new-session")(on);
  await front(on, '[data-drive="start-session"]').click();
  await on.page.getByText("still answering").waitFor();
  assert.equal(opened, 0, "the reply under way keeps the tutor");
};
const drawsDiagrams = async (on) => {
  await on.send("Draw the cycle");
  await on.say({ type: "turn_started" });
  const writes = async (text) => {
    await on.say({ type: "text_delta", text });
    await on.page.waitForTimeout(300);
  };
  for (const text of ["One turn:\n\n```mermaid\ngraph LR\n  E[Enzyme] --> ES[Com", "plex]\n", "  ES --> P[Prod", "uct]\n"]) await writes(text);
  await on.page.waitForTimeout(1500);
  assert.equal(await front(on, ":is(.diagram, .undrawn)").count(), 0, "half a diagram is not drawn");
  await writes("```\n\nThe enzyme ");
  const drawn = await front(on, ".diagram svg").elementHandle();
  await writes("comes back.");
  assert.ok(await drawn.evaluate((svg) => svg.isConnected), "a drawn diagram stays while the reply goes on");
};
const readsUp = async (on) => {
  await on.page.setViewportSize({ width: 1040, height: 520 });
  await front(on, '[data-drive="answer"]').click();
  await on.page.keyboard.type("4 x 0.5");
  await front(on, ".surface").evaluate((view) => view.scrollTo(0, 0));
  await front(on, ".foot.away").waitFor();
};
const seesMore = async (on) => {
  await front(on, ".answer-card .plus").click();
  await on.page.waitForTimeout(300);
  await inWindow(on, ".answer-card .plus-menu");
  await on.page.keyboard.press("Escape");
};
const seesModels = async (on) => {
  await on.page.keyboard.press("Meta+Shift+J");
  await on.page.waitForTimeout(300);
  await inWindow(on, ".model-list");
  await on.page.keyboard.press("Escape");
  await on.page.keyboard.type(" =");
  assert.equal(await front(on, '[data-drive="answer"]').innerText(), "4 x 0.5 =", "the keys go back to the answer");
  await on.page.keyboard.press("Meta+Shift+J");
};
const findsSymbols = async (on) => {
  await inWindow(on, '[data-drive="maths-find"]');
  await on.page.keyboard.type("alpha");
  await on.page.keyboard.press("Enter");
  assert.match(await line(on).innerText(), /α|alpha/);
  await on.page.keyboard.type("\\");
  await inWindow(on, '[data-drive="maths-find"]');
};
const closesLinks = async (on) => {
  const cited = front(on, ".tutor a").filter({ hasText: "Week 4" }).first();
  assert.equal(await cited.getAttribute("tabindex"), "0");
  await front(on, '[data-drive="from-memory"]').click();
  assert.equal(await cited.evaluate((link) => (link.focus(), document.activeElement === link)), false, "a closed link takes no focus");
  assert.equal(await cited.evaluate((link) => getComputedStyle(link).textDecorationLine), "none", "a closed link does not look like one");
};
const secondTakesTheTutor = async (on) => {
  const sent = [];
  let open = "";
  on.answers.open_session = async ({ session }) => {
    await sleep(800);
    open = session;
  };
  on.answers.send = ({ text }) => void sent.push([open, text]);
  await on.type("words for the first");
  await on.page.keyboard.press("Enter");
  await on.page.locator('[data-drive="tab-2"]').click();
  await on.type("words for the second");
  await on.page.keyboard.press("Enter");
  await on.page.waitForTimeout(2500);
  await on.page.locator('[data-drive="tab-3"]').click();
  assert.deepEqual([sent, await line(on).innerText()], [[["demo-0", "words for the second"]], "words for the first"]);
};
const erasesNothing = async (on) => {
  await on.type("half a thought");
  await on.page.evaluate(() => document.activeElement.blur());
  await on.page.keyboard.press("Meta+Backspace");
  assert.equal(await line(on).innerText(), "half a thought");
};
const picksADocument = async (on) => {
  let stopped = 0;
  on.answers.interrupt = () => void (stopped += 1);
  await on.send("Why is the intercept the reciprocal?");
  await on.say({ type: "turn_started" });
  await on.page.keyboard.press("Meta+Shift+O");
  const picker = on.page.locator(".layer");
  await picker.waitFor();
  await on.page.keyboard.press("Meta+P");
  await on.page.keyboard.press("Meta+W");
  await on.page.waitForTimeout(200);
  assert.ok(await picker.isVisible(), "keys do nothing behind it");
  await on.page.evaluate(() => document.activeElement.blur());
  await on.page.keyboard.press("Escape");
  await picker.waitFor({ state: "detached" });
  assert.equal(stopped, 0, "Escape closes the menu and leaves the reply");
  await on.page.keyboard.press("Meta+Shift+O");
  await picker.waitFor();
  await menu("plan")(on);
  await picker.waitFor({ state: "detached" });
  await on.page.keyboard.press("Meta+P");
  await front(on, ".side").waitFor();
};

const staysInside = (inner, outer) => async (on) => {
  const ends = await front(on, outer).last().evaluate((holder, inner) => {
    const edge = holder.getBoundingClientRect().right;
    return Array.from(holder.querySelectorAll(inner), (each) => Math.round(each.getBoundingClientRect().right - edge));
  }, inner);
  assert.ok(ends.length > 0, `${outer} holds no ${inner}`);
  const past = Math.max(...ends);
  if (!(past <= 1)) throw new Error(`${inner} runs ${past}px past the edge of ${outer}`);
};
const LONG_SET = "$\\text{DAG-PATH} = \\{\\langle G, s, t\\rangle : G \\text{ has vertices } 1..n, \\text{ every edge of } G \\text{ goes from a smaller number to a larger one, and } G \\text{ has a path from } s \\text{ to } t\\}$. Show that it is in $NL$.";
const LONG_LEFT = "$\\left\\{ x \\in \\mathbb{R} : \\text{the probability of } x \\text{ is at least } \\frac{1}{n} \\text{ and every smaller one is at most } \\frac{1}{2n} \\text{ for all } n \\right\\}$ is the set to describe.";
const keepsBracketsTall = async (on) => {
  const [open, close, tall] = await front(on, ".prose").last().evaluate((prose) => {
    const high = (each) => each.getBoundingClientRect().height;
    return [...Array.from(prose.querySelectorAll('mo[stretchy="true"]'), high), high(prose.querySelector("mfrac"))];
  });
  assert.ok(Math.min(open, close) >= tall, `brackets ${open} and ${close}px high around ${tall}px`);
};
const practises = async (on) => {
  await menu("plan")(on);
  await on.say({ type: "open_task", task: RIGHT, posed: true, check: true });
  await front(on, '.answer-card [data-drive="from-memory"]').click();
  await front(on, ".memory-note").waitFor();
  await front(on, '[data-drive="answer"]').click();
  await on.page.keyboard.type("K_m = 1/2 ");
  await front(on, '.answer-end [data-drive="as-typed"]').waitFor();
  const heads = await front(on, ".answer-row").evaluate((row) => [".plus", ".memory-switch"].map((part) => { const box = row.querySelector(part).getBoundingClientRect(); return (box.top + box.bottom) / 2; }));
  assert.ok(Math.abs(heads[0] - heads[1]) <= 3, `the plus stands ${Math.round(heads[0] - heads[1])}px off the switch`);
  await front(on, ".answer-row").scrollIntoViewIfNeeded();
};
const savesBesideTheCard = async (on) => {
  await on.send("Leave that one for later and carry on from where we were before.");
  await on.say({ type: "turn_started" });
  await on.say({ type: "working", doing: "saving your work" });
  await front(on, ".working").getByText("saving your work").waitFor();
  const gap = await front(on, ".working").evaluate((status) => status.getBoundingClientRect().top - Array.from(document.querySelectorAll(".in-front .you")).at(-1).getBoundingClientRect().bottom);
  if (gap < 0) throw new Error(`the status line covers ${Math.round(-gap)}px of the message above it`);
};
const SCENES = {
  "s1-cold": atHome,
  "s1-cold-first": { ...atHome, workspaces: () => [] },
  "s2-start": lesson(),
  "s2-answer": answered(),
  "long-lesson": { ...lesson(readsBack(200), keepsThePlace), ...ofThree, lesson_page: longPage },
  "long-set": answered(writes("go on", LONG_SET, { task: LONG_SET }), staysInside(".formula math", ".prose")),
  "long-set-left": answered(writes("go on", LONG_LEFT, { task: LONG_LEFT }), staysInside(".formula math", ".prose"), keepsBracketsTall),
  "practice-beside-plan": answered(practises, staysInside(".answer-row *", ".answer-card")),
  "saves-beside-card": answered(savesBesideTheCard),
  "s3-before": answered(writes("I skipped three days and the midterm moved, change the plan", CHANGED, { cut: 120 })),
  "s3-after": answered(changes),
  "s4-return": answered(changes, asksAside, writes("OK, back to the task", BACK, { task: BACK.slice(BACK.indexOf("The line")) })),
  workspace: inCourse,
  "course-record": { ...inCourse, ...RECORD, steps: [click("your-work"), click("requests-part"), click("map-item-recip"), click("noticed-open-n1"), (on) => on.page.setViewportSize({ width: 1040, height: 3000 })] },
  "course-record-end": { ...inCourse, ...RECORD, steps: [click("your-work"), click("map-item-slope"), click("map-beside-steady-state"), click("map-test-Paper A"), (on) => on.page.setViewportSize({ width: 1040, height: 3000 })] },
  "new-session": fresh(),
  "new-session-start": fresh(goesOn),
  "session-earlier": inEarlier,
  settings: { ...atHome, steps: [menu("settings")] },
  "settings-keys": { ...atHome, steps: [menu("keys-help")] },
  material: { ...inCourse, course_map: () => MAP, steps: [click("material-part"), click("material"), (on) => on.click(".file-row")] },
  panel: answered(menu("plan")),
  "panel-changed": answered(changes, menu("plan")),
  "first-more": fresh(click("more")),
  "line-more": answered(click("more")),
  "line-more-typing": answered(typed, click("more")),
  symbols: lesson(menu("symbols"), findsSymbols),
  attach: lesson(menu("attach")),
  "model-list": fresh(...listsModels),
  "model-subscriptions": {
    ...fresh(click("pick-model")),
    setup: () => ({ ...SETUP, accounts: { chatgpt: ACCOUNT, claude: ACCOUNT } }),
    session_models: () => choice({ model: "gpt-6.2-sol", effort: "medium" }, {
      provider: "chatgpt",
      catalogs: { ...choice(null).catalogs, chatgpt: { models: [model("gpt-6.2-sol", null, "GPT-6.2-Sol"), model("gpt-6-luna", null, "GPT-6-Luna")] } },
    }),
  },
  "model-list-waiting": { ...fresh(...listsModels), ...runningOn(fable, { waiting: ["Opus 5.6", "Sonnet 5.6"] }) },
  "model-effort": { ...fresh(...listsModels), ...runningOn(sonnet) },
  "model-asking": { ...fresh(...listsModels), ...runningOn(null, { models: [] }), ask_models: () => new Promise(() => {}) },
  "model-list-failed": { ...fresh(...listsModels), ...runningOn(fable, NO_MODELS), ask_models: () => choice(fable, NO_MODELS) },
  "model-lesson": { ...answered(...listsModels), ...runningOn(sonnet) },
  "model-lesson-refused": {
    ...answered(...listsModels, click("model-older"), (on) => on.click('[data-value="claude-opus-4-6"]')),
    ...runningOn(sonnet),
    set_session_model: refuses,
  },
  tabs: { ...windowOf(homeTab(), sessionTab("demo-0", "Taking reciprocals of the rate equation"), { key: "settings", kind: "settings" }, sessionTab("demo", "Reading $V_{max}$ and $K_m$ from a Lineweaver–Burk plot")), steps: [answers] },
  commands: { ...atHome, steps: [menu("commands")] },
  switch: { ...atHome, steps: [menu("commands"), click("command-switch")] },
  source: fresh(goesOn, answers, (on) => on.click(".tutor a.source[href*='Week']")),
  working: lesson(async (on) => {
    await on.send("Why is the intercept the reciprocal?");
    await on.say({ type: "turn_started" });
    await on.say({ type: "working", doing: "searching your material" });
  }),
  permission: lesson(asks({ title: "The tutor asks to change a file in this space", detail: "plan.md", always: "Allow changes to files this session" })),
  "permission-command": lesson(
    asks({ title: "The tutor asks to run a command", detail: "Build the lab report as a PDF", exact: "latexmk -pdf Study/midterm-1/lab-report.tex", always: "Always allow latexmk commands" }),
  ),
  "permission-unknown": lesson(
    asks({ title: "The tutor asks to use a tool this window doesn’t know", detail: "Adds an event to your calendar", exact: 'create_event {"title":"Lab report due","date":"2026-11-20"}' }),
  ),
  "model-unavailable": lesson(async (on) => {
    await on.send("Why is the intercept the reciprocal?");
    await on.say({ type: "turn_started" });
    await on.say({ type: "notice", kind: "model_unavailable", text: "Opus 4.6 isn’t available to you. Pick another model, then send your message again." });
    await on.say({ type: "turn_ended", ok: false, interrupted: false, error: null });
  }),
  "two-lessons": { ...lesson(secondTakesTheTutor), ...ofThree },
  "page-keys": lesson(erasesNothing),
  "start-fails": fresh(failsToStart),
  "refused-while-busy": answered(refusesWhileBusy),
  "start-while-busy": answered(startsDuringAReply),
  "start-again-fails": answered(startsAgainInVain),
  diagram: lesson(drawsDiagrams),
  "model-list-reading-up": answered(readsUp, seesMore, seesModels),
  "links-closed": fresh(goesOn, closesLinks),
  "document-picker": lesson(picksADocument),
  "not-set-up": {
    ...inCourse,
    home: () => ({ ...HOME, state: "not_set_up", message: "This space isn’t set up for Magnesium yet. Setting it up adds a hidden folder for the record of your answers and leaves your own files as they are." }),
  },
  "setup-new": { ...atHome, workspaces: () => [], setup: () => ({ ...SETUP, accounts: {} }) },
  "setup-signed-out": without({ problem: "Claude Code is not signed in. Sign in with your Claude account." }),
  "setup-no-claude": without({ installed: false, problem: "Claude Code is not on this Mac, or the window cannot find it." }),
};

export function sceneOf(name) {
  const { steps = [], ...own } = SCENES[name];
  const answers = { ...COURSE, ...own, visit_folder: ({ path }) => answers.home({ folder: path }) };
  return { steps, answers };
}

const WIDE = { width: 1040, height: 720 };
const NARROW = { width: 720, height: 560 };

export const VIEWS = [
  ...Object.keys(SCENES).flatMap((scene) => [
    { name: scene, scene, size: WIDE },
    { name: `${scene}-large`, scene, size: WIDE, prefs: { size: 25 } },
  ]),
  ...["s2-answer", "panel", "model-lesson"].map((scene) => ({ name: `${scene}-narrow`, scene, size: NARROW })),
  { name: "long-set-narrow", scene: "long-set", size: NARROW },
  { name: "long-set-left-narrow", scene: "long-set-left", size: NARROW },
  { name: "practice-beside-plan-tight", scene: "practice-beside-plan", size: NARROW, prefs: { size: 25 } },
  { name: "symbols-no-hints", scene: "symbols", size: WIDE, prefs: { hints: false } },
];
export const SMOKE = ["s1-cold", "s2-answer", "long-set-narrow", "long-set-left-narrow", "practice-beside-plan-tight", "saves-beside-card", "s2-answer-large", "s2-answer-narrow", "workspace", "new-session", "panel-large", "panel-narrow", "long-lesson", "settings", "symbols", "symbols-no-hints", "start-fails", "start-again-fails", "start-while-busy", "refused-while-busy", "two-lessons", "page-keys", "diagram", "model-list-reading-up", "links-closed", "document-picker"];
