import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, realpathSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";

import { APP, openRun, sleep } from "./window.mjs";

const [binary, outArg] = process.argv.slice(2);
if (!binary || !outArg) {
  console.error("usage: node scripts/pages.mjs <app-binary> <out-dir>");
  process.exit(64);
}
if (!existsSync(binary)) {
  console.error(`pages: no window program at ${binary}`);
  process.exit(66);
}
const out = resolve(outArg);

const TURN_MS = 60_000;
const ANSWER = "The standard error is s/√n = 10/√25 = 2 minutes.";
const CHANGE = "I skipped three days and the midterm moved, change the plan";

const { run, problem, save, scratch, runtime, agent, pluginAgent, photo, launch, step, shoot, quit, settle, lineLook } = openRun({ binary, out });

async function paperStates() {
  const kept = JSON.parse(readFileSync(join(scratch, "window", "state.json"), "utf8"));
  const rest = ["Your work", "Material"];
  const pageShows = async (window, label, running) => {
    const read = await window.op({ op: "text" });
    const text = String(read.text ?? "");
    const drawn = rest.filter((words) => text.includes(words));
    run.steps.push({ label, drawn });
    if (running && drawn.length > 0) problem(`${label}: the page draws ${drawn.join(", ")} while the paper runs`);
    if (!running && drawn.length !== rest.length) problem(`${label}: the page lacks ${rest.filter((w) => !drawn.includes(w)).join(", ")} after the paper`);
  };
  const course = realpathSync(join(scratch, "Intro-Statistics"));
  const sitting = (minutesAgo, name) => ({ target: "midterm-2", name, path: "Study/midterm-2/papers/Midterm 2023.pdf", minutes: 75, started_ms: Date.now() - minutesAgo * 60_000 });
  const paperWindow = (name, paper) => {
    const home = join(scratch, `window-${name}`);
    mkdirSync(home, { recursive: true });
    writeFileSync(join(home, "state.json"), JSON.stringify({ recent: kept.recent, folders: { [course]: { paper } } }, null, 2));
    return launch(name, home);
  };
  const q = await paperWindow("paper", sitting(12, "Midterm 2023"));
  await step(q, "open the workspace", { op: "click", target: "workspace-Intro Statistics", by: "drive" });
  await settle(q, 800);
  await shoot(q, "workspace-paper", "Workspace: a timed paper running, the page's lead");
  await pageShows(q, "the paper alone on the page", true);
  await step(q, "open the paper again", { op: "click", target: "sitting-open", by: "drive" });
  await settle(q, 1800);
  await shoot(q, "workspace-paper-open", "Workspace: the running paper with the paper itself open beside the page");
  await closeDocument(q, "Midterm 2023");
  await step(q, "end without handing in", { op: "click", target: "sitting-end", by: "drive" });
  await settle(q, 300);
  await shoot(q, "workspace-paper-end", "Workspace: ending a paper without handing it in asks first, in place");
  await step(q, "keep going, with Esc", { op: "key", key: "Escape" });
  await settle(q, 200);
  const back = await step(q, "where the keyboard is", { op: "key", key: "Shift" });
  if (!/data-drive=sitting-end\b/.test(String(back.focused ?? ""))) problem(`Esc did not put the keyboard back on End without handing in: ${JSON.stringify(back.focused)}`);
  await step(q, "end without handing in again", { op: "click", target: "sitting-end", by: "drive" });
  await step(q, "end the paper", { op: "click", target: "sitting-end-now", by: "drive" });
  await settle(q, 800);
  await shoot(q, "workspace-paper-ended", "Workspace: the paper ended without handing in, the page as before it");
  await pageShows(q, "the page back after the paper", false);
  const after = await step(q, "where the keyboard is after the paper", { op: "key", key: "Shift" });
  if (!/data-drive=new-session\b/.test(String(after.focused ?? ""))) problem(`after the paper, the keyboard is not on New session: ${JSON.stringify(after.focused)}`);
  await quit(q);
  const r = await paperWindow("paper-over", sitting(100, "Midterm 2023, all three questions with every part, from the paper the course set last spring"));
  await step(r, "open the workspace", { op: "click", target: "workspace-Intro Statistics", by: "drive" });
  await settle(r, 800);
  await shoot(r, "workspace-paper-over", "Workspace: a paper with a long name, past its end");
  await step(r, "720 by 560", { op: "frame", width: 720, height: 560 });
  await settle(r, 400);
  await shoot(r, "workspace-paper-narrow", "Workspace: the running paper at 720 by 560");
  for (let n = 0; n < 11; n++) await r.op({ op: "menu_click", path: ["View", "Bigger Text"] });
  await settle(r, 400);
  await shoot(r, "workspace-paper-big", "Workspace: the running paper at 720 by 560, the largest text");
  await step(r, "the text back to its own size", { op: "menu_click", path: ["View", "Actual Size"] });
  await quit(r);
  for (const [stem, minutesAgo, what] of [
    ["paper-third", 25, "Workspace: a paper a third through"],
    ["paper-last", 74.3, "Workspace: a paper in its last minute"],
    ["paper-hours", 75 + 190, "Workspace: a paper three hours past its end"],
    ["paper-days", 75 + 2 * 1440 + 30, "Workspace: a paper started two days ago, long past its end"],
  ]) {
    const s = await paperWindow(stem, sitting(minutesAgo, "Midterm 2023"));
    await step(s, "open the workspace", { op: "click", target: "workspace-Intro Statistics", by: "drive" });
    await settle(s, 800);
    await shoot(s, `workspace-${stem}`, what);
    if (stem === "paper-hours") {
      await step(s, "end without handing in, past the end", { op: "click", target: "sitting-end", by: "drive" });
      await settle(s, 300);
      await shoot(s, "workspace-paper-hours-end", "Workspace: ending a paper past its end asks first, in place");
    }
    await quit(s);
  }

}


async function closeDocument(window, title) {
  const closed = await window.op({ op: "click", target: `close-doc-${title}`, by: "drive" });
  if (!closed.ok) await step(window, `close ${title}`, { op: "key", key: "Escape" });
  else run.steps.push({ label: `close ${title} in the panel` });
  await settle(window, 300);
}

async function dueStates() {
  const shotsOf = async (window, stem, what) => {
    await step(window, `${stem}: Home`, { op: "click", target: "home", by: "drive" });
    await settle(window, 800);
    await shoot(window, `home-${stem}`, `Home: ${what}`);
    await step(window, `${stem}: the workspace`, { op: "click", target: "workspace-Intro Statistics", by: "drive" });
    await settle(window, 800);
    await shoot(window, `workspace-${stem}`, `Workspace: ${what}`);
    await step(window, `${stem}: ‹ Home`, { op: "menu_click", path: ["View", "Home"] });
    await settle(window, 600);
  };
  const says = async (window, label, line) => {
    const read = await window.op({ op: "text" });
    const text = String(read.text ?? "");
    run.steps.push({ label, line, found: text.includes(line ?? "Starts with") });
    if (line && !text.includes(line)) problem(`${label}: "${line}" is not on the page`);
    if (!line && text.includes("Starts with")) problem(`${label}: the page says what the session starts with, and should not`);
  };

  const plain = await launch("due-none", join(scratch, "window"));
  await says(plain, "nothing due, Home", null);
  await shotsOf(plain, "nothing-due", "nothing due, so the row says nothing more");
  await quit(plain);

  const dir = join(scratch, "due-record");
  mkdirSync(dir, { recursive: true });
  execFileSync("sh", [join(APP, "scripts/scratch-course.sh"), dir], { encoding: "utf8" });
  execFileSync("python3", [join(APP, "scripts/scratch-map.py"), dir], { encoding: "utf8" });
  const course = join(dir, "Intro-Statistics");
  const listed = JSON.parse(readFileSync(join(dir, "window", "state.json"), "utf8"));
  const recordWindow = (name, more = {}) => {
    const home = join(scratch, `window-${name}`);
    mkdirSync(home, { recursive: true });
    writeFileSync(join(home, "state.json"), JSON.stringify({ ...listed, folders: {} }, null, 2));
    return launch(name, home, agent, { MAGNESIUM_APP_RUNTIME: join(dir, "magnesium"), ...more });
  };

  const k = await recordWindow("due-check");
  await says(k, "checks due on the record, a new sitting", "Starts with 2 quick checks");
  const shown = await k.op({ op: "text" });
  if (shown.ok && String(shown.text).includes("paper redo")) problem("checks due: the page counts a paper redo, which the record does not keep");
  await shotsOf(k, "due-check", "quick checks due on the record and a new sitting next: what it starts with, and the minutes his own checks have taken");
  await step(k, "the new session's page", { op: "click", target: "workspace-Intro Statistics", by: "drive" });
  await step(k, "a new session", { op: "key", key: "n", meta: true });
  await settle(k, 800);
  const first = await k.op({ op: "text" });
  if (first.ok && !/First: (?!a question from earlier)/.test(String(first.text))) problem("checks due: the new session's page does not name the first check the record has due");
  await shoot(k, "session-due-first", "New session with checks due: First names the check the record asks first");
  await step(k, "back to Home", { op: "click", target: "home", by: "drive" });
  await step(k, "720 by 560", { op: "frame", width: 720, height: 560 });
  for (let n = 0; n < 11; n++) await k.op({ op: "menu_click", path: ["View", "Bigger Text"] });
  await settle(k, 400);
  await shotsOf(k, "due-check-big", "quick checks due, at 720 by 560 and the largest text");
  await step(k, "the text back to its own size", { op: "menu_click", path: ["View", "Actual Size"] });
  await quit(k);

  const planFile = join(course, "Study", "midterm-2", "plan.md");
  const planText = readFileSync(planFile, "utf8");
  writeFileSync(
    planFile,
    planText.replace(
      /\| 2 \| Confidence intervals \|/,
      "| 2 | Confidence intervals for a mean and for a proportion, from a small sample, and what the level does and does not promise |",
    ),
  );
  const r = await recordWindow("due-long");
  await says(r, "checks due under a long item", "Starts with 2 quick checks");
  await shotsOf(r, "due-long", "quick checks due, under a long item");
  await quit(r);
  writeFileSync(planFile, planText.replace(/\| to do \|/g, "| done 2026-12-05, 60 min |"));
  const d = await recordWindow("due-all-done");
  await says(d, "every item done", "Starts with 2 quick checks");
  await shotsOf(d, "due-all-done", "every item done: New session, and what it starts with");
  await quit(d);
  writeFileSync(planFile, planText);

  const begins = join(dir, "begins.json");
  writeFileSync(
    begins,
    JSON.stringify([
      {
        learner: "/magnesium:learn Let's work on Confidence intervals.",
        tutor: "One from earlier first.\n\n**Check.** Waiting times at a clinic are strongly skewed to the right. What does the central limit theorem say about the mean of a random sample of 50 of them?",
        turn: { message: "talk", reply: { task: { ref: "c-clt", items: ["week5-sampling.4"], posed: "new_setting" } } },
      },
    ]),
  );
  const s = await recordWindow("due-begun", { STAND_IN_SCRIPT: begins });
  await step(s, "start from Next", { op: "click", target: "start", by: "drive" });
  await step(s, "the first reply", { op: "wait_idle", timeout_ms: TURN_MS, quiet_ms: 2500 });
  const begun = await s.op({ op: "text" });
  if (begun.ok && String(begun.text).includes("could not be kept")) problem("due-begun: the first turn was not kept on the record");
  await shoot(s, "session-due-begun", "Session: begun from Next with quick checks due");
  await step(s, "Home after the lesson began", { op: "click", target: "home", by: "drive" });
  await settle(s, 800);
  await says(s, "Home after the lesson began", null);
  await shoot(s, "home-due-begun", "Home after a lesson began the sitting: the row says nothing more");
  await quit(s);

  const same = await recordWindow("due-same-sitting");
  await says(same, "checks due, the sitting carrying on", null);
  await shotsOf(same, "due-same-sitting", "quick checks due while the record has the sitting under way: the row says nothing, the page says they are due");
  await quit(same);
}

if (process.env.PAGES_ONLY === "due") {
  await dueStates().catch((error) => problem(`stopped: ${error?.stack ?? error}`));
  run.finished = new Date().toISOString();
  save();
  console.log(run.problems.length === 0 ? `pages: ${run.shots.length} pages in ${out}` : `pages: ${run.problems.length} problem(s); see ${join(out, "run.json")}`);
  process.exit(run.problems.length === 0 ? 0 : 1);
}

async function workRecord() {
  const dir = join(scratch, "record");
  mkdirSync(dir, { recursive: true });
  execFileSync("sh", [join(APP, "scripts/scratch-course.sh"), dir], { encoding: "utf8" });
  execFileSync("python3", [join(APP, "scripts/scratch-record.py"), dir], { encoding: "utf8" });
  const home = join(scratch, "window-record");
  mkdirSync(home, { recursive: true });
  const listed = JSON.parse(readFileSync(join(dir, "window", "state.json"), "utf8"));
  writeFileSync(join(home, "state.json"), JSON.stringify({ ...listed, folders: {} }, null, 2));
  const k = await launch("record", home, agent, { MAGNESIUM_APP_RUNTIME: join(dir, "magnesium") });
  await step(k, "open the workspace", { op: "click", target: "workspace-Intro Statistics", by: "drive" });
  await settle(k, 800);
  await shoot(k, "workspace-work-many", "Workspace over a record of six skills: Your work under Next, by the day each can count again");
  await step(k, "to Your work, wide", { op: "scroll", target: "Your work" });
  await settle(k, 300);
  await shoot(k, "workspace-work-list", "Workspace over six skills, scrolled to Your work: each day in the margin, the exam among them");
  await step(k, "720 by 560", { op: "frame", width: 720, height: 560 });
  await settle(k, 400);
  await shoot(k, "workspace-work-narrow", "Workspace over six skills at 720 by 560");
  await step(k, "to Your work", { op: "scroll", target: "Your work" });
  await settle(k, 300);
  await shoot(k, "workspace-work-narrow-list", "Workspace over six skills at 720 by 560, scrolled to Your work");
  for (let n = 0; n < 11; n++) await k.op({ op: "menu_click", path: ["View", "Bigger Text"] });
  await settle(k, 400);
  await step(k, "to Your work, larger", { op: "scroll", target: "Your work" });
  await settle(k, 300);
  await shoot(k, "workspace-work-big", "Workspace over six skills at 720 by 560, the largest text");
  await step(k, "1040 by 720, larger", { op: "frame", width: 1040, height: 720 });
  await settle(k, 400);
  await step(k, "to Your work, larger and wide", { op: "scroll", target: "Your work" });
  await settle(k, 300);
  await shoot(k, "workspace-work-big-wide", "Workspace over six skills at 1040 by 720, the largest text");
  await step(k, "the text back to its own size", { op: "menu_click", path: ["View", "Actual Size"] });
  await quit(k);
}

async function repairRecord() {
  const dir = join(scratch, "repair");
  mkdirSync(dir, { recursive: true });
  execFileSync("sh", [join(APP, "scripts/scratch-course.sh"), dir], { encoding: "utf8" });
  execFileSync("python3", [join(APP, "scripts/scratch-record.py"), dir, "--repair"], { encoding: "utf8" });
  const home = join(scratch, "window-repair");
  mkdirSync(home, { recursive: true });
  const listed = JSON.parse(readFileSync(join(dir, "window", "state.json"), "utf8"));
  writeFileSync(join(home, "state.json"), JSON.stringify({ ...listed, folders: {} }, null, 2));
  const k = await launch("repair", home, agent, { MAGNESIUM_APP_RUNTIME: join(dir, "magnesium") });
  const says = async (label, pattern) => {
    const read = await k.op({ op: "text" });
    if (read.ok && !pattern.test(String(read.text))) problem(`${label}: ${pattern} is not on the page`);
  };
  const keyboardOn = async (label, drive) => {
    await settle(k, 300);
    const now = await k.op({ op: "key", key: "Shift" });
    if (!String(now.focused ?? "").includes(`data-drive=${drive}`)) problem(`${label}: the keyboard left the control: ${now.focused}`);
  };
  await step(k, "open the workspace", { op: "click", target: "workspace-Intro Statistics", by: "drive" });
  await settle(k, 800);
  await step(k, "to To repair", { op: "scroll", target: "To repair" });
  await settle(k, 300);
  await says("repair, closed", /and \d+ more/);
  await shoot(k, "workspace-repair", "Workspace: skills a paper left waiting for their repair, one run of names ending in and N more");
  await step(k, "the keyboard on and N more", { op: "focus", target: "show-repair", by: "drive" });
  await step(k, "open the run with Return", { op: "key", key: "Enter" });
  await keyboardOn("repair, opened", "show-repair");
  await says("repair, opened", /Show fewer/);
  await shoot(k, "workspace-repair-open", "Workspace: the run of skills to repair opened, the keyboard on Show fewer");
  await step(k, "close it with Return", { op: "key", key: "Enter" });
  await keyboardOn("repair, closed again", "show-repair");
  await step(k, "720 by 560", { op: "frame", width: 720, height: 560 });
  await settle(k, 400);
  await step(k, "to To repair, small", { op: "scroll", target: "To repair" });
  await settle(k, 300);
  await shoot(k, "workspace-repair-narrow", "Workspace at 720 by 560: To repair leads its run of names, the keyboard on and N more");
  await step(k, "open the run, small", { op: "key", key: "Enter" });
  await settle(k, 300);
  await shoot(k, "workspace-repair-narrow-open", "Workspace at 720 by 560: the run of skills to repair opened");
  await step(k, "1040 by 720", { op: "frame", width: 1040, height: 720 });
  await quit(k);
}

async function ownWindow(name, withAgent = agent, engine = "direct") {
  const home = join(scratch, `window-${name}`);
  mkdirSync(home, { recursive: true });
  const listed = JSON.parse(readFileSync(join(scratch, "window", "state.json"), "utf8"));
  const { window: _tabs, ...kept } = listed;
  writeFileSync(join(home, "state.json"), JSON.stringify({ ...kept, folders: {}, engine }, null, 2));
  return { home, window: await launch(name, home, withAgent) };
}

async function answerPages() {
  const notes = join(scratch, "Intro-Statistics", "Study", "materials", "week6-notes.md");
  writeFileSync(notes, "# Week 6: intervals for a mean\n\nA 95% interval for a mean is x̄ ± t* · s/√n, with t* from the t table at n − 1 degrees of freedom.\n\nThe standard error s/√n shrinks as the sample grows.\n");
  const looked = async (w, want, label) => {
    const at = await w.op({ op: "session" });
    if (at.page !== want) problem(`${label}: the page is ${JSON.stringify(at.page)}, not ${JSON.stringify(want)}`);
  };
  const turn = async (w, label) => {
    await step(w, label, { op: "key", key: "ArrowUp", meta: true });
    await settle(w, 400);
  };

  const { home, window: a } = await ownWindow("answer");
  await lineLook(a, "Bare line");
  await step(a, "the workspace", { op: "click", target: "tab-1", by: "drive" });
  await step(a, "open the workspace", { op: "click", target: "workspace-Intro Statistics", by: "drive" });
  await settle(a, 800);
  await step(a, "a new session", { op: "key", key: "n", meta: true });
  await settle(a, 800);
  await step(a, "focus the line", { op: "focus", target: "composer", by: "drive" });
  await step(a, "start", { op: "key", key: "Enter" });
  await step(a, "the first task", { op: "wait_idle", timeout_ms: TURN_MS, quiet_ms: 2500 });
  await looked(a, "open", "the first reply");
  await shoot(a, "answer-bare-first-reply", "Answer: the reply that set the task, read where it was written (the page stays whole)");
  await turn(a, "⌘↑: Hide the lesson");
  await looked(a, "folded", "⌘↑ after the first reply");
  await shoot(a, "answer-bare-rest", "Answer: a task open at rest, the page is the task (bare line)");
  const menu = await step(a, "the menu bar, folded", { op: "menu" });
  writeFileSync(join(out, "answer-menu.json"), JSON.stringify(menu.menu ?? menu, null, 2));
  await step(a, "write an answer", { op: "type", text: ANSWER });
  await settle(a, 300);
  await shoot(a, "answer-bare-typed", "Answer: words on the bare line, under the task alone");
  await step(a, "send it", { op: "key", key: "Enter" });
  await step(a, "the reply", { op: "wait_idle", timeout_ms: TURN_MS });
  await settle(a, 600);
  await looked(a, "open", "the reply that sets the next task");
  await shoot(a, "answer-bare-next-task", "Answer: the reply ends with a new task open; the page stays whole to be read, the mark under the answer");
  await step(a, "write on the line", { op: "type", text: "2.064 × 2" });
  await settle(a, 400);
  await looked(a, "open", "writing after the reply");
  await shoot(a, "answer-bare-next-written", "Answer: writing on the line leaves the lesson where it was");
  await step(a, "clear the line", { op: "type", text: "", replace: true });
  await turn(a, "⌘↑: the new task alone");
  await looked(a, "folded", "⌘↑ on the new task");
  await step(a, "stuck", { op: "click", target: "stuck", by: "drive" });
  await settle(a, 300);
  await shoot(a, "answer-bare-stuck", "Answer: Stuck's row open, under the task alone");
  await step(a, "close Stuck", { op: "key", key: "Escape" });
  await step(a, "more", { op: "click", target: "more", by: "drive" });
  await step(a, "symbols", { op: "click", target: "symbols", by: "drive" });
  await settle(a, 300);
  await shoot(a, "answer-bare-symbols", "Answer: the symbols open under the line");
  await step(a, "more again", { op: "click", target: "more", by: "drive" });
  await step(a, "close the symbols", { op: "click", target: "symbols", by: "drive" });
  await step(a, "attach a photo", { op: "attach", path: photo });
  await settle(a, 400);
  await shoot(a, "answer-bare-attached", "Answer: a photo of working on the line");
  await step(a, "take it off", { op: "click", target: "×" });
  await step(a, "focus the line again", { op: "focus", target: "composer", by: "drive" });
  await turn(a, "⌘↑: Show the lesson");
  await looked(a, "open", "⌘↑ on the folded page");
  await shoot(a, "answer-bare-looked-back", "Answer: ⌘↑ opens the whole lesson over the task, at its end");
  await step(a, "fold it again", { op: "menu_click", path: ["Session", "Hide the Lesson"] });
  await settle(a, 400);
  await looked(a, "folded", "the line under the heading");
  await shoot(a, "answer-bare-folded-again", "Answer: folded again from “Hide the lesson”");

  await step(a, "focus for talk", { op: "focus", target: "composer", by: "drive" });
  await step(a, "a question off the task", { op: "type", text: "by the way, why does s divide by n − 1?" });
  await step(a, "send it as talk", { op: "key", key: "Enter", alt: true });
  await step(a, "the talk's reply", { op: "wait_idle", timeout_ms: TURN_MS });
  await settle(a, 600);
  await looked(a, "open", "the reply to talk");
  await shoot(a, "answer-bare-talk-reply", "Answer: talk while a task is open, and its reply; the task stays open");
  await turn(a, "⌘↑ after the talk");
  await shoot(a, "answer-bare-talk-folded", "Answer: after the talk, the same task is the page again");

  await step(a, "show the plan", { op: "click", target: "plan-toggle", by: "drive" });
  await settle(a, 600);
  await shoot(a, "answer-bare-plan", "Answer: the plan beside the task; the plan stays open");
  await step(a, "open a document", { op: "click", target: "open-document", by: "drive" });
  await settle(a, 800);
  await step(a, "the week's notes", { op: "click", target: "Week 6 notes" });
  await settle(a, 1000);
  await looked(a, "open", "a document opened while the page was the task");
  await shoot(a, "answer-bare-document-opened", "Answer: a document picked while the page is the task opens, with the lesson");
  await step(a, "focus before folding", { op: "focus", target: "composer", by: "drive" });
  await turn(a, "⌘↑ with the notes open");
  await looked(a, "folded", "⌘↑ with the notes open");
  await shoot(a, "answer-bare-document", "Answer: the notes beside the task are closed, and say how to have them back");
  const expand = await step(a, "expand the panel", { op: "click", target: "panel-expand", by: "drive" });
  if (expand.ok) {
    await settle(a, 800);
    await shoot(a, "answer-bare-document-expanded", "Answer: notes that filled the session step aside for the task");
    await step(a, "focus in the expanded state", { op: "focus", target: "composer", by: "drive" });
    await turn(a, "⌘↑ with the notes expanded");
    await settle(a, 600);
    await shoot(a, "answer-bare-document-expanded-open", "Answer: ⌘↑ brings the expanded notes back");
    await step(a, "the notes beside again", { op: "click", target: "panel-expand", by: "drive" });
    await settle(a, 400);
  }
  await closeDocument(a, "Week 6 notes");
  await step(a, "open the past paper", { op: "click", target: "open-document", by: "drive" });
  await settle(a, 800);
  await step(a, "Midterm 2023", { op: "click", target: "open-Midterm 2023", by: "drive" });
  await settle(a, 1800);
  await step(a, "focus with the paper", { op: "focus", target: "composer", by: "drive" });
  const paperPage = await a.op({ op: "session" });
  if (paperPage.page === "open") await turn(a, "⌘↑ with the paper open");
  await shoot(a, "answer-bare-paper", "Answer: a past paper beside the task stays open, as its links do");
  await closeDocument(a, "Midterm 2023");
  await step(a, "hide the plan", { op: "click", target: "plan-toggle", by: "drive" });

  const wide = await step(a, "the window's size", { op: "frame" });
  await step(a, "720 by 560", { op: "frame", width: 720, height: 560 });
  for (let n = 0; n < 11; n++) await a.op({ op: "menu_click", path: ["View", "Bigger Text"] });
  await settle(a, 400);
  await shoot(a, "answer-bare-narrow-big", "Answer: the task alone at 720 by 560, the largest text");
  await step(a, "focus the small line", { op: "focus", target: "composer", by: "drive" });
  await step(a, "write on the small line", { op: "type", text: ANSWER });
  await settle(a, 300);
  await shoot(a, "answer-bare-narrow-big-typed", "Answer: words on the line at 720 by 560, the largest text");
  await turn(a, "⌘↑ in the small window");
  await settle(a, 400);
  await shoot(a, "answer-bare-narrow-big-open", "Answer: the lesson opened at 720 by 560, “Hide the lesson” at the top edge");
  await turn(a, "⌘↑ again in the small window");
  await step(a, "clear the small line", { op: "type", text: "", replace: true });
  await step(a, "the text back to its own size", { op: "menu_click", path: ["View", "Actual Size"] });
  if (wide.ok) await step(a, "the window's size again", { op: "frame", width: wide.frame.width, height: wide.frame.height });
  await settle(a, 400);

  await lineLook(a, "Soft field");
  await step(a, "back to the session", { op: "click", target: "tab-2", by: "drive" });
  await settle(a, 500);
  await shoot(a, "answer-soft-rest", "Answer: a task open at rest, the soft field");
  await step(a, "focus the soft line", { op: "focus", target: "composer", by: "drive" });
  await step(a, "write on the soft line", { op: "type", text: ANSWER });
  await settle(a, 300);
  await shoot(a, "answer-soft-typed", "Answer: words on the soft field, under the task alone");
  await turn(a, "⌘↑ on the soft field");
  await settle(a, 400);
  await shoot(a, "answer-soft-typed-open", "Answer: words on the soft field, under the whole lesson");
  await turn(a, "⌘↑ again on the soft field");
  await step(a, "clear the line, so Stuck shows", { op: "type", text: "", replace: true });
  await step(a, "stuck on the soft line", { op: "click", target: "stuck", by: "drive" });
  await settle(a, 300);
  await shoot(a, "answer-soft-stuck", "Answer: Stuck's row open on the soft field");
  await step(a, "close Stuck on the soft line", { op: "key", key: "Escape" });
  await step(a, "clear the soft line", { op: "type", text: "", replace: true });
  await lineLook(a, "Ruled line");
  await step(a, "the session, ruled", { op: "click", target: "tab-2", by: "drive" });
  await settle(a, 500);
  await shoot(a, "answer-ruled-rest", "Answer: a task open at rest, the ruled line");
  await step(a, "focus the ruled line", { op: "focus", target: "composer", by: "drive" });
  await step(a, "write on the ruled line", { op: "type", text: ANSWER });
  await settle(a, 300);
  await shoot(a, "answer-ruled-typed", "Answer: words on the ruled line, under the task alone");
  await turn(a, "⌘↑ on the ruled line");
  await settle(a, 400);
  await shoot(a, "answer-ruled-typed-open", "Answer: words on the ruled line, under the whole lesson");
  await turn(a, "⌘↑ again on the ruled line");
  await step(a, "clear the line, so Stuck shows", { op: "type", text: "", replace: true });
  await step(a, "stuck on the ruled line", { op: "click", target: "stuck", by: "drive" });
  await settle(a, 300);
  await shoot(a, "answer-ruled-stuck", "Answer: Stuck's row open on the ruled line");
  await step(a, "close Stuck on the ruled line", { op: "key", key: "Escape" });
  await step(a, "clear the ruled line", { op: "type", text: "", replace: true });
  await step(a, "a photo on the ruled line", { op: "attach", path: photo });
  await settle(a, 400);
  await shoot(a, "answer-ruled-attached", "Answer: a photo of working on the ruled line");
  await step(a, "take it off the ruled line", { op: "click", target: "×" });
  const ruledWide = await step(a, "the window's size, ruled", { op: "frame" });
  await step(a, "720 by 560, ruled", { op: "frame", width: 720, height: 560 });
  for (let n = 0; n < 11; n++) await a.op({ op: "menu_click", path: ["View", "Bigger Text"] });
  await step(a, "focus the small ruled line", { op: "focus", target: "composer", by: "drive" });
  await step(a, "write on the small ruled line", { op: "type", text: ANSWER });
  await settle(a, 400);
  await shoot(a, "answer-ruled-narrow-big-typed", "Answer: words on the ruled line at 720 by 560, the largest text");
  await step(a, "clear the small ruled line", { op: "type", text: "", replace: true });
  await step(a, "the text back to its own size, ruled", { op: "menu_click", path: ["View", "Actual Size"] });
  if (ruledWide.ok) await step(a, "the window's size again, ruled", { op: "frame", width: ruledWide.frame.width, height: ruledWide.frame.height });
  await lineLook(a, "Bare line");
  await step(a, "the session, bare", { op: "click", target: "tab-2", by: "drive" });
  await settle(a, 400);

  await step(a, "focus for a slow reply", { op: "focus", target: "composer", by: "drive" });
  await step(a, "ask for a slow reply", { op: "type", text: "VERYSLOW: and what does the 95% mean?" });
  await step(a, "send it as talk", { op: "key", key: "Enter", alt: true });
  await step(a, "the reply begins", { op: "wait_reply", timeout_ms: TURN_MS });
  await settle(a, 700);
  await shoot(a, "answer-bare-reply-arriving", "Answer: the tutor writing; the whole lesson is on the page");
  await step(a, "the slow reply ends", { op: "wait_idle", timeout_ms: TURN_MS });
  await step(a, "pose the task again", { op: "focus", target: "composer", by: "drive" });
  await step(a, "back to it", { op: "type", text: "back to the task" });
  await step(a, "send", { op: "key", key: "Enter", alt: true });
  await step(a, "the task again", { op: "wait_idle", timeout_ms: TURN_MS });
  await quit(a);
  const again = await launch("answer-again", home);
  await step(again, "the session again", { op: "click", target: "tab-2", by: "drive" });
  await settle(again, 1200);
  await looked(again, "open", "a session opened again with its task open");
  await shoot(again, "answer-bare-reopened", "Answer: a session closed and opened again with its task open");
  await lineLook(again, "Soft field");
  await quit(again);

  const { window: p } = await ownWindow("answer-plugin", pluginAgent, "plugin");
  await lineLook(p, "Bare line");
  await step(p, "the workspace", { op: "click", target: "tab-1", by: "drive" });
  await step(p, "open the workspace", { op: "click", target: "workspace-Intro Statistics", by: "drive" });
  await settle(p, 800);
  await step(p, "a new session", { op: "key", key: "n", meta: true });
  await settle(p, 800);
  await step(p, "focus the line", { op: "focus", target: "composer", by: "drive" });
  await step(p, "a task the record does not name", { op: "type", text: "A task, please.\n\n**Task.** A sample of 49 has s = 14. What is the standard error of the mean?" });
  await step(p, "send", { op: "key", key: "Enter" });
  await step(p, "the reply", { op: "wait_idle", timeout_ms: TURN_MS });
  await settle(p, 1500);
  await turn(p, "⌘↑ on the unsaved task");
  await looked(p, "folded", "a task found by its bold word");
  await shoot(p, "answer-bare-unsaved-task", "Answer: a task the tutor set but did not save (#98), found by its bold word");
  await step(p, "focus for permission", { op: "focus", target: "composer", by: "drive" });
  await step(p, "ask for something that needs permission", { op: "type", text: "PERMISSION: make the paper into a PDF" });
  await step(p, "send it as talk", { op: "key", key: "Enter", alt: true });
  await settle(p, 3000);
  await looked(p, null, "a permission card waiting");
  await shoot(p, "answer-bare-permission", "Answer: a permission card waiting; the whole lesson is on the page");
  await step(p, "allow once", { op: "click", target: "allow", by: "drive" });
  await step(p, "the reply ends", { op: "wait_idle", timeout_ms: TURN_MS });
  await lineLook(p, "Soft field");
  await quit(p);
}

async function noteStates() {
  const kept = JSON.parse(readFileSync(join(scratch, "window", "state.json"), "utf8"));
  const never = { MAGNESIUM_APP_INSTALL_TO: join(scratch, "never-installed") };
  const fake = (name, body) => {
    const path = join(scratch, name);
    writeFileSync(path, `#!/bin/sh\n${body}\n`, { mode: 0o755 });
    return path;
  };
  const newer = fake("bundled-newer", `[ "$1" = "--version" ] && { echo "magnesium 99.0.0"; exit 0; }\nexec '${runtime}' "$@"`);
  const older = fake("bundled-older", `[ "$1" = "--version" ] && { echo "magnesium 0.0.1"; exit 0; }\nexec '${runtime}' "$@"`);
  const sameNumber = fake("bundled-same", `[ "$1" = "--version" ] && { '${runtime}' --version | sed 's/+.*//; s/$/+0000000/'; exit 0; }\nexec '${runtime}' "$@"`);
  const signedOut = fake("claude-signed-out", `[ "$1 $2" = "auth status" ] && { echo '{"loggedIn": false, "authMethod": "none", "apiProvider": "firstParty"}'; exit 0; }\nexec '${agent}' "$@"`);
  const open = async (name, { withAgent = agent, bundled = newer, recent = kept.recent } = {}) => {
    const home = join(scratch, `window-${name}`);
    mkdirSync(home, { recursive: true });
    writeFileSync(join(home, "state.json"), JSON.stringify({ recent, folders: {}, engine: "direct" }, null, 2));
    const h = await launch(name, home, withAgent, { ...never, MAGNESIUM_APP_BUNDLED: bundled });
    await settle(h, 800);
    return h;
  };
  const focused = async (h, label) => {
    const where = await step(h, label, { op: "key", key: "Shift" });
    run.steps.push({ label: `${label}: the keyboard is on`, focused: where.focused ?? null });
    return String(where.focused ?? "");
  };

  const n = await open("note-newer");
  await shoot(n, "home-newer-program", "Home: this app carries a newer magnesium program");
  if (!/data-drive=start\b/.test(await focused(n, "where the keyboard is on Home"))) problem("note: the keyboard is not on Home's first row");
  await step(n, "720 by 560", { op: "frame", width: 720, height: 560 });
  await settle(n, 400);
  await shoot(n, "home-newer-program-narrow", "Home with the note, at 720 by 560");
  for (let at = 0; at < 11; at++) await n.op({ op: "menu_click", path: ["View", "Bigger Text"] });
  await settle(n, 400);
  await step(n, "to the foot", { op: "scroll", to: "bottom" });
  await settle(n, 300);
  await shoot(n, "home-newer-program-big", "Home with the note, at 720 by 560, the largest text, at its foot");
  await step(n, "the text back to its own size", { op: "menu_click", path: ["View", "Actual Size"] });
  await quit(n);
  for (const [name, bundled, stem, what] of [
    ["note-older", older, "home-older-program", "Home: this Mac has a newer magnesium program than this app"],
    ["note-same", sameNumber, "home-same-program", "Home: this app carries another build of the same version"],
  ]) {
    const h = await open(name, { bundled });
    await shoot(h, stem, what);
    await quit(h);
  }
  const one = await open("note-one", { recent: [kept.recent[1]] });
  await shoot(one, "home-newer-new-session", "Home with the note: the first row is New session");
  await step(one, "start a session", { op: "key", key: "Enter" });
  await step(one, "the first reply", { op: "wait_idle", timeout_ms: TURN_MS, quiet_ms: 2500 });
  await step(one, "Home", { op: "click", target: "home", by: "drive" });
  await settle(one, 800);
  await shoot(one, "home-newer-carry-on", "Home with the note: the first row carries a session on");
  if (!/data-drive=start\b/.test(await focused(one, "where the keyboard is on Home, carrying on"))) problem("note: the keyboard is not on the Carry on row");
  await quit(one);
  const signed = await open("note-signed-out", { withAgent: signedOut });
  await shoot(signed, "home-signed-out-newer", "Home: not signed in, and this app carries a newer program");
  await quit(signed);
  const none = await open("note-empty", { recent: [] });
  await shoot(none, "home-empty-newer", "Home with no workspace yet, and this app carries a newer program");
  await quit(none);
}

async function modelPick() {
  const m = await launch("model", join(scratch, "window"));
  await lineLook(m, "Bare line");
  await step(m, "open the workspace", { op: "click", target: "workspace-Intro Statistics", by: "drive" });
  await settle(m, 800);
  await step(m, "new session", { op: "key", key: "n", meta: true });
  await settle(m, 800);
  await step(m, "focus the line", { op: "focus", target: "composer", by: "drive" });
  await step(m, "start on Fable 5.2", { op: "key", key: "Enter" });
  await step(m, "the first task", { op: "wait_idle", timeout_ms: TURN_MS, quiet_ms: 2500 });
  const listShows = async (label, stem, what) => {
    await step(m, `more, ${label}`, { op: "click", target: "more", by: "drive" });
    await step(m, `the model list, ${label}`, { op: "click", target: "model", by: "drive" });
    await settle(m, 500);
    const read = await m.op({ op: "text" });
    const text = String(read.text ?? "");
    const fable = text.indexOf("Fable 5.2");
    const older = text.indexOf("Older models");
    run.steps.push({ label: `where Fable 5.2 is listed, ${label}`, fable, older });
    if (fable < 0 || (older >= 0 && fable > older)) problem(`${label}: the list does not show Fable 5.2 with the current models`);
    const list = await m.op({ op: "boxes", selector: ".session.in-front .model-list" });
    const rows = await m.op({ op: "boxes", selector: ".session.in-front .model-list .model-row" });
    const box = list.boxes?.[0];
    const cut = box ? (rows.boxes ?? []).filter((row) => row.top < Math.max(box.top, 0) - 1 || row.bottom > Math.min(box.bottom, list.view.height) + 1).map((row) => row.text) : ["no list"];
    run.steps.push({ label: `the model list's rows, ${label}`, list: box, rows: (rows.boxes ?? []).length, cut });
    if (!box || box.scrolls || cut.length > 0) problem(`${label}: the model list cuts off ${JSON.stringify(cut)}${box?.scrolls ? " and scrolls" : ""}`);
    await shoot(m, stem, what);
  };
  await listShows("in the session on Fable 5.2", "model-in-session", "The model list in a session on Fable 5.2");
  await step(m, "close the list", { op: "key", key: "Escape" });
  await step(m, "close the session", { op: "key", key: "w", meta: true });
  await settle(m, 800);
  await step(m, "a new session", { op: "key", key: "n", meta: true });
  await settle(m, 800);
  await listShows("in the next session", "model-next-session", "The model list in the session after one on Fable 5.2");
  await step(m, "older models", { op: "click", target: "model-older", by: "drive" });
  await settle(m, 400);
  await shoot(m, "model-next-session-older", "The older models in the session after one on Fable 5.2");
  await step(m, "close the older models", { op: "key", key: "Escape" });
  const wide = await m.op({ op: "frame" });
  await step(m, "a small window", { op: "frame", width: 720, height: 560 });
  await settle(m, 500);
  await listShows("at 720 by 560", "model-narrow", "The model list at 720 by 560");
  await step(m, "close the small list", { op: "key", key: "Escape" });
  if (wide.ok) await step(m, "the window's size again", { op: "frame", width: wide.frame.width, height: wide.frame.height });
  await step(m, "the Plan panel", { op: "click", target: "plan-toggle", by: "drive" });
  await settle(m, 600);
  await listShows("beside the Plan panel", "model-plan", "The model list in place of the menu, with the Plan panel open");
  await step(m, "close the list beside the panel", { op: "key", key: "Escape" });
  await step(m, "a small window with the panel", { op: "frame", width: 720, height: 560 });
  await settle(m, 500);
  await listShows("at 720 by 560 with the Plan panel", "model-plan-narrow", "The model list at 720 by 560 with the Plan panel open");
  await step(m, "close the small list beside the panel", { op: "key", key: "Escape" });
  if (wide.ok) await step(m, "the window's size again, after the panel", { op: "frame", width: wide.frame.width, height: wide.frame.height });
  await step(m, "the Plan panel closed", { op: "click", target: "plan-toggle", by: "drive" });
  await lineLook(m, "Soft field");
  await settle(m, 600);
  await listShows("on the soft field", "model-soft", "The model list on the soft field");
  await step(m, "close the soft list", { op: "key", key: "Escape" });
  await quit(m);
}


async function stepHeads() {
  const heads = async (w, want, label) => {
    const at = await w.op({ op: "session" });
    const found = at.heads ?? [];
    const spoken = at.spoken_heads ?? [];
    run.steps.push({ label, heads: found, spoken_heads: spoken, top_count: at.top_count });
    if (found.length > 0) problem(`${label}: step heads are drawn: ${JSON.stringify(found)}`);
    if (spoken.join(" | ") !== want.join(" | ")) problem(`${label}: the step heads a screen reader finds are ${JSON.stringify(spoken)}, not ${JSON.stringify(want)}`);
  };
  const both = ["Step 1 of 3: The standard error", "Step 2 of 3: A 95% interval"];
  const lessonSoFar = async (w, label) => {
    const at = await w.op({ op: "session" });
    if (at.page === "folded") await step(w, label, { op: "key", key: "ArrowUp", meta: true });
    await settle(w, 400);
  };
  const { home, window: s } = await ownWindow("steps");
  await step(s, "the text at its own size", { op: "menu_click", path: ["View", "Actual Size"] });
  await lineLook(s, "Bare line");
  await step(s, "the workspace", { op: "click", target: "tab-1", by: "drive" });
  await step(s, "open the workspace", { op: "click", target: "workspace-Intro Statistics", by: "drive" });
  await settle(s, 800);
  await step(s, "a new session", { op: "key", key: "n", meta: true });
  await settle(s, 800);
  const still = async (w, label, more) => {
    const read = await w.op({ op: "still", ms: 4000, send: true, ...more });
    if (!read.ok) {
      problem(`${label}: no still op (${read.error ?? "not ok"}); sent without measuring`);
      await step(w, `${label}: send`, { op: "key", key: "Enter", ...(more?.alt ? { alt: true } : {}) });
      await step(w, `${label}: the reply`, { op: "wait_idle", timeout_ms: TURN_MS, quiet_ms: 2500 });
      return read;
    }
    run.steps.push({ label: `${label}: still`, still: read });
    if (read.step_at === null || read.step_at === undefined) problem(`${label}: the window heard of no step`);
    const marked = read.marked_at ?? -1;
    const moved = (read.moves_after_end ?? []).filter((move) => move.at >= read.step_at && Math.abs(move.to - move.from) >= 0.5 && !(move.at >= marked && move.at <= marked + 50));
    const atStep = read.reply_top_at_step ?? {};
    if (atStep.before === null || atStep.after === null || Math.abs(atStep.after - atStep.before) >= 0.5 || moved.length > 0) problem(`${label}: the reply moved when the step was heard: ${JSON.stringify(read)}`);
    await step(w, `${label}: settled`, { op: "wait_idle", timeout_ms: TURN_MS, quiet_ms: 1500 });
    return read;
  };
  const one = ["Step 1 of 3: The standard error"];
  await step(s, "focus the line", { op: "focus", target: "composer", by: "drive" });
  const first = await still(s, "start, a short lesson");
  if (first.heads_after !== 0) problem("the first step's head was drawn over the reply in view");
  await step(s, "focus the answer", { op: "focus", target: "composer", by: "drive" });
  await step(s, "type the answer", { op: "type", text: ANSWER });
  await heads(s, [], "the first head, held while its reply is read");
  await step(s, "the task alone", { op: "key", key: "ArrowUp", meta: true });
  await settle(s, 400);
  await lessonSoFar(s, "the lesson so far, while writing");
  await heads(s, one, "the first head, drawn once the page folded");
  await step(s, "focus the answer again", { op: "focus", target: "composer", by: "drive" });
  const second = await still(s, "the answer that moves the lesson on");
  if (second.heads_after !== second.heads_before) problem("the second step's head was drawn over the reply in view");
  await heads(s, one, "the second head, held while its reply is read");
  for (const words of ["CITE: where is that in the slides?", "VERYSLOW: say a little more about the standard error"]) {
    await step(s, "focus for talk", { op: "focus", target: "composer", by: "drive" });
    await step(s, "write talk", { op: "type", text: words });
    await step(s, "send it as talk", { op: "key", key: "Enter", alt: true });
    await step(s, "the reply", { op: "wait_idle", timeout_ms: TURN_MS, quiet_ms: 2500 });
  }
  await lessonSoFar(s, "the lesson so far, after talk");
  await heads(s, both, "both heads, once the next message was sent");
  await step(s, "to the top", { op: "scroll", to: "top" });
  await settle(s, 400);
  await shoot(s, "steps-bare-top", "Steps: the lesson from its top, a head where each step began (bare line)");
  await step(s, "to the foot", { op: "scroll", to: "bottom" });
  await settle(s, 500);
  const edge = await s.op({ op: "session" });
  run.steps.push({ label: "the top edge, scrolled", top_count: edge.top_count });
  if (edge.top_count !== null) problem(`scrolled down, a top edge counts ${JSON.stringify(edge.top_count)}`);
  await shoot(s, "steps-bare-scrolled", "Steps: scrolled down, the top edge says how far through the route");
  await step(s, "to the second head", { op: "scroll", target: "A 95% interval" });
  await s.op({ op: "scroll", by: -120 });
  await settle(s, 400);
  await shoot(s, "steps-bare-second", "Steps: the second step's head, set in above the reply that moved on to it");

  await quit(s);
  const again = await launch("steps-again", home);
  await step(again, "the session again", { op: "click", target: "tab-2", by: "drive" });
  await settle(again, 1200);
  await lessonSoFar(again, "the lesson so far, opened again");
  await heads(again, both, "the session opened again");
  await step(again, "to the top, opened again", { op: "scroll", to: "top" });
  await settle(again, 400);
  await shoot(again, "steps-bare-reopened", "Steps: the session closed and opened again, its heads where they were");

  await lineLook(again, "Soft field");
  await step(again, "the session, soft", { op: "click", target: "tab-2", by: "drive" });
  await lessonSoFar(again, "the lesson so far, soft");
  await step(again, "to the top, soft", { op: "scroll", to: "top" });
  await settle(again, 400);
  await shoot(again, "steps-soft-top", "Steps: the lesson from its top on the soft field");
  await step(again, "to the foot, soft", { op: "scroll", to: "bottom" });
  await settle(again, 500);
  await shoot(again, "steps-soft-scrolled", "Steps: scrolled down on the soft field, the top edge counting");
  await lineLook(again, "Bare line");
  await step(again, "the session, bare again", { op: "click", target: "tab-2", by: "drive" });
  await lessonSoFar(again, "the lesson so far, bare again");

  const wide = await step(again, "the window's size", { op: "frame" });
  await step(again, "720 by 560", { op: "frame", width: 720, height: 560 });
  for (let n = 0; n < 11; n++) await again.op({ op: "menu_click", path: ["View", "Bigger Text"] });
  await settle(again, 400);
  await step(again, "to the top, big", { op: "scroll", to: "top" });
  await settle(again, 400);
  await shoot(again, "steps-bare-big-top", "Steps: 720 by 560 with the largest text, from the top");
  await step(again, "to the second head, big", { op: "scroll", target: "A 95% interval" });
  await again.op({ op: "scroll", by: -160 });
  await settle(again, 400);
  await shoot(again, "steps-bare-big-second", "Steps: 720 by 560 with the largest text, the second head and the top edge");
  await step(again, "the text back to its own size", { op: "menu_click", path: ["View", "Actual Size"] });
  if (wide.ok) await step(again, "the window's size again", { op: "frame", width: wide.frame.width, height: wide.frame.height });

  await lessonSoFar(again, "the lesson so far, long");
  await step(again, "to the end, long", { op: "scroll", to: "bottom" });
  await step(again, "focus, long", { op: "focus", target: "composer", by: "drive" });
  await step(again, "ask for a new route", { op: "type", text: "TEACH me the quadratic formula" });
  const long = await still(again, "a long lesson at its end", { alt: true });
  if (long.heads_after !== long.heads_before) problem("a head was drawn over the reply in view, in a long lesson");
  await step(again, "720 by 560 for the last step", { op: "frame", width: 720, height: 560 });
  for (let n = 0; n < 11; n++) await again.op({ op: "menu_click", path: ["View", "Bigger Text"] });
  await settle(again, 400);
  await step(again, "focus, past", { op: "focus", target: "composer", by: "drive" });
  await step(again, "a long reply that moves the lesson on", { op: "type", text: "LONGSTEP: and next?" });
  await step(again, "to the end, past", { op: "scroll", to: "bottom" });
  const past = await still(again, "read on past the reply's top", { past: true, alt: true });
  if (!past.scrolled_past) problem("the reply could not be scrolled above the view; the head drawn at once was not measured");
  const drawnPast = await again.op({ op: "session" });
  run.steps.push({ label: "read on past the reply's top: heads", heads: drawnPast.heads });
  if (!(drawnPast.heads ?? []).includes("Step 3 of 3: A test of the mean")) problem("read on past the reply, its step's head was not drawn at once");
  await step(again, "the text back to its own size, past", { op: "menu_click", path: ["View", "Actual Size"] });
  if (wide.ok) await step(again, "the window's size again, past", { op: "frame", width: wide.frame.width, height: wide.frame.height });
  await quit(again);
}

try {
  if (process.env.PAGES_ONLY === "steps") {
    await stepHeads();
    throw "only";
  }
  if (process.env.PAGES_ONLY === "model") {
    await modelPick();
    throw "only";
  }
  if (process.env.PAGES_ONLY === "paper") {
    await paperStates();
    throw "only";
  }

  if (process.env.PAGES_ONLY === "work") {
    await workRecord();
    await repairRecord();
    throw "only";
  }
  if (process.env.PAGES_ONLY === "answer") {
    await answerPages();
    throw "only";
  }
  if (process.env.PAGES_ONLY === "note") {
    await noteStates();
    throw "only";
  }
  const emptyHome = join(scratch, "window-empty");
  mkdirSync(emptyHome, { recursive: true });
  const empty = await launch("empty", emptyHome);
  await shoot(empty, "home-empty", "Home, before any workspace");
  await quit(empty);

  const w = await launch("main", join(scratch, "window"));
  await shoot(w, "home", "Home, three workspaces, no session yet");

  await step(w, "open the workspace", { op: "click", target: "workspace-Intro Statistics", by: "drive" });
  await settle(w, 800);
  await shoot(w, "workspace", "Workspace: Intro Statistics, its past papers and no other material");
  await step(w, "back home for a note", { op: "menu_click", path: ["View", "Home"] });
  await step(w, "open Linear Algebra", { op: "click", target: "workspace-Linear Algebra", by: "drive" });
  await settle(w, 800);
  await shoot(w, "workspace-no-plan", "Workspace with no plan: New session first, the material folded to its count");
  await step(w, "the material part", { op: "click", target: "material-part", by: "drive" });
  await step(w, "open the material", { op: "click", target: "material", by: "drive" });
  await settle(w, 300);
  await step(w, "open its note", { op: "click", target: "Week 3 eigenvalues" });
  await settle(w, 1000);
  await shoot(w, "material", "A note of the material, opened from the workspace");
  await closeDocument(w, "Week 3 eigenvalues");
  await step(w, "back to Home", { op: "menu_click", path: ["View", "Home"] });
  await step(w, "Intro Statistics again", { op: "click", target: "workspace-Intro Statistics", by: "drive" });
  await settle(w, 600);
  await step(w, "the material part again", { op: "click", target: "material-part", by: "drive" });
  await step(w, "paste text", { op: "click", target: "Paste text…" });
  await settle(w);
  await shoot(w, "paste", "Paste text as material");
  await step(w, "close the paste sheet", { op: "key", key: "Escape" });

  await step(w, "new session", { op: "key", key: "n", meta: true });
  await settle(w, 800);
  await shoot(w, "session-rest", "Session: a new session before it starts");
  await step(w, "focus the line", { op: "focus", target: "composer", by: "drive" });
  await step(w, "start", { op: "key", key: "Enter" });
  await step(w, "the first task", { op: "wait_idle", timeout_ms: TURN_MS, quiet_ms: 2500 });
  await shoot(w, "session-task", "Session: the tutor's first task, the answer line open");
  await step(w, "stuck", { op: "click", target: "stuck", by: "drive" });
  await settle(w, 300);
  await shoot(w, "session-stuck", "Session: Stuck's row open in the line, under the open task");
  await step(w, "close Stuck", { op: "key", key: "Escape" });
  await step(w, "focus the answer", { op: "focus", target: "composer", by: "drive" });
  await step(w, "type the answer", { op: "type", text: ANSWER });
  await step(w, "send", { op: "key", key: "Enter" });
  await step(w, "marked", { op: "wait_idle", timeout_ms: TURN_MS });
  {
    const at = await w.op({ op: "session" });
    if ((at.heads ?? []).length > 0) problem(`the lesson draws step heads: ${JSON.stringify(at.heads)}`);
  }
  await shoot(w, "session-marked", "Session: an answer marked by the record, the next task open");
  await step(w, "more", { op: "click", target: "more", by: "drive" });
  await step(w, "symbols", { op: "click", target: "symbols", by: "drive" });
  await settle(w, 300);
  await shoot(w, "session-symbols", "Session: the symbol row under the answer line");
  await step(w, "more again", { op: "click", target: "more", by: "drive" });
  await step(w, "close the symbols", { op: "click", target: "symbols", by: "drive" });

  await step(w, "show the plan", { op: "click", target: "plan-toggle", by: "drive" });
  await settle(w, 600);
  await shoot(w, "session-plan", "Session with the plan panel shown");
  await step(w, "focus the line", { op: "focus", target: "composer", by: "drive" });
  await step(w, "ask for a change", { op: "type", text: CHANGE });
  await step(w, "send the change", { op: "key", key: "Enter" });
  await step(w, "the plan changes", { op: "wait_idle", timeout_ms: TURN_MS });
  await shoot(w, "session-plan-changed", "Session after the tutor changed the plan, panel shown");
  await step(w, "focus the line to ask for a citation", { op: "focus", target: "composer", by: "drive" });
  await step(w, "ask for a citation", { op: "type", text: "CITE: where is that in the slides?" });
  await step(w, "send the citation request", { op: "key", key: "Enter" });
  await step(w, "the citation", { op: "wait_idle", timeout_ms: TURN_MS });
  await step(w, "open the cited page", { op: "click", target: "Midterm 2023, p. 2" });
  await settle(w, 1800);
  await shoot(w, "session-document", "Session: a page the tutor cited, opened from its link, while a task is open");
  const expanded = await w.op({ op: "click", target: "panel-expand", by: "drive" });
  if (expanded.ok) {
    await settle(w, 900);
    await shoot(w, "session-document-expanded", "Session: the document expanded to fill the session");
    await step(w, "put it beside again", { op: "click", target: "panel-expand", by: "drive" });
    await settle(w, 400);
  }
  await closeDocument(w, "Midterm 2023");
  await step(w, "scroll up", { op: "scroll", to: "top" });
  await settle(w, 300);
  await shoot(w, "session-earlier", "Session scrolled to its start");
  await step(w, "scroll down", { op: "scroll", to: "bottom" });
  await step(w, "hide the plan", { op: "click", target: "plan-toggle", by: "drive" });

  await step(w, "focus the line again", { op: "focus", target: "composer", by: "drive" });
  await step(w, "ask for a slow reply", { op: "type", text: "VERYSLOW: say a little more about the standard error" });
  await step(w, "send it", { op: "key", key: "Enter" });
  await step(w, "the reply begins", { op: "wait_reply", timeout_ms: TURN_MS });
  await settle(w, 700);
  await shoot(w, "session-reply", "Session: the tutor's reply arriving");
  await step(w, "the reply ends", { op: "wait_idle", timeout_ms: TURN_MS });

  await step(w, "attach a photo", { op: "attach", path: photo });
  await settle(w, 400);
  await shoot(w, "session-attached", "Session: a photo on the line, before sending");
  await step(w, "take it off", { op: "click", target: "×" });

  await step(w, "⌘K", { op: "key", key: "k", meta: true });
  await settle(w, 300);
  await shoot(w, "commands", "⌘K over a session");
  await step(w, "switch workspace", { op: "click", target: "command-switch", by: "drive" });
  await settle(w, 300);
  await shoot(w, "switch", "⌘K: switch workspace");
  await step(w, "close ⌘K", { op: "key", key: "Escape" });

  await step(w, "settings", { op: "menu_click", path: ["Magnesium", "Settings…"] });
  await settle(w, 500);
  await shoot(w, "settings", "Settings, from the top: Reading");
  for (const [section, stem] of [
    ["Appearance", "settings-appearance"],
    ["Keys", "settings-keys"],
    ["Lessons", "settings-lessons"],
  ]) {
    await step(w, `settings: ${section}`, { op: "scroll", target: section });
    await w.op({ op: "scroll", by: -40 });
    await settle(w, 300);
    await shoot(w, stem, `Settings: ${section}`);
  }
  await step(w, "settings: the end", { op: "scroll", to: "bottom" });
  await settle(w, 300);
  await shoot(w, "settings-about", "Settings: Lessons and About, at the end");
  await step(w, "settings: Appearance again", { op: "scroll", target: "Appearance" });
  await w.op({ op: "scroll", by: -40 });
  await step(w, "open the ground's colours", { op: "click", target: "colour-ground-light", by: "drive" });
  await settle(w, 300);
  await shoot(w, "settings-colour", "Settings: the ground's colours open");
  await step(w, "close the ground's colours", { op: "click", target: "colour-ground-light", by: "drive" });

  await step(w, "your line: bare", { op: "click", target: "Bare line" });
  await step(w, "the session", { op: "click", target: "tab-2", by: "drive" });
  await settle(w, 500);
  await shoot(w, "session-bare", "Session: the line drawn bare");
  await step(w, "focus the bare line", { op: "focus", target: "composer", by: "drive" });
  await step(w, "write on it", { op: "type", text: ANSWER });
  await settle(w, 300);
  await shoot(w, "session-bare-typed", "Session: words on the bare line");
  await step(w, "clear the line, so Stuck shows", { op: "type", text: "", replace: true });
  await step(w, "stuck", { op: "click", target: "stuck", by: "drive" });
  await settle(w, 300);
  await shoot(w, "session-bare-stuck", "Session: Stuck open on the bare line");
  await step(w, "close Stuck", { op: "key", key: "Escape" });
  await step(w, "more on the bare line", { op: "click", target: "more", by: "drive" });
  await step(w, "symbols on the bare line", { op: "click", target: "symbols", by: "drive" });
  await step(w, "clear the line, so Stuck shows", { op: "type", text: "", replace: true });
  await step(w, "stuck with the symbols open", { op: "click", target: "stuck", by: "drive" });
  await settle(w, 300);
  await shoot(w, "session-bare-stuck-symbols", "Session: Stuck open on the bare line, the symbols open under it");
  await step(w, "close Stuck again", { op: "key", key: "Escape" });
  await step(w, "close the symbols on the bare line", { op: "key", key: "Escape" });
  await step(w, "clear the line", { op: "type", text: "", replace: true });
  await step(w, "attach a photo on the bare line", { op: "attach", path: photo });
  await settle(w, 400);
  await shoot(w, "session-bare-attached", "Session: a photo on the bare line, before sending");
  await step(w, "take it off the bare line", { op: "click", target: "×" });
  await step(w, "focus the bare line for a slow reply", { op: "focus", target: "composer", by: "drive" });
  await step(w, "ask for a slow reply on the bare line", { op: "type", text: "VERYSLOW: and the margin of error?" });
  await step(w, "send it from the bare line", { op: "key", key: "Enter" });
  await step(w, "the reply begins over the bare line", { op: "wait_reply", timeout_ms: TURN_MS });
  await settle(w, 700);
  await shoot(w, "session-bare-reply", "Session: the tutor's reply arriving, the bare line under it saying how to stop it");
  await step(w, "the reply ends over the bare line", { op: "wait_idle", timeout_ms: TURN_MS });
  const wide = await step(w, "the window's size", { op: "frame" });
  await step(w, "720 by 560, bare", { op: "frame", width: 720, height: 560 });
  for (let n = 0; n < 11; n++) await w.op({ op: "menu_click", path: ["View", "Bigger Text"] });
  await step(w, "focus the small bare line", { op: "focus", target: "composer", by: "drive" });
  await step(w, "write on the small bare line", { op: "type", text: ANSWER });
  await step(w, "clear the line, so Stuck shows", { op: "type", text: "", replace: true });
  await step(w, "stuck on the small bare line", { op: "click", target: "stuck", by: "drive" });
  await settle(w, 400);
  await shoot(w, "session-bare-narrow-stuck", "Session: Stuck open on the bare line at 720 by 560, the largest text");
  await step(w, "close Stuck on the small bare line", { op: "key", key: "Escape" });
  await step(w, "clear the small bare line", { op: "type", text: "", replace: true });
  await step(w, "the text back to its own size, bare", { op: "menu_click", path: ["View", "Actual Size"] });
  if (wide.ok) await step(w, "the window's size again", { op: "frame", width: wide.frame.width, height: wide.frame.height });
  await step(w, "a new session on the bare line", { op: "key", key: "n", meta: true });
  await settle(w, 800);
  await shoot(w, "session-rest-bare", "Session: a new session before it starts, the line bare");
  await step(w, "close the new session", { op: "key", key: "w", meta: true });
  await settle(w, 300);

  await step(w, "settings for the ruled line", { op: "menu_click", path: ["Magnesium", "Settings…"] });
  await step(w, "your line: ruled", { op: "click", target: "Ruled line" });
  await step(w, "settings: Your line", { op: "scroll", target: "Your line" });
  await w.op({ op: "scroll", by: -330 });
  await settle(w, 300);
  await shoot(w, "settings-line-ruled", "Settings: Your line on the ruled line, the sample drawn on it");
  await step(w, "the session, ruled", { op: "click", target: "tab-2", by: "drive" });
  await settle(w, 500);
  await shoot(w, "session-ruled", "Session: the line ruled");
  await step(w, "focus the ruled line", { op: "focus", target: "composer", by: "drive" });
  await step(w, "write on the ruled line", { op: "type", text: ANSWER });
  await settle(w, 300);
  await shoot(w, "session-ruled-typed", "Session: words on the ruled line");
  await step(w, "clear the line, so Stuck shows", { op: "type", text: "", replace: true });
  await step(w, "stuck on the ruled line", { op: "click", target: "stuck", by: "drive" });
  await settle(w, 300);
  await shoot(w, "session-ruled-stuck", "Session: Stuck open on the ruled line");
  await step(w, "close Stuck on the ruled line", { op: "key", key: "Escape" });
  await step(w, "clear the ruled line", { op: "type", text: "", replace: true });
  await step(w, "attach a photo on the ruled line", { op: "attach", path: photo });
  await settle(w, 400);
  await shoot(w, "session-ruled-attached", "Session: a photo on the ruled line, before sending");
  await step(w, "take it off the ruled line", { op: "click", target: "×" });
  const ruledWide = await step(w, "the window's size, ruled", { op: "frame" });
  await step(w, "720 by 560, ruled", { op: "frame", width: 720, height: 560 });
  for (let n = 0; n < 11; n++) await w.op({ op: "menu_click", path: ["View", "Bigger Text"] });
  await step(w, "focus the small ruled line", { op: "focus", target: "composer", by: "drive" });
  await step(w, "write on the small ruled line", { op: "type", text: ANSWER });
  await step(w, "clear the line, so Stuck shows", { op: "type", text: "", replace: true });
  await step(w, "stuck on the small ruled line", { op: "click", target: "stuck", by: "drive" });
  await settle(w, 400);
  await shoot(w, "session-ruled-narrow-stuck", "Session: Stuck open on the ruled line at 720 by 560, the largest text");
  await step(w, "close Stuck on the small ruled line", { op: "key", key: "Escape" });
  await step(w, "clear the small ruled line", { op: "type", text: "", replace: true });
  await step(w, "the text back to its own size, ruled", { op: "menu_click", path: ["View", "Actual Size"] });
  if (ruledWide.ok) await step(w, "the window's size again, ruled", { op: "frame", width: ruledWide.frame.width, height: ruledWide.frame.height });
  await step(w, "a new session on the ruled line", { op: "key", key: "n", meta: true });
  await settle(w, 800);
  await shoot(w, "session-rest-ruled", "Session: a new session before it starts, the line ruled");
  await step(w, "close the ruled new session", { op: "key", key: "w", meta: true });
  await settle(w, 300);
  await step(w, "settings again", { op: "menu_click", path: ["Magnesium", "Settings…"] });
  await step(w, "your line: bare", { op: "click", target: "Bare line" });
  await settle(w, 300);

  await step(w, "home", { op: "click", target: "tab-1", by: "drive" });
  await settle(w, 300);
  await step(w, "‹ Home", { op: "menu_click", path: ["View", "Home"] });
  await settle(w, 600);
  await shoot(w, "home-recent", "Home with a session to carry on; three tabs open");
  await step(w, "workspace again", { op: "click", target: "workspace-Intro Statistics", by: "drive" });
  await settle(w, 800);
  await shoot(w, "workspace-next", "Workspace with a session: the plan's next item, then the earlier sessions");
  await step(w, "to the foot", { op: "scroll", to: "bottom" });
  await settle(w, 300);
  await shoot(w, "workspace-work", "Workspace with a session, at its foot: each skill's days in Your work");
  await step(w, "back to the top", { op: "scroll", to: "top" });
  await step(w, "the papers part", { op: "click", target: "papers", by: "drive" });
  await step(w, "open the past paper", { op: "click", target: "Midterm 2023" });
  await settle(w, 1800);
  await shoot(w, "workspace-document", "Workspace: a past paper opened from its name");
  await closeDocument(w, "Midterm 2023");

  const planFile = join(scratch, "Intro-Statistics", "Study", "midterm-2", "plan.md");
  const planText = readFileSync(planFile, "utf8");
  writeFileSync(planFile, planText.replace(/\| to do \|/g, "| done 2026-12-05, 60 min |"));
  await step(w, "‹ Home, every item done", { op: "menu_click", path: ["View", "Home"] });
  await settle(w, 800);
  await shoot(w, "home-all-done", "Home when every item on the plan is done: the session carried on");
  await step(w, "the workspace, every item done", { op: "click", target: "workspace-Intro Statistics", by: "drive" });
  await settle(w, 800);
  await shoot(w, "workspace-all-done", "Workspace when every item on the plan is done");
  writeFileSync(planFile, planText);
  await step(w, "‹ Home, small window", { op: "menu_click", path: ["View", "Home"] });
  await step(w, "720 by 560", { op: "frame", width: 720, height: 560 });
  await settle(w, 800);
  await shoot(w, "home-narrow", "Home at 720 by 560");
  for (let n = 0; n < 11; n++) await w.op({ op: "menu_click", path: ["View", "Bigger Text"] });
  await settle(w, 400);
  await shoot(w, "home-big", "Home at 720 by 560, the largest text");
  await step(w, "the text back to its own size", { op: "menu_click", path: ["View", "Actual Size"] });

  const menu = await step(w, "the menu bar", { op: "menu" });
  writeFileSync(join(out, "menu.json"), JSON.stringify(menu.menu ?? menu, null, 2));
  const errors = await step(w, "errors", { op: "errors" });
  if (errors.ok && errors.errors.length > 0) problem(`errors on the page: ${errors.errors.join(" | ")}`);
  await quit(w);

  const pluginHome = join(scratch, "window-plugin");
  mkdirSync(pluginHome, { recursive: true });
  const kept = JSON.parse(readFileSync(join(scratch, "window", "state.json"), "utf8"));
  const unset = join(scratch, "Reading-Group");
  mkdirSync(unset, { recursive: true });
  writeFileSync(join(unset, "chapter-1-notes.md"), "# Chapter 1\n\nMade-up notes.\n");
  writeFileSync(join(pluginHome, "state.json"), JSON.stringify({ recent: [...kept.recent, unset], folders: {}, engine: "plugin" }, null, 2));
  const p = await launch("plugin", pluginHome, pluginAgent);
  await step(p, "open the workspace", { op: "click", target: "workspace-Intro Statistics", by: "drive" });
  await settle(p, 800);
  await step(p, "new session", { op: "key", key: "n", meta: true });
  await settle(p, 800);
  await step(p, "focus the line", { op: "focus", target: "composer", by: "drive" });
  await step(p, "ask for something that needs permission", { op: "type", text: "PERMISSION: make the paper into a PDF" });
  await step(p, "send", { op: "key", key: "Enter" });
  await settle(p, 3000);
  const lineLook = async (which) => {
    await step(p, `settings for the ${which}`, { op: "menu_click", path: ["Magnesium", "Settings…"] });
    await step(p, `your line: ${which}`, { op: "click", target: which });
    await step(p, "the session", { op: "click", target: "tab-2", by: "drive" });
    await settle(p, 500);
  };
  const cardShots = async (stem, what) => {
    for (const [which, suffix, words] of [
      ["Bare line", "-bare", ", on the bare line"],
      ["Ruled line", "-ruled", ", on the ruled line"],
      ["Soft field", "", ""],
    ]) {
      await lineLook(which);
      await step(p, `${stem}: the keyboard on the line`, { op: "focus", target: "composer", by: "drive" });
      await settle(p, 300);
      await shoot(p, `${stem}-line${suffix}`, `${what}, the keyboard still on the line${words}`);
      await step(p, `${stem}: ⇧⇥ to the card`, { op: "key", key: "Tab", shift: true });
      await settle(p, 300);
      await shoot(p, `${stem}${suffix}`, `${what}, the keyboard on the card${words}`);
    }
  };
  await cardShots("session-permission", "Session: the tutor asks permission (Claude Code engine)");
  await step(p, "allow once", { op: "click", target: "allow", by: "drive" });
  await step(p, "the reply ends", { op: "wait_idle", timeout_ms: TURN_MS });
  await step(p, "focus the line for the plan", { op: "focus", target: "composer", by: "drive" });
  await step(p, "ask to change the plan", { op: "type", text: "PLANEDIT: move the lab report to Friday" });
  await step(p, "send the plan change", { op: "key", key: "Enter" });
  await settle(p, 3000);
  await cardShots("session-permission-plan", "Session: the tutor asks to change the plan");
  await step(p, "refuse the plan change", { op: "click", target: "Refuse" });
  await step(p, "the plan reply ends", { op: "wait_idle", timeout_ms: TURN_MS });
  await step(p, "focus the line for outside", { op: "focus", target: "composer", by: "drive" });
  await step(p, "ask to read outside", { op: "type", text: "OUTSIDE: read my reading list" });
  await step(p, "send the outside read", { op: "key", key: "Enter" });
  await settle(p, 3000);
  await cardShots("session-permission-outside", "Session: the tutor asks to read a file outside the course");
  await step(p, "refuse the outside read", { op: "click", target: "Refuse" });
  await step(p, "the outside reply ends", { op: "wait_idle", timeout_ms: TURN_MS });
  await lineLook("Bare line");
  await step(p, "focus the line for the model", { op: "focus", target: "composer", by: "drive" });
  await step(p, "a model the account cannot use", { op: "type", text: "NOMODEL: and the intercept?" });
  await step(p, "send it", { op: "key", key: "Enter" });
  await step(p, "the notice", { op: "wait_idle", timeout_ms: TURN_MS });
  await settle(p, 500);
  await shoot(p, "session-model-unavailable-bare", "Session: a model the account cannot use, on the bare line");
  await step(p, "pick a model", { op: "click", target: "pick-model", by: "drive" });
  await settle(p, 500);
  await shoot(p, "session-model-unavailable-list-bare", "Session: Pick a model opens the list of models");
  await step(p, "close the list", { op: "key", key: "Escape" });
  await step(p, "settings again", { op: "menu_click", path: ["Magnesium", "Settings…"] });
  await step(p, "your line: soft", { op: "click", target: "Soft field" });
  await step(p, "the session again", { op: "click", target: "tab-2", by: "drive" });
  await settle(p, 500);
  await shoot(p, "session-model-unavailable", "Session: a model the account cannot use");
  await step(p, "clear the line", { op: "type", text: "", replace: true });
  await step(p, "focus the line again", { op: "focus", target: "composer", by: "drive" });
  await step(p, "hit the usage limit", { op: "type", text: "LIMIT" });
  await step(p, "send it", { op: "key", key: "Enter" });
  await step(p, "the error", { op: "wait_idle", timeout_ms: TURN_MS });
  await settle(p, 500);
  await shoot(p, "session-error", "Session: the reply stopped by an error (a usage limit)");
  await step(p, "home for the unset folder", { op: "click", target: "tab-1", by: "drive" });
  await settle(p, 300);
  await step(p, "‹ Home for the unset folder", { op: "menu_click", path: ["View", "Home"] });
  await settle(p, 500);
  await step(p, "open the folder", { op: "click", target: "Reading" });
  await settle(p, 800);
  await shoot(p, "workspace-not-set-up", "Workspace: a folder Magnesium is not set up in");
  await quit(p);

  await paperStates();

  await answerPages();
  await workRecord();
  await repairRecord();

  const newer = join(scratch, "bundled-magnesium");
  writeFileSync(newer, `#!/bin/sh\n[ "$1" = "--version" ] && { echo "magnesium 99.0.0"; exit 0; }\nexec '${runtime}' "$@"\n`, { mode: 0o755 });
  const replaceHome = join(scratch, "window-replace");
  mkdirSync(replaceHome, { recursive: true });
  writeFileSync(join(replaceHome, "state.json"), JSON.stringify({ recent: kept.recent, folders: {}, engine: "direct" }, null, 2));
  const n = await launch("replace", replaceHome, agent, { MAGNESIUM_APP_BUNDLED: newer, MAGNESIUM_APP_INSTALL_TO: join(scratch, "never-installed") });
  await settle(n, 800);
  await shoot(n, "home-newer-program", "Home: this app carries a newer magnesium program");
  await step(n, "open the workspace before choosing", { op: "click", target: "workspace-Intro Statistics", by: "drive" });
  await settle(n, 800);
  await step(n, "a new session before choosing", { op: "key", key: "n", meta: true });
  await settle(n, 800);
  await step(n, "focus the line", { op: "focus", target: "composer", by: "drive" });
  await step(n, "start the lesson", { op: "key", key: "Enter" });
  await step(n, "the first task, on the installed copy", { op: "wait_idle", timeout_ms: TURN_MS, quiet_ms: 2500 });
  const before = await n.op({ op: "text" });
  if (/not set up for lessons/.test(String(before.text ?? ""))) problem("replace: the lesson did not start before choosing a copy");
  const opened = await n.op({ op: "session" });
  if (!opened.ok || opened.phase !== "lesson" || !opened.task) problem(`replace: no task in the lesson before choosing a copy: ${JSON.stringify(opened)}`);
  await shoot(n, "session-different-program", "Session: a lesson on the copy already on this Mac, before choosing");
  await quit(n);

  const homeWith = async (name, stem, what, { withAgent = agent, more = {}, recent = kept.recent } = {}) => {
    const home = join(scratch, `window-${name}`);
    mkdirSync(home, { recursive: true });
    writeFileSync(join(home, "state.json"), JSON.stringify({ recent, folders: {}, engine: "direct" }, null, 2));
    const h = await launch(name, home, withAgent, more);
    await settle(h, 800);
    await shoot(h, stem, what);
    await quit(h);
  };
  const never = { MAGNESIUM_APP_INSTALL_TO: join(scratch, "never-installed") };
  const fake = (name, body) => {
    const path = join(scratch, name);
    writeFileSync(path, `#!/bin/sh\n${body}\n`, { mode: 0o755 });
    return path;
  };
  const older = fake("bundled-older", `[ "$1" = "--version" ] && { echo "magnesium 0.0.1"; exit 0; }\nexec '${runtime}' "$@"`);
  const sameNumber = fake("bundled-same", `[ "$1" = "--version" ] && { '${runtime}' --version | sed 's/+.*//; s/$/+0000000/'; exit 0; }\nexec '${runtime}' "$@"`);
  const tooOld = fake("magnesium-too-old", `[ "$1" = digest ] && [ "$PWD" = / ] && { echo '{"window_features": 1}'; exit 0; }\nexec '${runtime}' "$@"`);
  const signedOut = fake("claude-signed-out", `[ "$1 $2" = "auth status" ] && { echo '{"loggedIn": false, "authMethod": "none", "apiProvider": "firstParty"}'; exit 0; }\nexec '${agent}' "$@"`);
  await homeWith("older", "home-older-program", "Home: this Mac has a newer magnesium program than this app", { more: { ...never, MAGNESIUM_APP_BUNDLED: older } });
  await homeWith("same", "home-same-program", "Home: this app carries another build of the same version", { more: { ...never, MAGNESIUM_APP_BUNDLED: sameNumber } });
  await homeWith("too-old", "home-too-old", "Home: the program on this Mac is too old for this window", { more: { ...never, MAGNESIUM_APP_RUNTIME: tooOld, MAGNESIUM_APP_BUNDLED: newer } });
  await homeWith("signed-out", "home-signed-out", "Home: Claude Code is not signed in", { withAgent: signedOut });
  await homeWith("signed-out-newer", "home-signed-out-newer", "Home: not signed in, and this app carries a newer program", { withAgent: signedOut, more: { ...never, MAGNESIUM_APP_BUNDLED: newer } });
  await homeWith("no-claude", "home-no-claude", "Home: Claude Code is not on this Mac", { withAgent: join(scratch, "no-claude-here") });
  await homeWith("one", "home-one", "Home: one workspace, with a plan, never studied in", { recent: [kept.recent[0]] });
  await homeWith("one-no-plan", "home-one-no-plan", "Home: one workspace, no plan, never studied in", { recent: [kept.recent[1]] });
} catch (error) {
  if (error !== "only") problem(`stopped: ${error?.stack ?? error}`);
}

run.finished = new Date().toISOString();
save();
console.log(run.problems.length === 0 ? `pages: ${run.shots.length} pages in ${out}` : `pages: ${run.problems.length} problem(s); see ${join(out, "run.json")}`);
process.exit(run.problems.length === 0 ? 0 : 1);
