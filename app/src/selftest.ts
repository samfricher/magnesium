import type { Actions } from "./App";
import { shared } from "./boot";
import { drawBlocks } from "./blocks";
import { attachedWords, splitAttached, tutorText, type LessonTurn } from "./lesson";
import { tinyPdf } from "./demoPdf";
import { drawPage, openPdf } from "./pdf";
import { hasTask, renderInline, renderMarkdown, renderPlain, setSourcesApart, withoutOpenMath } from "./render";
import { comboOf, keyName, parseCombo, keepPlace, placeKey, type Place } from "./prefs";
import { sourceRef } from "./sources";
import { readingSpot } from "./reading";
import { whenShown } from "./shown";
import { rebuild } from "./rebuild";
import { FIRST_PAGE, pageOf } from "./ahead";
import type { Core, Mark, PhotosArrived, Turn as SavedTurn } from "./types";
import { minuteOf } from "./marks";
import { withoutPaths } from "./words";
import { boxOf } from "./lineBox";
import { CONFIDENCE } from "./draft";
import { scaled } from "./clock";
import { TYPING_MS } from "./surface/Conversation";

const wait = (ms: number) => new Promise((done) => window.setTimeout(done, ms));
const ONLY_FILE = "selftest-only.txt";
let lastKeyAt = -Infinity;
window.addEventListener("keydown", () => (lastKeyAt = performance.now()), true);

const longWaits: [string, number][] = [];
function waited(what: string, started: number): void {
  const ms = Date.now() - started;
  if (ms >= 1000) longWaits.push([what, ms]);
}

async function until(what: string, test: () => boolean, limitMs = 30_000): Promise<void> {
  const started = Date.now();
  while (!test()) {
    if (Date.now() - started > limitMs) throw new Error(`timed out waiting for ${what}`);
    await wait(50);
  }
  waited(what, started);
}

function within<T>(what: string, work: Promise<T>, limitMs = 20_000): Promise<T> {
  return Promise.race([work, new Promise<T>((_, no) => window.setTimeout(() => no(new Error(`${what} did not finish in ${limitMs / 1000} s`)), limitMs))]);
}

function press(key: string, mods: { meta?: boolean; shift?: boolean } = {}) {
  const target = (document.activeElement as HTMLElement | null) ?? document.body;
  target.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, metaKey: Boolean(mods.meta), shiftKey: Boolean(mods.shift) }));
}

function noRawFiles(where: string): void {
  const text = document.body.innerText;
  const found = [/Study\/[\w-]/, /\/Users\//, /\.magnesium/, /plan\.md/, /state\.json/, /settings\.conf/, /^#{1,3} /m, /\| --- \|/].find((pattern) => pattern.test(text));
  if (found) throw new Error(`${where} shows a path or file text (${found}): ${text.slice(0, 200)}`);
}

const NOT_THE_WINDOWS = '.tutor, .you, .said-quote, .question, .line, .course, .page-title, [role="tab"], [role="listitem"], script, style';
const RETIRED = [/\bworkspaces?\b/i, /\bstudy folders?\b/i, /\bcourse material\b/i, /\bthis course\b/i, /\bcourse page\b/i, /\bthis folder\b/i, /\bCourses\b/];

function noRetiredNames(where: string): void {
  const pieces: string[] = [];
  const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
  for (let node = walker.nextNode(); node; node = walker.nextNode()) {
    if (!node.parentElement?.closest(NOT_THE_WINDOWS)) pieces.push(node.textContent ?? "");
  }
  for (const element of Array.from(document.body.querySelectorAll<HTMLElement>("[placeholder], [aria-label], [title]"))) {
    if (element.closest(NOT_THE_WINDOWS)) continue;
    for (const name of ["placeholder", "aria-label", "title"]) pieces.push(element.getAttribute(name) ?? "");
  }
  for (const piece of pieces) {
    const found = RETIRED.find((pattern) => pattern.test(piece));
    if (found) throw new Error(`${where} names a space by an old name (${found}): ${JSON.stringify(piece.trim().slice(0, 160))}`);
  }
}

async function untilSo(what: string, test: () => Promise<boolean>, limitMs = 10_000): Promise<void> {
  const started = Date.now();
  while (!(await test())) {
    if (Date.now() - started > limitMs) throw new Error(`timed out waiting for ${what}`);
    await wait(50);
  }
  waited(what, started);
}

type CameraSeen = { armed: boolean; waiting: boolean; waiting_tab: string | null; takes: { id: number; tab: string | null; folder: string | null; group: string }[] };

async function latePhotoOnLine(api: Core, folder: string, picture: string): Promise<Record<string, unknown>> {
  const { invoke } = await import("@tauri-apps/api/core");
  const camera = <T = Record<string, unknown>>(ask: Record<string, unknown>) => invoke<T>("harness_camera", { ask });
  const refused = await camera({ op: "seen" }).then(() => null, (problem) => String(problem));
  if (refused !== null) {
    if (/on the Mac only/.test(refused)) return { skipped: refused };
    throw new Error(`the camera's harness could not be reached: ${refused}`);
  }
  const tab = document.querySelector<HTMLElement>(".session.in-front")?.dataset.tab;
  if (!tab) throw new Error("no session is in front to take a photo for");
  const chips = () => Array.from(document.querySelectorAll<HTMLElement>(`.session[data-tab="${CSS.escape(tab)}"] .attached .file`)).map((chip) => chip.firstChild?.textContent ?? "");
  if (chips().length !== 0) throw new Error(`the line already holds files: ${JSON.stringify(chips())}`);
  const kind = /\.png$/i.test(picture) ? "png" : "jpeg";
  try {
    await camera({ op: "probe", no_menu: true });
    const take = api.takePhoto({ x: 10, y: 10 }, "attached", folder, undefined, tab);
    await untilSo("the take to wait", async () => (await camera<CameraSeen>({ op: "seen" })).waiting_tab === tab);
    const gaveUp = await camera<{ given_up: boolean }>({ op: "give_up" });
    if (!gaveUp.given_up) throw new Error("the take could not be made to give up");
    const none = await within("the take to give up", take);
    if (none.length !== 0) throw new Error(`a take that gave up still brought a photo: ${JSON.stringify(none)}`);
    if (chips().length !== 0) throw new Error("a take that gave up put a file on the line");
    const delivered = await camera<{ taken: boolean }>({ op: "deliver", path: `${folder}/${picture}`, kind, to: "taker", tab });
    if (!delivered.taken) throw new Error(`the late photo was refused: ${JSON.stringify(delivered)}`);
    await until("the late photo on the session's line", () => chips().length === 1, 15_000);
    const shown = chips();
    if (!/^Photo(-\d+)?\.(png|jpe?g)$/i.test(shown[0])) throw new Error(`the line shows the wrong file: ${JSON.stringify(shown)}`);
    const otherLines = Array.from(document.querySelectorAll(`.session:not([data-tab="${CSS.escape(tab)}"]) .attached .file`)).length;
    if (otherLines !== 0) throw new Error("the late photo also went to another session's line");
    document.querySelector<HTMLButtonElement>(`.session[data-tab="${CSS.escape(tab)}"] .attached .take-off`)?.click();
    await until("the photo taken off the line", () => chips().length === 0, 3000);
    return { tab, shown: shown[0] };
  } finally {
    await camera({ op: "give_up" }).catch(() => null);
  }
}

async function latePhoto(api: Core, folder: string, picture: string): Promise<Record<string, unknown>> {
  const { invoke } = await import("@tauri-apps/api/core");
  const camera = <T = Record<string, unknown>>(ask: Record<string, unknown>) => invoke<T>("harness_camera", { ask });
  const refused = await camera({ op: "seen" }).then(() => null, (problem) => String(problem));
  if (refused !== null) {
    if (/on the Mac only/.test(refused)) return { skipped: refused };
    throw new Error(`the camera's harness could not be reached: ${refused}`);
  }
  const lateTab = "selftest-camera-late";
  const nowTab = "selftest-camera-now";
  const oddTab = "selftest-camera-unreadable";
  const kind = /\.png$/i.test(picture) ? "png" : "jpeg";
  const path = `${folder}/${picture}`;
  const arrivals: PhotosArrived[] = [];
  const stop = await api.onPhotos((arrived) => void arrivals.push(arrived));
  const waitingFor = (tab: string) => untilSo(`a take for ${tab} to wait`, async () => (await camera<CameraSeen>({ op: "seen" })).waiting_tab === tab);
  try {
    await camera({ op: "probe", no_menu: true });
    const first = api.takePhoto({ x: 10, y: 10 }, "attached", folder, undefined, lateTab);
    await waitingFor(lateTab);
    const gaveUp = await camera<{ given_up: boolean }>({ op: "give_up" });
    if (!gaveUp.given_up) throw new Error("the first take could not be made to give up");
    const firstPaths = await within("the first take to give up", first);
    if (firstPaths.length !== 0) throw new Error(`a take that gave up still brought a photo: ${JSON.stringify(firstPaths)}`);

    await camera({ op: "probe", no_menu: true });
    let second: { paths?: string[]; problem?: string } | null = null;
    const secondTake = api.takePhoto({ x: 10, y: 10 }, "attached", folder, undefined, nowTab).then(
      (paths) => (second = { paths }),
      (problem) => (second = { problem: String(problem) }),
    );
    await waitingFor(nowTab);
    const asked = await camera<{ answer: unknown }>({ op: "requestor", type: "public.png", armed: true });
    const answeredBy = asked.answer as { tab?: string | null } | null;
    if (answeredBy?.tab !== nowTab) throw new Error(`the web view did not answer with the waiting take's taker: ${JSON.stringify(asked)}`);

    const lateDelivered = await camera<{ taken: boolean }>({ op: "deliver", path, kind, to: "taker", tab: lateTab });
    if (!lateDelivered.taken) throw new Error(`the late photo was refused: ${JSON.stringify(lateDelivered)}`);
    await until("the late photo's event", () => arrivals.some((arrived) => arrived.tab === lateTab), 15_000);
    const late = arrivals.filter((arrived) => arrived.tab === lateTab);
    const latePath = late[0].paths[0] ?? "";
    if (late.length !== 1 || late[0].paths.length !== 1 || late[0].error !== null || late[0].folder !== folder || !latePath.startsWith("Study/handed-in/attached/")) {
      throw new Error(`the late photo did not come back to the tab that asked for it: ${JSON.stringify(late)}`);
    }
    const shown = await within("reading the late photo back", api.image(latePath, folder));
    if (!shown.startsWith("data:image/")) throw new Error(`the late photo is not in the space: ${latePath}`);
    await wait(300);
    const stillWaiting = await camera<CameraSeen>({ op: "seen" });
    if (second !== null || !stillWaiting.waiting || stillWaiting.waiting_tab !== nowTab || !stillWaiting.armed) {
      throw new Error(`the late photo answered the take that was waiting: ${JSON.stringify({ second, seen: stillWaiting })}`);
    }

    const nowDelivered = await camera<{ taken: boolean }>({ op: "deliver", path, kind, to: "taker", tab: nowTab });
    await within("the waiting take to bring its photo", secondTake);
    const brought = second as { paths?: string[]; problem?: string } | null;
    if (!nowDelivered.taken || brought?.paths?.length !== 1 || !brought.paths[0].startsWith("Study/handed-in/attached/") || brought.paths[0] === latePath) {
      throw new Error(`the waiting take did not bring its own photo: ${JSON.stringify({ nowDelivered, second: brought })}`);
    }
    if (arrivals.some((arrived) => arrived.tab === nowTab)) throw new Error("the waiting take's photo was also sent as a late one");

    await camera({ op: "probe", no_menu: true });
    const odd = api.takePhoto({ x: 10, y: 10 }, "attached", folder, undefined, oddTab).then(
      () => null,
      (problem) => String(problem),
    );
    await waitingFor(oddTab);
    const oddDelivered = await camera<{ taken: boolean }>({ op: "deliver", kind: "text", to: "taker", tab: oddTab });
    const oddProblem = await within("a take given no picture to end", odd);
    if (oddDelivered.taken || oddProblem === null || !/cannot be kept/.test(oddProblem)) {
      throw new Error(`a take given something other than a picture did not end with a reason: ${JSON.stringify({ oddDelivered, oddProblem })}`);
    }

    const after = await camera<CameraSeen>({ op: "seen" });
    if (after.armed || after.waiting) throw new Error(`the camera was left waiting: ${JSON.stringify(after)}`);
    return { late: latePath, now: brought.paths[0], unreadable: oddProblem, takes: after.takes.length };
  } finally {
    await camera({ op: "give_up" }).catch(() => null);
    stop();
  }
}

export async function run(api: Core, actions: Actions): Promise<void> {
  const steps: Record<string, unknown> = {};
  let failure: string | null = null;
  const session = () => actions.session()?.state() ?? { open: false, earlier: [], live: null, cards: [], notices: [], startedMs: null };
  const idle = () => {
    const live = session().live;
    return live !== null && live.status === "idle" && tutorText(live) !== "";
  };
  let only: string[] | null = null;
  const took: Record<string, number> = {};
  const began = performance.now();
  try {
    const folder = (await api.initialFolder()) ?? "";
    const home = await api.home(folder);
    actions.prefer({ answer: "line" });
    const front = <T extends Element = HTMLElement>(what: string) => document.querySelector<T>(`.session.in-front ${what}`);
    const modelRow = () => front('.line-menu [data-drive="model"]');
    const openModelRow = async (what: string, named: (word: string) => boolean, limit: number) => {
      let word: string | null = null;
      await until(what, () => {
        if (!modelRow()) front('[data-drive="more"]')?.click();
        word = modelRow()?.querySelector(".line-menu-detail")?.textContent?.replace(/\s*›$/, "") ?? null;
        return word !== null && named(word);
      }, limit);
      return word as string | null;
    };
    const fromEnd = () => {
      const lesson = document.querySelector<HTMLElement>(".session.in-front main.surface");
      return lesson ? Math.round(lesson.scrollHeight - lesson.clientHeight - lesson.scrollTop) : null;
    };
    const c: { kept?: string; toRead?: string; lesson?: { session: string; title: string }; leftOnTask?: boolean } = {};
    const attached = async () => {
      if (c.kept === undefined) {
        const png = Uint8Array.from(atob("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg=="), (c) => c.charCodeAt(0));
        c.kept = await within("handing in a pasted image", api.attachBytes("Pasted 10.41.png", png, "attached", folder));
        c.toRead = attachedWords([c.kept], false);
      }
      return { kept: c.kept, toRead: c.toRead ?? "" };
    };
    const inLesson = async () => {
      if (actions.session() !== null) return;
      actions.continueRecent();
      await until("a session's tab", () => actions.session() !== null, 5000);
      await until("the first reply", idle);
    };
    const keptLesson = async () => {
      if (c.lesson === undefined) {
        await inLesson();
        actions.run("close-session");
        await until("the set-up lesson's tab to close", () => actions.session() === null, 10_000);
        const [first] = await api.lessons(folder);
        if (!first) throw new Error("the set-up lesson was not kept");
        c.lesson = { session: first.session, title: first.title ?? "" };
      }
      return c.lesson;
    };
    const leftOnTask = async () => {
      if (!c.leftOnTask) {
        await inLesson();
        const long = Array.from({ length: 12 }, (_, n) => `Set-up paragraph ${n + 1} runs long, so that the lesson is taller than one screen.`).join("\n\n");
        await actions.session()!.say(`${long}\n\n**Task.** What is 3 + 3?`);
        await until("the task the set-up lesson is left with", () => idle() && actions.session()?.probe().task?.includes("3 + 3") === true, 10_000);
        c.lesson = undefined;
        c.leftOnTask = true;
      }
      return keptLesson();
    };
    const sections: [string, () => Promise<void>][] = [];
    const section = (name: string, body: () => Promise<void>) => void sections.push([name, body]);
    section("start", async () => {
      steps.home = { state: home.state, name: home.name };

      const setup = await api.setup();
      steps.setup = { runtime: setup.runtime.state, signed_in: setup.account.signed_in, paid_with: setup.account.paid_with };
      if (!setup.account.signed_in || setup.account.paid_with !== "plan") throw new Error("the stand-in agent was not read as signed in to a plan");
      const withKey = await api.setPayment("api_key");
      const back = await api.setPayment("plan");
      steps.payment = { key: withKey.problem !== null, plan: back.problem === null };
      if (withKey.problem === null || back.problem !== null) throw new Error("the choice of payment did not reach the agent's check");
      const about = await api.about();
      steps.about = about;
      if (!about.version) throw new Error("the window did not report its version");

      await until("the workspace's page", () => document.querySelector('[data-page="workspace"] [data-drive="new-session"]') !== null, 10_000);
      noRawFiles("the workspace's page");
      noRetiredNames("the workspace's page");
      steps.workspace = { title: document.querySelector(".page-title")?.textContent ?? null };

      actions.goWorkspace(null);
      await until("Home", () => document.querySelector('[data-page="home"] .place[data-row]') !== null, 10_000);
      await wait(100);
      steps.homePage = { rows: document.querySelectorAll('[data-page="home"] [data-row]').length, first: document.querySelector('[data-page="home"] .place[data-row]')?.getAttribute("data-drive") ?? null };
      if (!document.activeElement?.matches('[data-page="home"] .place[data-row]')) throw new Error("Home's first space does not have the focus");
      const homeNoise = Array.from(document.querySelectorAll('[data-page="home"] .place')).map((row) => row.textContent ?? "").filter((words) => /\bdue\b|\d+\s*(checks?|questions?)\b/i.test(words));
      if (homeNoise.length > 0) throw new Error(`Home's spaces carry counts: ${JSON.stringify(homeNoise)}`);
      noRawFiles("Home");
      noRetiredNames("Home");

      press(",", { meta: true });
      await until("the Settings tab", () => document.querySelector('[data-page="settings"]') !== null, 3000);
      if (document.querySelector('[data-drive="settings"]') !== null) throw new Error("Settings is in the tab bar twice");
      const sections = Array.from(document.querySelectorAll(".settings-page .section-head")).map((head) => head.textContent);
      steps.settings = { sections, keys: document.querySelectorAll(".key-row").length, colours: document.querySelectorAll('input[type="color"]').length };
      for (const wanted of ["Reading", "Appearance", "Keys", "Lessons", "About"]) if (!sections.includes(wanted)) throw new Error(`Settings has no ${wanted} section`);
      if (document.querySelectorAll('[data-page="settings"] textarea').length > 0) throw new Error("Settings shows a text to edit");
      noRawFiles("Settings");
      noRetiredNames("Settings");
      press("w", { meta: true });
      await until("Settings to close", () => document.querySelector('[data-page="settings"]') === null, 3000);

      press("k", { meta: true });
      await until("the command menu", () => document.querySelector('[data-layer="Commands"]') !== null, 3000);
      const commands = Array.from(document.querySelectorAll('[data-layer="Commands"] .row-label')).map((row) => row.textContent);
      steps.commands = commands;
      noRetiredNames("⌘K");
      if (commands.length > 6 || !commands.includes("Home") || !commands.includes("Settings") || !commands.includes("New session")) throw new Error(`⌘K holds other things: ${commands.join(", ")}`);
      press("Escape");
      await until("the command menu to go", () => document.querySelector('[data-layer="Commands"]') === null, 3000);

      const combo = comboOf({ key: "j", code: "KeyJ", metaKey: true, ctrlKey: false, altKey: false, shiftKey: true });
      steps.keys = { combo, name: combo ? keyName(combo) : null, none: parseCombo("none") };
      if (combo !== "cmd+shift+j" || keyName(combo) !== "⇧⌘J" || parseCombo("none") !== null) throw new Error(`a key was not read: ${JSON.stringify(steps.keys)}`);

      const plain = [withoutPaths("Added 5 files to Study/materials."), withoutPaths("Change Study/midterm-1/plan.md"), withoutPaths("in .magnesium/backups"), withoutPaths("1/v in s/µM")];
      steps.withoutPaths = plain;
      if (plain.join("|") !== "Added 5 files to the material.|Change plan.md|as a backup|1/v in s/µM") throw new Error(`a path reached the screen: ${plain.join(" | ")}`);

      {
        const minute = new Date(2026, 10, 13, 13, 15, 0).getTime();
        const row = (id: string, at = "2026-11-13 13:15", paper: string | null = null): Mark => ({ id, at, label: "sign of b", mark: "right", help: "none", cold: false, paper });
        const kept = (second: number, extra: Partial<SavedTurn> = {}): SavedTurn => ({ session: "s", ms: minute + second * 1000, learner: `answer ${second}`, tutor: "…", interrupted: false, signals: { answer: true }, ...extra });
        const drawn = (turns: LessonTurn[]) => turns.map((turn) => (turn.marks ?? []).map((mark) => mark.id).join("+") || "-").join(" ");
        const posed = kept(0, { learner: "Go on", signals: {}, noted: true, task: "Task 1", posed: true, mark_ids: [] });
        const triesTurns = rebuild([posed, kept(10, { noted: true, task: "Task 1", mark_ids: [] }), kept(20, { noted: true, task: "Task 1", mark_ids: [] }), kept(30, { noted: true, task: "Task 1", mark_ids: ["a-3"] })], [row("a-3")], "s");
        const reopened = {
          twoTasks: drawn(rebuild([kept(10, { mark_ids: ["a-1"] }), kept(20, { mark_ids: ["a-2"] })], [row("a-1"), row("a-2")], "s")),
          threeTries: drawn(triesTurns),
          noAnswerKept: drawn(rebuild([kept(10, { mark_ids: ["a-1"] }), kept(20, { mark_ids: [] })], [row("a-1"), row("t-9")], "s")),
          older: drawn(rebuild([kept(10), kept(130)], [row("a-1"), row("p-1", "2026-11-13 13:16", "Paper 1"), row("a-2", "2026-11-13 13:17")], "s")),
          mixed: drawn(rebuild([kept(10), kept(20, { mark_ids: ["a-2"] })], [row("a-1"), row("a-2")], "s")),
          noRecord: drawn(rebuild([kept(10, { mark_ids: ["a-1"] }), kept(20)], null, "s")),
        };
        steps.reopenedMarks = reopened;
        const wanted = { twoTasks: "a-1 a-2", threeTries: "- - - a-3", noAnswerKept: "a-1 -", older: "a-1 a-2", mixed: "a-1 a-2", noRecord: "- -" };
        for (const [name, want] of Object.entries(wanted)) if (reopened[name as keyof typeof wanted] !== want) throw new Error(`a reopened session put a mark on the wrong answer (${name}): ${reopened[name as keyof typeof wanted]}, not ${want}`);
        const heads = rebuild([kept(0, { step: { n: 1, of: 3, name: "One" } }), kept(10), kept(20, { step: { n: 2, of: 3, name: "Two" } })], [], "s")
          .map((turn) => (turn.step ? `${turn.step.n}/${turn.step.of} ${turn.step.name}` : "-"))
          .join(" | ");
        steps.reopenedSteps = heads;
        if (heads !== "1/3 One | - | 2/3 Two") throw new Error(`a reopened session lost where its steps began: ${heads}`);
      }
    });

    section("render", async () => {
      const page = document.createElement("div");
      page.innerHTML = renderMarkdown(
        '![graph of $y=x^2$](plot.png) and [link](u "title $z$") with $a^b$\n\n<map name="m"><area href="https://example.com" shape="default"></map>',
      );
      const alt = page.querySelector("img")?.getAttribute("alt");
      const title = page.querySelector("a")?.getAttribute("title");
      steps.attributeMath = { alt, title, formula: page.querySelectorAll(".formula").length, areas: page.querySelectorAll("map, area").length };
      if (alt !== "graph of y=x^2" || title !== "title z") throw new Error(`mathematics in an attribute was not plain text: ${alt} / ${title}`);
      if (page.querySelectorAll(".formula").length !== 1) throw new Error("mathematics in the text did not draw");
      if (page.querySelectorAll("map, area").length !== 0) throw new Error("an image map was not removed");

      const line = document.createElement("div");
      line.innerHTML = renderInline("the cdf of $U = \\sqrt{Y}$ <b onclick=x>now</b>");
      const said = document.createElement("div");
      said.innerHTML = renderPlain("2*x*3 < 7 and $x^2$\nnext line <i>");
      steps.lineMath = { line: line.querySelectorAll(".formula").length, handlers: line.querySelectorAll("[onclick]").length, said: said.textContent };
      if (line.querySelectorAll(".formula").length !== 1) throw new Error("mathematics in a line of text did not draw");
      if (line.querySelectorAll("[onclick]").length !== 0) throw new Error("a line of text kept a handler");
      if (said.querySelectorAll(".formula").length !== 1 || said.querySelectorAll("i").length !== 0 || !said.textContent?.includes("2*x*3 < 7")) {
        throw new Error(`the learner's words were not kept as typed: ${said.innerHTML}`);
      }

      const price = `It costs $5 and that is all. ${"More words follow. ".repeat(12)}`;
      const cut = {
        inline: withoutOpenMath("So $x = \\frac{1}{2"),
        display: withoutOpenMath("So $x = 1$ and\n\n$$y = \\begin{pmatrix} 1"),
        whole: withoutOpenMath("So $x = 1$ and $$y = 2$$ done"),
        price: withoutOpenMath(price) === price,
      };
      steps.openMath = cut;
      if (cut.inline !== "So" || cut.display !== "So $x = 1$ and" || cut.whole !== "So $x = 1$ and $$y = 2$$ done" || !cut.price) {
        throw new Error(`a half-written formula was not held back: ${JSON.stringify(cut)}`);
      }

      const task = document.createElement("div");
      task.innerHTML = renderMarkdown("An explanation.\n\n**Task.** Find the eigenvalues of\n\n$$A$$\n\nOne line.");
      const box = task.querySelector("div.task");
      steps.task = { boxes: task.querySelectorAll("div.task").length, blocks: box?.children.length ?? 0, before: task.firstElementChild?.tagName };
      if (!box || box.children.length !== 3 || task.firstElementChild?.tagName !== "P" || box.querySelectorAll(".formula-display").length !== 1) {
        throw new Error(`the task was not set apart as one block: ${task.innerHTML.slice(0, 200)}`);
      }

      const streamed = document.createElement("div");
      const posing = "Before.\n\n**Task.** Look at this.\n\n```visual\nvisual({})\n```\n\nSay";
      drawBlocks(streamed, renderMarkdown(posing));
      const place = streamed.querySelector("div.task > .visual");
      drawBlocks(streamed, renderMarkdown(`${posing} why it moves.`));
      steps.streamedTask = { held: place !== null && streamed.querySelector(".visual") === place, words: streamed.querySelector("div.task > p:last-child")?.textContent };
      if (place === null || streamed.querySelector(".visual") !== place || streamed.querySelector("div.task > p:last-child")?.textContent !== "Say why it moves.") throw new Error(`a picture in a task was made again with the next word: ${JSON.stringify(steps.streamedTask)}`);

      const cited = renderMarkdown("See [Week 4 slides, p. 12](Study/stats/week%204.pdf#page=12) and [the web](https://example.com).\n\n**Task.** Say why.");
      const shut = document.createElement("div");
      shut.innerHTML = setSourcesApart(cited, false);
      const open = document.createElement("div");
      open.innerHTML = setSourcesApart(cited, true);
      const ref = sourceRef("Study/stats/week%204.pdf#page=12");
      steps.sources = { shutLinks: shut.querySelectorAll("a").length, openLinks: open.querySelectorAll("a.source").length, ref };
      if (shut.querySelectorAll("a").length !== 1 || shut.querySelectorAll(".source-shut").length !== 1) throw new Error("a source link was not shut as text");
      if (open.querySelectorAll("a.source").length !== 1) throw new Error("a source link did not open once answered");
      if (ref?.path !== "Study/stats/week 4.pdf" || ref.page !== 12) throw new Error(`the page of a source link was not read: ${JSON.stringify(ref)}`);
      if (!hasTask("A line.\n\n**Task.** Say why.") || hasTask("Just a line.")) throw new Error("a task was not told from a reply with none");

      const pdf = await within("opening a PDF", openPdf(tinyPdf(["one", "two", "three"])));
      const canvas = document.createElement("canvas");
      await within("drawing a PDF page", drawPage(pdf, 2, canvas, 300));
      const pixels = canvas.getContext("2d")?.getImageData(0, 0, canvas.width, canvas.height).data ?? new Uint8ClampedArray();
      let ink = 0;
      for (let i = 0; i < pixels.length; i += 4) if (pixels[i] < 128) ink += 1;
      steps.pdf = { pages: pdf.numPages, width: canvas.width, ink };
      if (pdf.numPages !== 3 || ink < 200) throw new Error(`the PDF page did not draw: ${JSON.stringify(steps.pdf)}`);
    });

    section("material", async () => {
      const pasted = await within("saving pasted text", api.addPastedText("Bayes' rule: posterior is proportional to prior times likelihood.", folder));
      const savedAs = pasted.saved[0];
      steps.material = { saved: pasted.saved.length, lines: pasted.lines };
      if (!savedAs?.startsWith("Study/materials/Pasted text ") || !savedAs.endsWith(".txt")) throw new Error(`pasted text was not saved as a text file: ${JSON.stringify(pasted)}`);
      const readBack = await within("reading a saved text file", api.source(savedAs, folder));
      if (readBack.kind !== "text" || !readBack.text?.includes("posterior")) throw new Error("a saved text file did not open as text");
      for (const outside of ["../outside.pdf", "/etc/hosts", "Study/midterm-1/papers/PaperB-key.pdf"]) {
        const refused = await within(`opening ${outside}`, api.source(outside, folder)).then(() => null, (problem) => String(problem));
        if (refused === null) throw new Error(`a source outside the study folder, or an answer key, opened: ${outside}`);
      }

      actions.goWorkspace(folder);
      await until("the material link", () => document.querySelector('[data-page="workspace"] [data-drive="material-part"]') !== null, 10_000);
      if (document.querySelector('[data-page="workspace"] [data-drive="material"]') !== null) throw new Error("the material part was open before its link was followed");
      document.querySelector<HTMLElement>('[data-page="workspace"] [data-drive="material-part"]')!.click();
      await until("the material folded", () => document.querySelector('[data-page="workspace"] [data-drive="material"]') !== null, 10_000);
      if (document.querySelector('[data-page="workspace"] .file-row') !== null) throw new Error("the material was listed before it was opened");
      document.querySelector<HTMLElement>('[data-page="workspace"] [data-drive="material"]')!.click();
      await until("the material listed", () => document.querySelector('[data-page="workspace"] .file-row') !== null, 10_000);
      const titles = Array.from(document.querySelectorAll('[data-page="workspace"] .file-row .row-name')).map((row) => row.textContent ?? "");
      steps.materialTitles = titles;
      if (titles.some((title) => /\.[a-z0-9]{1,5}$/i.test(title) || title.includes("/"))) throw new Error(`material is listed by file name: ${titles.join(", ")}`);
      document.querySelector<HTMLElement>('[data-page="workspace"] .file-row')!.click();
      await until("the material beside the page", () => document.querySelector('[data-role="side-panel"] .side-tab.here') !== null, 5000);
      const sheet = document.querySelector('[data-role="side-panel"] .side-tab.here')?.textContent?.replace(/×$/, "") ?? "";
      steps.materialSheet = sheet;
      if (/\.[a-z0-9]{1,5}$/i.test(sheet) || sheet.includes("/")) throw new Error(`material opened under its file name: ${sheet}`);
      document.querySelector<HTMLElement>('[data-role="side-panel"] .side-tab.here .side-close')?.click();
      await until("the material to close", () => document.querySelector('[data-role="side-panel"]') === null, 3000);

      const pdfRow = Array.from(document.querySelectorAll<HTMLElement>('[data-page="workspace"] .file-row')).find((row) => row.textContent?.includes("Week 1 slides"));
      if (!pdfRow) throw new Error(`the PDF in the material is not listed: ${titles.join(", ")}`);
      pdfRow.click();
      const pdfPages = () => Array.from(document.querySelectorAll<HTMLElement>('[data-role="side-panel"] .doc-page'));
      await until("the PDF's pages beside the page", () => pdfPages().length === 2, 10_000);
      await until("the first page drawn with its words", () => {
        const first = pdfPages()[0];
        return first?.querySelector("canvas") != null && (first.querySelector(".textLayer")?.textContent ?? "").includes("Selectable words on page one");
      }, 10_000);
      const drawn = pdfPages()[0].querySelector("canvas")!;
      const drawnPixels = drawn.getContext("2d")?.getImageData(0, 0, drawn.width, drawn.height).data ?? new Uint8ClampedArray();
      let drawnInk = 0;
      for (let i = 0; i < drawnPixels.length; i += 4) if (drawnPixels[i] < 128) drawnInk += 1;
      const wordsLayer = pdfPages()[0].querySelector<HTMLElement>(".textLayer span");
      const wordsStyle = wordsLayer ? getComputedStyle(wordsLayer) : null;
      const selectable = wordsStyle !== null && (wordsStyle.userSelect || wordsStyle.webkitUserSelect) !== "none";
      const scroller = document.querySelector<HTMLElement>('[data-role="side-panel"] [data-role="doc-pages"]')!;
      scroller.focus();
      press("ArrowRight");
      await until("→ to turn to the second page", () => Math.abs(scroller.scrollTop - pdfPages()[1].offsetTop) < 40, 3000);
      steps.pdfView = { pages: pdfPages().length, ink: drawnInk, selectable, zoom: document.querySelector('[data-role="side-panel"] [data-drive="zoom-fit"]')?.textContent ?? null };
      if (drawnInk < 200) throw new Error(`the PDF's page did not draw in the panel: ${JSON.stringify(steps.pdfView)}`);
      if (!selectable) throw new Error("the PDF's words cannot be selected");
      document.querySelector<HTMLElement>('[data-role="side-panel"] .side-tab.here .side-close')?.click();
      await until("the PDF to close", () => document.querySelector('[data-role="side-panel"]') === null, 3000);
    });

    section("attach", async () => {
      const { kept, toRead } = await attached();
      steps.attached = kept;
      if (!kept.startsWith("Study/handed-in/attached/")) throw new Error(`a pasted image was not handed in: ${kept}`);
      const asWork = attachedWords([kept], true);
      if (!asWork.startsWith("Photo of my working: ") || !/may be my working or material I’m learning from/.test(toRead)) throw new Error(`a file was not named in plain words: ${asWork} / ${toRead}`);
      if (splitAttached(`b = 5\n\n${toRead}`).files[0] !== kept || splitAttached(`b = 5\n\n${toRead}`).text !== "b = 5") throw new Error("a file named in a message was not read back");
      const before = `b = 5\n\nA file for you to read: ${kept}. It may be my working or course material.`;
      if (splitAttached(before).files[0] !== kept || splitAttached(before).text !== "b = 5") throw new Error("a file named in an older message was not read back");

      steps.latePhoto = await latePhoto(api, folder, kept);

      const listed = await api.workspaces();
      const plan = await api.plan(folder);
      steps.library = { workspaces: listed.length, first: listed[0]?.name, plan: { items: plan.items.length } };
      if (!listed.some((each) => each.folder === home.folder)) throw new Error("the open folder is not in the library");
    });

    section("new-session", async () => {
      actions.newSession(folder);
      await until("a new session's first line, ending in More", () => front('[data-line="rest"] [data-drive="more"]') !== null, 10_000);
      const newTab = document.querySelector('[role="tab"][aria-selected="true"] .tab-name')?.textContent?.trim() ?? null;
      steps.newSessionTab = newTab;
      if (newTab !== "New session") throw new Error(`a new session's tab is not named New session: ${JSON.stringify(newTab)}`);
      noRetiredNames("a new session");
      const noStuck = front('[data-line="rest"] [data-drive="stuck"]') === null;
      actions.run("hint");
      await wait(300);
      const stillRest = front('[data-line="rest"]') !== null && !session().open;
      const beforeWord = await openModelRow("More's Model row, named from the list the window asked for", (word) => word !== "Default model", 20_000);
      modelRow()!.click();
      await until("the list of models, before any lesson", () => document.querySelectorAll('.session.in-front [data-drive="model-row"]').length > 0, 5000);
      const firstRows = document.querySelectorAll('.session.in-front [data-drive="model-row"]').length;
      press("Escape");
      await wait(150);
      steps.listBeforeLesson = { word: beforeWord, rows: firstRows, noStuck, hintKeyIdle: stillRest, closed: front(".model-list") === null, focus: document.activeElement?.getAttribute("data-drive") ?? null };
      if (!noStuck) throw new Error("Stuck is on the line before a lesson has begun");
      if (!stillRest) throw new Error("the hint key did something before a lesson had begun");
      if (beforeWord !== "Opus 5.5" || firstRows !== 5) throw new Error(`a new window did not have Claude Code's list before a lesson: ${JSON.stringify(steps.listBeforeLesson)}`);
      if (front(".model-list") !== null || document.activeElement?.getAttribute("data-drive") !== "composer") throw new Error(`Esc did not close the list of models: ${JSON.stringify(steps.listBeforeLesson)}`);
      actions.run("close-session");
      await until("the unstarted session's tab to close", () => actions.session() === null, 10_000);
    });

    section("lesson", async () => {
      const message = "Self-check. Inline $a^b$ and a diagram:\n\n```mermaid\ngraph LR\n  A[rate] --> B[reciprocal]\n```";
      actions.continueRecent();
      await until("a session's tab", () => actions.session() !== null, 5000);
      await until("the first reply", idle);
      if (document.querySelector(".session.in-front .now.lesson") === null) throw new Error("the lesson did not fill its tab");
      {
        const choice = await api.models();
        steps.models = { rows: choice.models.length, current: choice.models.filter((row) => row.current).length, pick: choice.pick?.model ?? null, failed: choice.failed };
        if (choice.models.length !== 7 || choice.pick?.model !== "claude-opus-5-5" || choice.failed) throw new Error(`the agent's models did not come: ${JSON.stringify(steps.models)}`);
      }
      await actions.session()!.say(message);
      await until("the reply to be on screen", () => session().earlier.length >= 1 && idle());
      const reply = tutorText(session().live!);
      steps.reply = reply.slice(0, 120);
      if (!reply.includes("Self-check")) throw new Error(`the reply was not the stand-in's echo: ${reply.slice(0, 80)}`);

      await until("the page to draw the reply", () => document.querySelector(".session.in-front .tutor .prose") !== null, 5000);
      await until("the reply's formula and diagram to draw", () => document.querySelector(".session.in-front .tutor .formula") !== null && document.querySelector(".session.in-front .tutor .diagram svg") !== null, 10_000);
      steps.math = document.querySelectorAll(".session.in-front .tutor .formula").length;
      steps.diagram = document.querySelectorAll(".session.in-front .tutor .diagram svg").length;
      if (steps.math === 0) throw new Error("the formula did not draw");
      if (steps.diagram === 0) throw new Error("the diagram did not draw");
      steps.latePhotoLine = await latePhotoOnLine(api, folder, (await attached()).kept);

      {
        const line = () => document.querySelector<HTMLElement>(".session.in-front .line.lesson");
        document.querySelector<HTMLElement>('.session.in-front .line.lesson [data-drive="stuck"]')!.click();
        await until("Stuck's row in the line", () => line()?.querySelector('.line-menu [data-drive="hint"]') != null, 3000);
        const row = line()!.querySelector<HTMLElement>(".line-menu")!;
        const words = line()!.querySelector<HTMLElement>(".field-row")!;
        const labels = [...row.querySelectorAll(".line-menu-label")].map((label) => label.textContent);
        const above = row.getBoundingClientRect().bottom <= words.getBoundingClientRect().top + 1;
        const inFlow = getComputedStyle(row).position !== "absolute";
        const focused = document.activeElement?.getAttribute("data-drive");
        press("Escape");
        await wait(150);
        steps.stuckInLesson = { labels, above, inFlow, focused, closed: line()?.querySelector(".line-menu") == null, back: document.activeElement?.getAttribute("data-drive") ?? null };
        if (labels.join(" / ") !== "Hint / I’m lost / I don’t know") throw new Error(`Stuck's rows are not named as the keys are: ${labels.join(" / ")}`);
        if (!above || !inFlow) throw new Error(`Stuck's rows are not a row above the words: ${JSON.stringify(steps.stuckInLesson)}`);
        if (focused !== "hint") throw new Error(`the keyboard did not go to Stuck's first row: ${focused}`);
        if (line()?.querySelector(".line-menu") != null || document.activeElement?.getAttribute("data-drive") !== "composer") throw new Error(`Esc did not put Stuck's rows away: ${JSON.stringify(steps.stuckInLesson)}`);
      }

      {
        const root = document.documentElement;
        const was = root.dataset.field;
        const words = () => document.querySelector<HTMLElement>(".session.in-front .line.lesson .field-row")!;
        const look = (field: string) => {
          root.dataset.field = field;
          const rule = getComputedStyle(words(), "::after");
          const mark = getComputedStyle(words(), "::before");
          const hang = parseFloat(getComputedStyle(root).getPropertyValue("--hang")) || 0;
          const plus = document.querySelector<HTMLElement>('.session.in-front .line.lesson [data-drive="more"]');
          return {
            rule: rule.content !== "none" && rule.borderTopStyle === "solid" ? rule.borderTopWidth : null,
            from: rule.content !== "none" ? Math.round(parseFloat(rule.left) + hang) : null,
            to: rule.content !== "none" ? Math.round(parseFloat(rule.right)) : null,
            mark: mark.content,
            plusHangs: plus !== null && plus.getBoundingClientRect().right <= words().getBoundingClientRect().left + 1,
          };
        };
        steps.lineLooks = { bare: look("bare"), ruled: look("ruled"), soft: look("soft") };
        if (was === undefined) delete root.dataset.field;
        else root.dataset.field = was;
        const { bare, ruled, soft } = steps.lineLooks as Record<string, ReturnType<typeof look>>;
        if (ruled.rule !== "1px" || ruled.from !== 0 || ruled.to !== 0) throw new Error(`the ruled line has no hairline from its "›" to the column's end: ${JSON.stringify(steps.lineLooks)}`);
        if ([bare, ruled, soft].some((each) => each.mark !== "none" || !each.plusHangs)) throw new Error(`a look does not hang the line's + in the margin in place of a "›": ${JSON.stringify(steps.lineLooks)}`);
        if (bare.rule !== null || soft.rule !== null) throw new Error(`a look other than the ruled line drew a rule: ${JSON.stringify(steps.lineLooks)}`);
      }

      {
        const more = () => document.querySelector<HTMLElement>('.session.in-front .line.lesson [data-drive="more"]');
        const lessonWord = () => document.querySelector<HTMLElement>('.session.in-front .line-menu [data-drive="model"] .line-menu-detail');
        await until("More on the lesson's line", () => more() !== null, 5000);
        const openMore = async () => {
          if (lessonWord() === null) more()!.click();
          await until("the model under More", () => lessonWord() !== null, 3000);
        };
        const choose = async (value: string, level: string) => {
          if (document.querySelector(".session.in-front .model-list") === null) {
            await openMore();
            document.querySelector<HTMLElement>('.session.in-front .line-menu [data-drive="model"]')!.click();
          }
          await until("the list over the lesson's line", () => document.querySelector(".session.in-front .model-list") !== null, 3000);
          document.querySelector<HTMLElement>(`.session.in-front [data-drive="model-row"][data-value="${value}"]`)!.click();
          await until(`${value} chosen`, () => document.querySelector<HTMLElement>('.session.in-front [data-drive="model-row"].on')?.dataset.value === value, 5000);
          document.querySelector<HTMLElement>(`.session.in-front [data-drive="model-effort"][data-level="${level}"]`)!.click();
          await until(`${level} effort chosen`, () => document.querySelector(`.session.in-front [data-drive="model-effort"][data-level="${level}"].chosen`) !== null, 5000);
          press("Escape");
          await wait(150);
        };
        const ranOn = async () => {
          const before = session().earlier.length;
          await actions.session()!.say("RUNS_ON");
          await until("the reply naming the model", () => session().earlier.length > before && idle());
          return tutorText(session().live!);
        };
        await choose("haiku", "low");
        await openMore();
        const changedWord = lessonWord()?.firstChild?.textContent ?? null;
        press("Escape");
        await wait(150);
        const changed = await ranOn();
        await choose("opus", "usual");
        const back = await ranOn();
        steps.lessonModel = { word: changedWord, changed, back, focus: document.activeElement?.getAttribute("data-drive") ?? null };
        if (changedWord !== "Haiku 5.5\u00a0·\u00a0Low" || changed !== "On claude-haiku-5-5 at low." || back !== "On claude-opus-5-5 at medium.")
          throw new Error(`the running session did not change its model: ${JSON.stringify(steps.lessonModel)}`);
      }

      const writing = document.querySelector<HTMLElement>('.session.in-front [data-drive="composer"]')!;
      writing.focus();
      await until(`${scaled(TYPING_MS)} ms with no key pressed, as a card waits for before it takes the keyboard`, () => performance.now() - lastKeyAt > scaled(TYPING_MS) + 50, 5000);
      await actions.session()!.say("PERMISSION");
      await until("the permission card", () => session().cards.length > 0);
      await wait(100);
      steps.cardTookKeys = document.activeElement?.getAttribute("data-drive") ?? null;
      if (steps.cardTookKeys !== "allow") throw new Error(`a card over an idle, empty line did not take the keyboard: ${steps.cardTookKeys}`);
      steps.card = document.querySelector(".card .record-head")?.textContent ?? null;
      const card = {
        head: steps.card,
        what: document.querySelector(".card .card-what")?.textContent ?? null,
        exact: document.querySelector(".card .card-detail")?.textContent ?? null,
        always: document.querySelector('.card [data-drive="allow-always"]')?.textContent ?? null,
      };
      steps.cardWords = card;
      if (card.head !== "The tutor asks to run a command" || card.what !== "Build the paper as a PDF" || card.exact !== "tectonic paper.tex" || card.always !== "or always allow tectonic commands")
        throw new Error(`the permission card is not in the learner's words: ${JSON.stringify(card)}`);
      noRetiredNames("a permission card");
      await api.decide(session().cards[0].id, "allow_once");
      await until("the reply after the permission", () => session().cards.length === 0 && idle());

      const writeOn = (value: string) => {
        boxOf(writing)!.put(value);
      };
      writing.focus();
      writeOn("and the second part");
      await actions.session()!.say("PERMISSION");
      await until("the second permission card", () => session().cards.length > 0);
      await wait(100);
      steps.cardKeys = { stayed: document.activeElement === writing, words: boxOf(writing)!.value() };
      if (document.activeElement !== writing || boxOf(writing)!.value() !== "and the second part")
        throw new Error(`a card took the keyboard from words on the line: ${JSON.stringify(steps.cardKeys)}`);
      press("Tab", { shift: true });
      if (document.activeElement?.getAttribute("data-drive") !== "allow") throw new Error(`⇧⇥ from the line did not reach the card: ${document.activeElement?.outerHTML.slice(0, 80)}`);
      writeOn("");
      await api.decide(session().cards[0].id, "refuse");
      await until("the reply after the refusal", () => session().cards.length === 0 && idle());
      await wait(100);
      if (document.querySelector(".session.in-front .to-card")) throw new Error("the way to a card is still under the line after the card was answered");
    });

    section("line", async () => {
      await inLesson();
      const { kept, toRead } = await attached();
      await actions.session()!.say(`my answer is $x^2$\n\n${toRead}`);
      await until("the reply to the answer", () => idle() && session().live?.learner.includes("my answer") === true);
      steps.saidMath = document.querySelectorAll(".session.in-front .you .formula").length;
      if (steps.saidMath === 0) throw new Error("the mathematics in the learner's own line did not draw");
      if (!document.querySelector(".session.in-front .sent-files")?.textContent?.includes(kept.split("/").pop() ?? kept)) throw new Error("the file sent was not named under the message");

      {
        const line = document.querySelector<HTMLElement>('.session.in-front [data-drive="composer"]')!;
        const write = (value: string) => {
          boxOf(line)!.put(value);
        };
        const press = (init: KeyboardEventInit) => line.dispatchEvent(new KeyboardEvent("keydown", { bubbles: true, cancelable: true, ...init }));
        if (actions.session()?.probe().task !== null) throw new Error("a task is open before one was set");
        line.focus();
        write("Here is my working");
        press({ key: "Enter" });
        await until("the words sent with no task in view", () => session().live?.learner === "Here is my working", 3000);
        const plain = session().live?.said ?? null;
        await until("the reply to them", () => idle(), 10_000);
        steps.unseenTask = { plain };
        if (plain !== null) throw new Error(`with no task in view, words on the line were sent as ${plain}`);
      }

      await actions.session()!.say("A task, please.\n\n**Task.** What is 2 + 2?");
      await until("the task open", () => idle() && actions.session()?.probe().task !== null, 10_000);
      actions.run("symbols");
      await until("the symbols", () => document.querySelector(".session.in-front .symbols, .session.in-front .maths-words.finding") !== null, 3000);
      const field = document.querySelector<HTMLElement>('.session.in-front [data-drive="composer"]')!;
      const setField = (value: string) => {
        boxOf(field)!.put(value);
      };
      const onField = (init: KeyboardEventInit) => field.dispatchEvent(new KeyboardEvent("keydown", { bubbles: true, cancelable: true, ...init }));
      field.focus();
      setField("√4");
      onField({ key: "Escape" });
      await until("the symbols to close", () => document.querySelector(".session.in-front .symbols, .session.in-front .maths-words.finding") === null, 3000);
      onField({ key: "Escape" });
      await wait(100);
      const onLine = boxOf(field)!.value();
      steps.escape = { onLine, away: document.activeElement !== field };
      if (onLine !== "√4") throw new Error(`Esc lost the words on the line: ${onLine}`);
      if (document.activeElement === field) throw new Error("a second Esc did not put the line away");

      field.focus();
      setField("it is 4, I think");
      const row = () => document.querySelector<HTMLElement>('.session.in-front [data-role="answer-row"]');
      onField({ key: "Tab" });
      const onRow = document.activeElement?.getAttribute("data-drive") ?? null;
      document.activeElement?.dispatchEvent(new KeyboardEvent("keydown", { key: "u", bubbles: true, cancelable: true }));
      await wait(100);
      const picked = row()?.querySelector('[role="radio"][aria-checked="true"]')?.getAttribute("data-drive") ?? null;
      const words = boxOf(field)!.value();
      steps.sureness = { onRow, picked, words, back: document.activeElement === field };
      if (onRow !== "from-memory" || picked !== "sure-unsure" || words !== "it is 4, I think" || document.activeElement !== field) throw new Error(`⇥ then U did not say unsure and go back to the words: ${JSON.stringify(steps.sureness)}`);
      onField({ key: "Enter" });
      await until("the words sent from the one line", () => session().live?.learner === "it is 4, I think", 3000);
      const signals = session().live?.signals ?? null;
      steps.lineSends = signals;
      if (session().live?.said !== undefined || signals?.answer || signals?.confidence !== "unsure") throw new Error(`the one line labelled what it sent, or lost how sure: ${JSON.stringify(signals)}`);
      await until("the reply to the words", () => idle(), 10_000);

      const passage = [...document.querySelectorAll<HTMLElement>(".session.in-front .tutor .prose p")].find((p) => (p.textContent ?? "").trim().length > 8);
      if (!passage) throw new Error("no passage of the tutor's to select");
      const range = document.createRange();
      range.selectNodeContents(passage);
      (document.activeElement as HTMLElement | null)?.blur();
      window.getSelection()!.removeAllRanges();
      window.getSelection()!.addRange(range);
      document.body.dispatchEvent(new KeyboardEvent("keydown", { key: "W", bubbles: true, cancelable: true }));
      await until("the line to quote the passage", () => document.querySelector(".session.in-front .line.lesson .quote") !== null, 3000);
      setField("Why?");
      const lessonPage = document.querySelector<HTMLElement>(".session.in-front main.surface")!;
      const late = { held: 0, released: 0 };
      let heldAt: number | null = null;
      const hold = (event: Event) => {
        if (event.target !== lessonPage || !event.isTrusted) return;
        event.stopImmediatePropagation();
        late.held += 1;
        heldAt ??= lessonPage.scrollHeight;
      };
      const release = () => {
        heldAt = null;
        late.released += 1;
        lessonPage.dispatchEvent(new Event("scroll"));
      };
      const grown = new MutationObserver(() => {
        if (heldAt !== null && lessonPage.scrollHeight > heldAt + 6) release();
      });
      window.addEventListener("scroll", hold, true);
      grown.observe(lessonPage, { childList: true, subtree: true, characterData: true });
      onField({ key: "Enter" });
      await until("the quoted words sent", () => (session().live?.learner ?? "").startsWith("> "), 3000);
      steps.quoted = { said: session().live?.said, drawn: document.querySelector(".session.in-front .said-quote") !== null };
      if (session().live?.said !== undefined) throw new Error(`the window decided what a message quoting a passage is: it was sent as ${String(session().live?.said)}`);
      await until("the reply to the quoted words", () => idle(), 10_000);
      window.removeEventListener("scroll", hold, true);
      grown.disconnect();
      if (heldAt !== null) release();
      steps.lateScroll = late;
      setField("");

      const drift: Record<string, number | null> = { afterQuote: fromEnd() };
      steps.drift = drift;

      steps.controls = ["more", "plan-toggle", "crumb", "tab-1", "tab-2"].filter((name) => document.querySelector(`[data-drive="${name}"]`) !== null);
      if ((steps.controls as string[]).length !== 5) throw new Error(`a control is missing: ${JSON.stringify(steps.controls)}`);
      if (document.querySelector('.bar [data-drive="settings"]') !== null) throw new Error("Settings shows in the bar over a session");
      const planWord = document.querySelector('[data-drive="plan-toggle"]')?.textContent ?? null;
      if (planWord !== "Plan") throw new Error(`the tab bar's switch for the plan says ${JSON.stringify(planWord)}`);
      press("k", { meta: true });
      await until("the command menu, in a session", () => document.querySelector('[data-drive="command-plan"]') !== null, 3000);
      const planCommand = document.querySelector('[data-drive="command-plan"] .row-label')?.textContent ?? null;
      press("Escape");
      await until("the command menu to go, in a session", () => document.querySelector('[data-layer="Commands"]') === null, 3000);
      if (planCommand !== "Show plan") throw new Error(`⌘K's command for the plan says ${JSON.stringify(planCommand)}`);
      actions.run("plan");
      await until("the plan beside the lesson", () => document.querySelector(".session.in-front .panel") !== null, 3000);
      await wait(300);
      drift.planShown = fromEnd();
      actions.run("plan");
      await until("the plan to go", () => document.querySelector(".session.in-front .panel") === null, 3000);
      await wait(300);
      drift.planHidden = fromEnd();
      if ((drift.afterQuote ?? 0) > 6 || (drift.planHidden ?? 0) > 6) throw new Error(`the lesson let go of its end: ${JSON.stringify(drift)}`);

      const sessionTab = actions.active();
      actions.run("home");
      await until("Home", () => actions.active() === "home", 3000);
      await wait(300);
      actions.run("tab", sessionTab);
      await until("the session in front again", () => actions.active() === sessionTab, 3000);
      await wait(300);
      steps.backFocus = document.activeElement?.getAttribute("data-drive") ?? document.activeElement?.tagName ?? null;
      const backLine = actions.session()?.probe().line;
      const lesson = document.querySelector<HTMLElement>(".session.in-front main.surface");
      const where = lesson ? { fromFoot: Math.round(lesson.scrollHeight - lesson.clientHeight - lesson.scrollTop), footTop: Math.round(document.querySelector(".session.in-front .foot")?.getBoundingClientRect().top ?? -1), bottom: Math.round(lesson.getBoundingClientRect().bottom) } : null;
      if (steps.backFocus !== "composer") throw new Error(`the session's line (${String(backLine)}, ${JSON.stringify(where)}) did not take the focus back: ${String(steps.backFocus)}`);

      await actions.session()!.say("One more.\n\n**Task.** What is 3 + 3?");
      await until("the task the session is left with", () => idle() && actions.session()?.probe().task?.includes("3 + 3") === true, 10_000);

      actions.run("close-session");
      await until("the session's tab to close", () => actions.session() === null && actions.tabs().length === 1, 10_000);
      const after = await api.home(folder);
      steps.afterStop = { can_resume: after.can_resume, stopped_at: after.last?.stopped_at ?? null };
      if (!after.can_resume) throw new Error("the lesson was not kept for the next sitting");
      const sessions = await api.lessons(folder);
      steps.sessions = sessions.map((each) => ({ title: each.title, turns: each.turns }));
      if (sessions.length === 0 || sessions[0].turns === 0) throw new Error("the session was not listed on its workspace's page");
      const turns = (await api.lessonPage(folder, sessions[0].session, null, 400)).turns;
      if (turns.length === 0) throw new Error("the session's turns were not kept to be read again");
      if (turns.some((turn) => turn.signals?.answer)) throw new Error("a kept turn from the one line says it was sent as an answer");
      c.lesson = { session: sessions[0].session, title: sessions[0].title ?? "" };
      c.leftOnTask = true;
    });

    section("reopened", async () => {
      const sessions = [await leftOnTask()];
      const turns = (await api.lessonPage(folder, sessions[0].session, null, 400)).turns;
      const leftByOlderWindow: Record<string, unknown> = { task: "**Task.** What is 3 + 3?" };
      keepPlace(placeKey(folder, sessions[0].session, ""), leftByOlderWindow as Partial<Place>);
      actions.openSession(folder, sessions[0].session, sessions[0].title);
      await until("the session again", () => document.querySelector(".session.in-front .now.lesson article") !== null, 10_000);
      await until("the session again, on the task it was left with", () => actions.session()?.probe().page === "open" && actions.session()?.probe().task?.includes("3 + 3") === true && (document.querySelector('.session.in-front [data-drive="look-back"]')?.textContent ?? "").includes("Hide the lesson"), 10_000);
      const pageNow = () => ({
        page: actions.session()?.probe().page ?? null,
        words: document.querySelector(".session.in-front .answer-task")?.textContent ?? null,
        lessonHidden: (document.querySelector<HTMLElement>(".session.in-front .now.lesson article")?.offsetHeight ?? -1) === 0,
        line: document.querySelector('.session.in-front [data-drive="look-back"]')?.textContent ?? null,
        lineShown: getComputedStyle(document.querySelector('.session.in-front [data-drive="look-back"]') ?? document.body).opacity === "1",
      });
      const asLeft = pageNow();
      press("ArrowUp", { meta: true });
      await until("⌘↑ to leave the task alone on the page", () => actions.session()?.probe().page === "folded", 3000);
      await wait(300);
      const folded = pageNow();
      press("ArrowUp", { meta: true });
      await until("⌘↑ to open the lesson over the task", () => actions.session()?.probe().page === "open", 3000);
      await wait(300);
      steps.reopenedPage = { asLeft, folded, back: pageNow() };
      if (asLeft.page !== "open" || asLeft.words !== null || asLeft.lessonHidden || !asLeft.line?.includes("Hide the lesson"))
        throw new Error(`a session opened again with its task open does not show its lesson: ${JSON.stringify(asLeft)}`);
      if (folded.page !== "folded" || !folded.words?.includes("3 + 3") || !folded.lessonHidden || !folded.line?.includes("Show the lesson") || !folded.line.includes("⌘↑") || !folded.lineShown)
        throw new Error(`⌘↑ did not leave the task alone with the way back in view: ${JSON.stringify(folded)}`);
      const head = document.querySelector(".session.in-front .now.lesson .head")!.getBoundingClientRect().top;
      const first = document.querySelector(".session.in-front .now.lesson article")!.getBoundingClientRect().top;
      const again = (await api.lessonPage(folder, sessions[0].session, null, 400)).turns;
      steps.reopened = { headAbove: head < first, turns: again.length, open: session().open };
      if (!(head < first)) throw new Error("a reopened session drew its turns above its heading");
      if (again.length !== turns.length || session().open) throw new Error("opening a kept session sent something");
      const probe = actions.session()?.probe();
      steps.reopened = { ...(steps.reopened as object), line: probe?.line, task: probe?.task !== null };
      if (probe?.line === "raised") throw new Error("a reopened session opened with its line raised over the page");

      {
        const lineNow = () => document.querySelector<HTMLElement>('.session.in-front [data-drive="composer"]')!;
        const view = document.querySelector<HTMLElement>(".session.in-front main.surface")!;
        const write = (value: string) => {
          const line = lineNow();
          boxOf(line)!.put(value);
        };
        const frame = () =>
          within("drawing the window's next frame (a covered window draws none)", new Promise<void>((done) => requestAnimationFrame(() => done())), 10_000);
        const copy = () => document.querySelector(".session.in-front .foot .parked") !== null;
        const place = () => Math.round(lineNow().getBoundingClientRect().bottom - view.getBoundingClientRect().bottom);

        lineNow().focus();
        let words = "one\ntwo\nthree\nfour\nfive\nsix";
        write(words);
        await wait(300);
        const scrolls = view.scrollHeight - view.clientHeight;
        const rest = place();
        let lowest = rest;
        for (let n = 0; n < 14; n++) {
          words = words.slice(0, -1);
          write(words);
          await frame();
          await frame();
          lowest = Math.max(lowest, place());
        }
        await wait(200);
        const fromFoot = fromEnd() ?? 0;
        write("");

        await actions.session()!.say("Before that.");
        await until("the reply that opens the session again", () => idle() && session().live?.learner === "Before that.", 15_000);
        lineNow().focus();
        write("the caret stays in these words");
        boxOf(lineNow())!.select(9);
        void actions.session()!.say("By the way.");
        await until("the reply that ends while words are on the line", () => idle() && session().live?.learner === "By the way.", 15_000);
        await wait(300);
        const caret = boxOf(lineNow())!.from();
        write("");

        const tall = `SLOW\n${Array.from({ length: 60 }, (_, n) => `row ${n + 1}`).join("\n")}\nwhich row is last?`;
        void actions.session()!.say(tall);
        await until("the slow reply to begin", () => session().live?.learner.startsWith("SLOW") === true && !idle(), 10_000);
        let looks = 0;
        let copies = 0;
        const began = performance.now();
        while (performance.now() - began < 1500) {
          looks += 1;
          if (copy()) copies += 1;
          await wait(50);
        }
        await api.interrupt();
        await until("the slow reply to stop", () => idle(), 15_000);
        const atStop = copy();
        const afterStop: boolean[] = [];
        for (let n = 0; n < 20; n++) {
          afterStop.push(copy());
          await wait(50);
        }
        const changed = afterStop.filter((each) => each !== atStop).length;

        steps.steadyLine = { scrolls, rest, lowest, fromFoot, caret, looks, copies, atStop, changed };
        const wrong: string[] = [];
        if (scrolls < 100) wrong.push(`the lesson was too short to scroll (${scrolls} px), so the line could not be seen to move`);
        if (lowest - rest > 2 || fromFoot > 6) wrong.push(`taking words off the line left it ${lowest - rest} px under its place, the lesson ${fromFoot} px from its end`);
        if (caret !== 9) wrong.push(`a reply ending moved the caret from 9 to ${caret}`);
        if (copies === 0) wrong.push(`the task's copy did not come in while the reply to a question streamed with the task out of view, in ${looks} looks`);
        if (changed > 0) wrong.push(`the task's copy came or went after the reply had ended, in ${changed} of ${afterStop.length} looks`);
        if (wrong.length > 0) throw new Error(wrong.join("; "));
      }
      await actions.session()!.say("6", "answer");
      await until("the reply to the reopened session's answer", () => idle() && session().live?.learner.includes("6") === true, 15_000);
      const afterAnswer = actions.session()?.probe().task ?? null;
      await actions.session()!.say("Another.\n\n**Task.** What is 5 + 5?");
      await until("the reply that poses the next task", () => idle() && session().live?.learner.includes("Another") === true, 15_000);
      const nextTask = actions.session()?.probe().task ?? null;
      steps.reopenedTask = { left: probe?.task ?? null, afterAnswer, next: nextTask };
      if (!probe?.task?.includes("3 + 3")) throw new Error(`a reopened session did not have the task it was left with: ${JSON.stringify(steps.reopenedTask)}`);
      if (afterAnswer !== null) throw new Error(`a task answered in a reopened session stayed open: ${JSON.stringify(steps.reopenedTask)}`);
      if (!nextTask?.includes("5 + 5")) throw new Error(`the task posed in a reopened session is not the open one: ${JSON.stringify(steps.reopenedTask)}`);

      const keptTurns = async () => ((await api.lessonPage(folder, sessions[0].session, null, 400)).turns).length;
      const keptBefore = await keptTurns();
      const lessonLine = () => document.querySelector<HTMLElement>('.session.in-front [data-drive="composer"]')!;
      lessonLine().focus();
      boxOf(lessonLine())!.put("EXPIRED 10");
      const sureOnLine = () => document.querySelector('.session.in-front [data-drive="sure-unsure"]')?.getAttribute("aria-checked") === "true";
      await until("how sure he is, beside the words on the one line", () => document.querySelector('.session.in-front [data-drive="sure-unsure"]') !== null, 3000);
      document.querySelector<HTMLElement>('.session.in-front [data-drive="sure-unsure"]')!.click();
      await until("Unsure to be chosen", sureOnLine, 3000);
      lessonLine().dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true }));
      await until("the notice that Claude Code is signed out", () => actions.session()?.probe().busy === false && session().notices.some((notice) => notice.kind === "sign_in"), 15_000);
      await wait(300);
      const signedOut = {
        shownAsReply: document.querySelector(".session.in-front .now.lesson")?.textContent?.includes("Failed to authenticate") ?? true,
        onLine: boxOf(lessonLine())!.value(),
        unsure: sureOnLine(),
        task: actions.session()?.probe().task ?? null,
        kept: (await keptTurns()) - keptBefore,
        signIn: document.querySelector('.session.in-front [data-drive="sign-in"]') !== null,
        home: "",
      };
      const lessonTab = actions.active();
      actions.run("home");
      await until("Home to ask for the sign-in", () => document.querySelector('[data-page="home"] h1')?.textContent?.includes("Sign in") === true, 10_000).catch(() => {});
      signedOut.home = document.querySelector('[data-page="home"] h1')?.textContent ?? "";
      actions.run("tab", lessonTab);
      await until("the session in front again", () => actions.active() === lessonTab, 3000);
      steps.signedOut = signedOut;
      if (signedOut.shownAsReply) throw new Error("Claude Code's line for a sign-in that ran out was drawn in the lesson");
      if (signedOut.onLine !== "EXPIRED 10") throw new Error(`an answer that reached no tutor is not back on the line: ${JSON.stringify(signedOut)}`);
      if (!signedOut.unsure) throw new Error(`an answer that reached no tutor came back without how sure he was: ${JSON.stringify(signedOut)}`);
      if (!signedOut.task?.includes("5 + 5")) throw new Error(`an answer that reached no tutor closed its task: ${JSON.stringify(signedOut)}`);
      if (signedOut.kept !== 0) throw new Error(`an answer that reached no tutor was kept as a turn: ${JSON.stringify(signedOut)}`);
      if (!signedOut.signIn) throw new Error("the notice that Claude Code is signed out has no Sign in");
      if (!signedOut.home.includes("Sign in")) throw new Error(`Home still took Claude Code as signed in: ${signedOut.home}`);
      document.querySelector<HTMLElement>('.session.in-front [data-drive="sign-in"]')!.click();
      let signedIn = false;
      for (let tries = 0; tries < 100 && !signedIn; tries++) {
        signedIn = (await api.account()).signed_in;
        if (!signedIn) await wait(150);
      }
      if (!signedIn) throw new Error("Sign in on the notice did not start Claude Code's sign-in");
      lessonLine().focus();
      lessonLine().dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true }));
      await until("the reply to the answer sent again", () => idle() && (session().live?.learner ?? "") === "EXPIRED 10" && (session().live?.done.join(" ").includes("You said") ?? false), 15_000);
      const signalsAgain = session().live?.signals ?? null;
      const sentAgain = { kept: (await keptTurns()) - keptBefore, task: actions.session()?.probe().task ?? null, onLine: boxOf(lessonLine())!.value(), line: signalsAgain?.line === true, unsure: signalsAgain?.confidence === "unsure", closed: false };
      const resentMark: Mark = { id: "resent-10:sum", at: minuteOf(Date.now()), label: "5 + 5", mark: "right", help: "none", cold: true, paper: null, record: true };
      const { marks: marksBeforeResent } = api;
      api.marks = async (inFolder) => [...((await marksBeforeResent.call(api, inFolder)) ?? []), resentMark];
      try {
        actions.session()!.event({ type: "marked", mark: resentMark });
        await until("the task to close when the mark on the answer sent again comes in", () => actions.session()?.probe().task === null, 3000).catch(() => {});
        sentAgain.closed = actions.session()?.probe().task === null;
      } finally {
        api.marks = marksBeforeResent;
      }
      steps.sentAgain = sentAgain;
      if (sentAgain.kept !== 1 || !sentAgain.task?.includes("5 + 5") || sentAgain.onLine !== "" || !sentAgain.line || !sentAgain.unsure || !sentAgain.closed)
        throw new Error(`the answer sent again after the sign-in was not taken as one message from the line, kept open until its mark came in and closed by it: ${JSON.stringify(sentAgain)}`);
    });

    section("cited", async () => {
      await inLesson();
      void actions.session()!.say("[Week 1 slides, p. 1](Study/materials/Week%201%20slides.pdf#page=1&q=words+on+page+two)");
      const citing = () => document.querySelector<HTMLElement>('.session.in-front article.turn .tutor a[href*="q=words"]');
      await until("the reply that cites words on a page", () => idle() && citing() !== null, 15_000);
      const panel = () => document.querySelector<HTMLElement>('.session.in-front [data-role="side-panel"]');
      const shownBefore = panel() !== null;
      citing()!.click();
      const shade = () => panel()?.querySelector<HTMLElement>('.doc-page[data-page="2"] .textLayer > .doc-cited') ?? null;
      await until("the cited words lit up on the page that holds them", () => shade() !== null, 10_000);
      await wait(300);
      const words = Array.from(panel()!.querySelectorAll<HTMLElement>('.doc-page[data-page="2"] .textLayer span')).find((span) => (span.textContent ?? "").includes("words on page two"))!;
      const lit = shade()!.getBoundingClientRect();
      const line = words.getBoundingClientRect();
      const frame = panel()!.querySelector<HTMLElement>('[data-role="doc-pages"]')!.getBoundingClientRect();
      const cited = {
        shades: panel()!.querySelectorAll(".doc-cited").length,
        startsAfterTheFirstWord: lit.left > line.left + line.width * 0.2,
        endsWithTheLine: Math.abs(lit.right - line.right) < 3,
        onTheLine: lit.top >= line.top - 3 && lit.bottom <= line.bottom + 3,
        inView: lit.top >= frame.top && lit.bottom <= frame.bottom,
      };
      steps.cited = cited;
      if (cited.shades !== 1 || !cited.startsAfterTheFirstWord || !cited.endsWithTheLine || !cited.onTheLine || !cited.inView) throw new Error(`the words a link cites were not lit up where they are: ${JSON.stringify(cited)}`);
      panel()!.querySelector<HTMLElement>(".side-tab.here .side-close")?.click();
      await until("the cited document to close", () => (panel()?.querySelector(".doc-page") ?? null) === null, 3000);

      void actions.session()!.say("[Week 1 notes](Study/materials/Week%201%20notes.md#q=the+spread+of+the+sample+mean)");
      const citingNotes = () => document.querySelector<HTMLElement>('.session.in-front article.turn .tutor a[href*="q=the+spread"]');
      await until("the reply that cites words in a text file", () => idle() && citingNotes() !== null, 15_000);
      citingNotes()!.click();
      const litUp = () => Array.from((CSS.highlights.get("doc-cited") ?? new Highlight()).values())[0] as Range | undefined;
      await until("the cited words lit up in the text file", () => panel()?.querySelector(".doc-flow") != null && litUp() !== undefined, 10_000);
      const flow = panel()!.querySelector<HTMLElement>(".doc-flow")!.getBoundingClientRect();
      const litBox = litUp()!.getBoundingClientRect();
      const citedText = { words: litUp()!.toString(), inView: litBox.height > 0 && litBox.top >= flow.top && litBox.bottom <= flow.bottom, scrolled: panel()!.querySelector<HTMLElement>(".doc-flow")!.scrollTop > 0 };
      steps.citedText = citedText;
      if (citedText.words !== "the spread of the sample mean") throw new Error(`the words cited in a text file were not the ones lit up: ${JSON.stringify(citedText)}`);
      if (!citedText.inView || !citedText.scrolled) throw new Error(`the words cited in a text file were not brought into view: ${JSON.stringify(citedText)}`);
      panel()!.querySelector<HTMLElement>(".side-tab.here .side-close")?.click();
      await until("the cited text file to close", () => (panel()?.querySelector(".doc-flow") ?? null) === null, 3000);
      if (CSS.highlights.has("doc-cited")) throw new Error("the shade of a closed text file was left behind");
      if (!shownBefore && panel() !== null) document.querySelector<HTMLElement>('[data-drive="plan-toggle"]')?.click();
      await until("the panel as it was before the cited page", () => (panel() !== null) === shownBefore, 3000);
    });

    section("steady-page", async () => {
      await inLesson();
      const view = document.querySelector<HTMLElement>(".session.in-front main.surface")!;
      const frame = () => within("drawing the window's next frame (a covered window draws none)", new Promise<void>((done) => requestAnimationFrame(() => done())), 10_000);
      const line = () => document.querySelector<HTMLElement>('.session.in-front [data-drive="composer"]')!;
      const writeLine = (value: string) => {
        boxOf(line())!.put(value);
      };
      const key = (init: KeyboardEventInit, on: EventTarget = document.body) => on.dispatchEvent(new KeyboardEvent("keydown", { bubbles: true, cancelable: true, ...init }));
      const paragraphs = (name: string, count: number) =>
        Array.from({ length: count }, (_, n) => `${name} paragraph ${n + 1} says that the half-width falls because $t^*$ also falls, so that the reply runs well past one screen.`).join("\n\n");
      const block = (words: string) => [...document.querySelectorAll<HTMLElement>(".session.in-front .now > article.turn .tutor .prose > *")].reverse().find((each) => (each.textContent ?? "").includes(words)) ?? null;
      const topOf = (words: string) => block(words)?.getBoundingClientRect().top ?? Number.NaN;
      const written = (words: string) => {
        const live = session().live;
        return live !== null && tutorText(live).includes(words);
      };
      const select = (el: Element) => {
        (document.activeElement as HTMLElement | null)?.blur();
        const range = document.createRange();
        range.selectNodeContents(el);
        window.getSelection()!.removeAllRanges();
        window.getSelection()!.addRange(range);
      };
      const clearLine = async () => {
        line().focus();
        writeLine("");
        key({ key: "Backspace" }, line());
        key({ key: "Escape" }, line());
        await frame();
      };
      const steady: Record<string, unknown> = {};
      steps.steadyPage = steady;

      const pane = document.createElement("div");
      pane.style.cssText = "position: absolute; left: -9999px; top: 0; width: 400px; height: 200px; overflow-y: auto; overflow-anchor: none";
      const blocks = Array.from({ length: 8 }, (_, n) => `<p style="height: 60px; margin: 0">Block ${n + 1}</p>`).join("");
      pane.innerHTML = `<section class="now"><article class="turn" data-ms="1"><p class="you" style="margin: 0">Asked.</p><div class="tutor"><div class="prose">${blocks}</div></div></article><div class="foot" style="height: 40px"></div></section>`;
      document.body.appendChild(pane);
      const page = pane.querySelector<HTMLElement>(".now")!;
      const place = readingSpot(() => pane, () => page);
      place.settle();
      pane.scrollTop -= 230;
      place.scrolled();
      const atTop = [...page.querySelectorAll<HTMLElement>(".prose > p")].find((each) => each.getBoundingClientRect().bottom > pane.getBoundingClientRect().top + 1)!;
      const name = atTop.textContent ?? "";
      const was = atTop.getBoundingClientRect().top;
      const prose = page.querySelector<HTMLElement>(".prose")!;
      prose.innerHTML = blocks;
      const heading = document.createElement("h2");
      heading.style.cssText = "height: 30px; margin: 0";
      page.querySelector(".tutor")!.before(heading);
      place.settle();
      const redrawn = [...prose.children].find((each) => each.textContent === name)!.getBoundingClientRect().top;
      pane.remove();
      steady.redrawn = { name, moved: Math.round(redrawn - was) };
      if (Math.abs(redrawn - was) > 1) throw new Error(`a paragraph redrawn with a heading added above it was not held: ${JSON.stringify(steady.redrawn)}`);

      await actions.session()!.say(`${paragraphs("Earlier", 10)}\n\n**Task.** What is 7 + 7?`);
      await until("the long reply that poses a task", () => idle() && actions.session()?.probe().task?.includes("7 + 7") === true, 15_000);

      const copied = () => document.querySelector(".session.in-front .foot .parked") !== null;
      const watchCopy = async (words: string, said?: "help" | "answer") => {
        const before = copied();
        void actions.session()!.say(words, said);
        await until(`"${words}" sent`, () => session().live?.learner === words, 10_000);
        const seen: { copy: boolean; streaming: boolean }[] = [];
        while (!idle()) {
          seen.push({ copy: copied(), streaming: session().live?.status === "writing" });
          await frame();
        }
        for (let n = 0; n < 12; n++) {
          seen.push({ copy: copied(), streaming: false });
          await frame();
        }
        const ended = seen.map((each) => each.streaming).lastIndexOf(true);
        const atEnd = ended >= 0 ? seen[ended].copy : null;
        return {
          before,
          cameWhileStreaming: seen.some((each) => each.copy && each.streaming),
          shownInLooks: seen.filter((each) => each.copy).length,
          looks: seen.length,
          changedAfterStreaming: atEnd === null ? 0 : seen.slice(ended + 1).filter((each) => each.copy !== atEnd).length,
        };
      };
      const sideQuestion = await watchCopy("PACED SAVING LONGER A side question: why does the interval narrow?");
      steady.copyForQuestion = sideQuestion;
      if (sideQuestion.before || !sideQuestion.cameWhileStreaming || sideQuestion.changedAfterStreaming > 0)
        throw new Error(`with the task on screen, a question's reply that pushed it away did not bring its copy in while it streamed, or the copy changed after: ${JSON.stringify(sideQuestion)}`);
      const lost = await watchCopy("PACED SAVING LONGER I'm lost", "help");
      steady.copyForHelp = lost;
      if (!lost.before || lost.shownInLooks !== lost.looks) throw new Error(`"I'm lost" was not treated as a question: the task's copy went: ${JSON.stringify(lost)}`);
      const answered = await watchCopy("PACED SAVING 14", "answer");
      steady.copyForAnswer = answered;
      if (!answered.before || answered.shownInLooks > 0) throw new Error(`after an answer the task's copy stayed or came back: ${JSON.stringify(answered)}`);

      void actions.session()!.say(`PACED SAVING\n\n${paragraphs("Ending", 4)}\n\n**Task.** What is 7 + 7?`);
      await until("the paced reply's last words", () => written("Ending paragraph 4 says") && written("What is 7 + 7?"), 15_000);
      await frame();
      const atEnd: number[] = [];
      let sawSaving = false;
      while (!idle()) {
        atEnd.push(topOf("Ending paragraph 3 says"));
        sawSaving ||= document.querySelector(".session.in-front .working")?.textContent?.includes("saving") === true;
        await frame();
      }
      for (let n = 0; n < 10; n++) {
        atEnd.push(topOf("Ending paragraph 3 says"));
        await frame();
      }
      steady.atEnd = { sawSaving, spread: Math.round(Math.max(...atEnd) - Math.min(...atEnd)) };
      if (!sawSaving) throw new Error("the stand-in's reply never showed that it was saving the work");
      if (Math.max(...atEnd) - Math.min(...atEnd) > 1) throw new Error(`at the end of the page, the reply moved while the tutor saved and finished: ${JSON.stringify(steady.atEnd)}`);

      const fromTheEnd = () => Math.round(view.scrollHeight - view.clientHeight - view.scrollTop);
      const startedAt = fromTheEnd();
      const slowly: number[] = [];
      for (let n = 0; n < 4; n++) {
        view.scrollTop -= 3;
        await frame();
        await frame();
        slowly.push(fromTheEnd());
      }
      steady.slowScroll = { startedAt, slowly };
      if (startedAt > 0 || slowly.join() !== "3,6,9,12") throw new Error(`a slow scroll up from the end was pulled back: ${JSON.stringify(steady.slowScroll)}`);
      view.scrollTop = view.scrollHeight;
      await frame();
      await frame();

      void actions.session()!.say(`PACED SAVING\n\n${paragraphs("Reading", 14)}\n\n**Task.** What is 8 + 8?`);
      await until("the paced reply to run past a screen", () => written("Reading paragraph 8 says"), 15_000);
      await frame();
      const reading = [...document.querySelectorAll<HTMLElement>(".session.in-front .now > article.turn:last-of-type .tutor .prose > p")].find((each) => each.getBoundingClientRect().top > view.getBoundingClientRect().top + 60);
      const held = reading?.textContent?.match(/Reading paragraph \d+ says/)?.[0] ?? "";
      if (!held) throw new Error("no paragraph of the paced reply was in view to hold");
      const before = topOf(held);
      const spacer = document.createElement("div");
      spacer.style.height = "120px";
      view.scrollTop -= 300;
      document.querySelector(".session.in-front .now > article.turn")!.prepend(spacer);
      await frame();
      await frame();
      const sameFrame = Math.round(topOf(held) - (before + 300));
      const around = line().closest<HTMLElement>(".foot")!;
      const readAt = view.scrollTop;
      boxOf(line())!.focus();
      around.tabIndex = -1;
      around.focus({ preventScroll: true });
      around.removeAttribute("tabindex");
      const picked = window.getSelection();
      const leftInLine = document.activeElement !== line() && picked !== null && picked.anchorNode !== null && line().contains(picked.anchorNode);
      boxOf(line())!.focus();
      const onFocus = { leftInLine, moved: Math.round(view.scrollTop - readAt) };
      writeLine("w");
      await frame();
      const raised = document.querySelector(".session.in-front .foot.raised") !== null;
      const kept: number[] = [];
      const pageAt: number[] = [];
      let strip: { inside: boolean } | null = null;
      while (!idle()) {
        kept.push(topOf(held));
        pageAt.push(view.scrollTop);
        const working = document.querySelector<HTMLElement>(".session.in-front .foot.raised > .working");
        if (working?.textContent?.includes("saving")) strip = { inside: working.getBoundingClientRect().top >= working.parentElement!.getBoundingClientRect().top };
        await frame();
      }
      const whileBusy = kept.length;
      for (let n = 0; n < 10; n++) {
        kept.push(topOf(held));
        pageAt.push(view.scrollTop);
        await frame();
      }
      spacer.remove();
      await frame();
      await frame();
      kept.push(topOf(held));
      pageAt.push(view.scrollTop);
      const moves = kept.flatMap((top, n) => (n > 0 && Math.abs(top - kept[n - 1]) > 1 ? [{ look: n, by: Math.round(top - kept[n - 1]), page: Math.round(pageAt[n] - pageAt[n - 1]) }] : [])).slice(0, 4);
      const task = actions.session()?.probe().task ?? "";
      steady.readingBack = { held, sameFrame, onFocus, raised, strip, spread: Math.round(Math.max(...kept) - Math.min(...kept)), moves, looks: { whileBusy, all: kept.length }, task };
      if (Math.abs(sameFrame) > 1) throw new Error(`a change above the page in the frame the reader scrolled moved the paragraph read by ${sameFrame} px: ${JSON.stringify(steady.readingBack)}`);
      if (!onFocus.leftInLine) throw new Error(`the selection could not be left in the line while it was out of focus, as a mouse press in the window leaves it: ${JSON.stringify(steady.readingBack)}`);
      if (Math.abs(onFocus.moved) > 1) throw new Error(`scrolled up, the line took focus with the selection left in it and the page moved by ${onFocus.moved} px: ${JSON.stringify(steady.readingBack)}`);
      if (!task.includes("8 + 8")) throw new Error(`the paced reply's task did not become the open one: ${JSON.stringify(steady.readingBack)}`);
      if (Math.max(...kept) - Math.min(...kept) > 1) throw new Error(`scrolled up, the paragraph read moved while the reply set a new task, saved and ended: ${JSON.stringify(steady.readingBack)}`);
      if (!copied()) throw new Error("with the line raised and the open question out of view, the question was not shown above the line");
      if (!raised || strip?.inside !== true) throw new Error(`with the line raised, "saving your work" was not inside the line's panel: ${JSON.stringify(steady.readingBack)}`);
      await clearLine();

      const passage = block("Reading paragraph 5 says")!;
      select(passage);
      for (const type of ["pointerdown", "mousedown", "pointerup", "mouseup", "click"]) passage.dispatchEvent(new MouseEvent(type, { bubbles: true, cancelable: true, button: 0 }));
      await frame();
      const afterClick = { selected: (window.getSelection()?.toString() ?? "").includes("Reading paragraph 5 says"), focus: document.activeElement?.getAttribute("data-drive") ?? document.activeElement?.tagName ?? null };
      steady.afterClick = afterClick;
      if (!afterClick.selected || afterClick.focus === "composer") throw new Error(`the click that ends a drag lost the selection: ${JSON.stringify(afterClick)}`);

      select(block("Reading paragraph 5 says")!);
      key({ key: "w" });
      await frame();
      await frame();
      const quote = document.querySelector<HTMLElement>(".session.in-front .line.lesson .quote");
      const field = document.querySelector<HTMLElement>(".session.in-front .foot .field-row")!.getBoundingClientRect();
      const overPassage = {
        page: actions.session()?.probe().page ?? null,
        tex: quote?.querySelector(".formula")?.getAttribute("data-tex") ?? null,
        doubled: /t\s*∗\s*t\s*∗/.test(quote?.textContent ?? ""),
        lineInView: field.bottom <= view.getBoundingClientRect().bottom + 1,
      };
      steady.overPassage = overPassage;
      if (overPassage.page !== "open") throw new Error(`typing over a passage folded the lesson: ${JSON.stringify(overPassage)}`);
      if (overPassage.tex !== "t^*" || overPassage.doubled) throw new Error(`the quote did not keep the passage's formula as one formula: ${JSON.stringify(overPassage)}`);
      if (!overPassage.lineInView) throw new Error(`the line holding the quote was left below the window: ${JSON.stringify(overPassage)}`);
      await clearLine();

      const asked = document.querySelector<HTMLElement>(".session.in-front .turn.open .prose p.task") ?? block("8 + 8");
      if (!asked) throw new Error("the open task's paragraph is not on the page");
      select(asked);
      key({ key: "w" });
      await frame();
      const overTask = { page: actions.session()?.probe().page ?? null, quoted: document.querySelector(".session.in-front .line.lesson .quote") !== null };
      steady.overTask = overTask;
      if (overTask.page !== "open" || !overTask.quoted) throw new Error(`typing over the task did not quote it with the lesson still shown: ${JSON.stringify(overTask)}`);
      await clearLine();

      window.getSelection()!.removeAllRanges();
      boxOf(line())!.focus();
      await frame();
      await frame();
      const typedAt = view.scrollTop;
      writeLine("my answer");
      await frame();
      await frame();
      const typing = { page: actions.session()?.probe().page ?? null, moved: Math.round(view.scrollTop - typedAt), question: copied(), raised: document.querySelector(".session.in-front .foot.raised") !== null };
      steady.typing = typing;
      if (typing.page !== "open" || Math.abs(typing.moved) > 1 || !typing.question || !typing.raised) throw new Error(`scrolled up with a task open, writing an answer folded or moved the page, or left its question out: ${JSON.stringify(typing)}`);
      await clearLine();

      window.getSelection()!.removeAllRanges();
      line().focus();
      writeLine("draft");
      line().blur();
      key({ key: "ArrowDown" });
      const reads = document.activeElement !== line();
      key({ key: "v", metaKey: true });
      const pastes = document.activeElement === line();
      line().blur();
      key({ key: "Backspace" });
      const erases = document.activeElement === line();
      line().blur();
      key({ key: "Dead" });
      const accents = document.activeElement === line();
      steady.keys = { reads, pastes, erases, accents };
      if (!reads || !pastes || !erases || !accents) throw new Error(`from the page, a key that writes did not reach the line, or a reading key did: ${JSON.stringify(steady.keys)}`);
      await clearLine();

      const longTask = Array.from({ length: 40 }, (_, n) => `part ${n + 1} of the long question asks for one more step written out in full`).join(", ");
      await actions.session()!.say(`A long one.\n\n**Task.** ${longTask}.`);
      await until("the long task open", () => idle() && actions.session()?.probe().task?.includes("part 40") === true, 15_000);
      actions.run("look-back");
      await until("the long task alone on the page", () => actions.session()?.probe().page === "folded", 3000);
      line().focus();
      writeLine("x");
      await frame();
      await frame();
      const taskView = document.querySelector<HTMLElement>(".session.in-front .answer-task");
      const tall = { page: actions.session()?.probe().page ?? null, raised: false, taller: (taskView?.offsetHeight ?? 0) > view.clientHeight, moved: Number.NaN, wayBack: false };
      if (taskView) {
        view.scrollTop = view.scrollHeight;
        await frame();
        await frame();
        view.scrollTop -= 100;
        await frame();
        await frame();
        tall.raised = document.querySelector(".session.in-front .foot.raised") !== null;
        const was = taskView.getBoundingClientRect().top;
        view.scrollTop -= 100;
        await frame();
        await frame();
        tall.moved = Math.round(taskView.getBoundingClientRect().top - was);
        const way = document.querySelector<HTMLElement>('.session.in-front [data-drive="look-back"]')!.getBoundingClientRect();
        tall.wayBack = way.top >= view.getBoundingClientRect().top && document.elementFromPoint(way.left + 4, way.top + way.height / 2)?.closest('[data-drive="look-back"]') !== null;
      }
      steady.tallTask = tall;
      if (tall.page !== "folded" || !tall.raised || !tall.taller || tall.moved !== 100) throw new Error(`in task view with the line raised, a 100 px scroll did not move the task by 100 px: ${JSON.stringify(tall)}`);
      if (!tall.wayBack) throw new Error(`with a task taller than the window alone on the page, the way back to the lesson scrolled away: ${JSON.stringify(tall)}`);
      await clearLine();
      await actions.session()!.say("And one more.\n\n**Task.** What is 9 + 9?");
      await until("the next task", () => idle() && actions.session()?.probe().task?.includes("9 + 9") === true, 15_000);
      steady.afterFolded = actions.session()?.probe().page ?? null;
      if (steady.afterFolded !== "open") throw new Error("after a message was sent from the task alone, the next task came with the lesson still hidden");
    actions.run("close-session");
    await until("the session's tab to close again", () => actions.session() === null, 10_000);
    });

    section("long-lesson", async () => {
      const frame = () => within("drawing the window's next frame (a covered window draws none)", new Promise<void>((done) => requestAnimationFrame(() => done())), 10_000);
      const skipped = document.createElement("div");
      skipped.style.cssText = "position: absolute; left: -9999px; top: 0; width: 200px; content-visibility: hidden";
      skipped.innerHTML = '<div style="height: 20px">Read when shown.</div>';
      document.body.appendChild(skipped);
      let reads = 0;
      whenShown(skipped.firstElementChild as HTMLElement, () => (reads += 1));
      await frame();
      await frame();
      const early = reads;
      skipped.style.contentVisibility = "visible";
      await until("a read that waited for its box to be shown", () => reads > 0, 3000).catch(() => {});
      skipped.remove();
      steps.readWhenShown = { early, late: reads };
      if (early !== 0 || reads !== 1) throw new Error(`a read of a box that is not drawn did not wait until it was shown, or ran more than once: ${JSON.stringify(steps.readWhenShown)}`);

      const LONG = "selftest-long-lesson";
      const REPLIES = 150;
      const SHARE = 3;
      const part = (n: number, k: number) =>
        `**Step ${n}.${k}.** The standard error of a mean of $n$ values is $s / \\sqrt{n}$, so with $s = ${n}$ and $n = ${16 * k}$ it is $${n} / ${4 * k}$.\n\n- The sample mean $\\bar{x}$ estimates $\\mu$.\n- Its spread shrinks as $1 / \\sqrt{n}$.\n\n$$\\bar{x} \\pm t_{n-1} \\cdot \\frac{s}{\\sqrt{n}}$$`;
      const passage = (n: number) => `${[1, 2, 3, 4].map((k) => part(n, k)).join("\n\n")}\n\nPassage ${n} ends here.`;
      const long: SavedTurn[] = Array.from({ length: REPLIES }, (_, n) => ({
        session: LONG,
        ms: 1_700_000_000_000 + n * 60_000,
        learner: `Question ${n + 1}`,
        tutor: n === REPLIES - 1 ? `${passage(n + 1)}\n\n\`\`\`mermaid\ngraph LR\n  S[sample] --> M[mean]\n\`\`\`\n\n**Task.** What is 6 + 6?` : passage(n + 1),
        interrupted: false,
      }));
      const kept = api.lessonPage;
      let pagesAsked = 0;
      api.lessonPage = (inFolder, session, before, limit) => {
        if (session !== LONG) return kept.call(api, inFolder, session, before, limit);
        pagesAsked += 1;
        return Promise.resolve(pageOf(long, before, limit));
      };
      const channel = new MessageChannel();
      const turn = () =>
        new Promise<void>((done) => {
          channel.port1.onmessage = () => done();
          channel.port2.postMessage(null);
        });
      const longestBlock = async (act: () => void): Promise<number> => {
        await turn();
        const started = performance.now();
        let last = started;
        let longest = 0;
        act();
        while (last - started < 300) {
          void document.body.offsetHeight;
          const now = performance.now();
          longest = Math.max(longest, now - last);
          last = now;
          await turn();
        }
        return Math.round(longest);
      };
      const drawn = () => document.querySelectorAll(".session.in-front .now > article.turn").length;
      const page = () => actions.session()?.probe().page ?? null;
      const diagrams = () => document.querySelectorAll(".session.in-front .now > article.turn.last .diagram svg").length;
      try {
        const firstShow = await longestBlock(() => actions.openSession(folder, LONG, "A long lesson"));
        await until("the long lesson reopened on its task", () => drawn() > 0 && page() === "open", 20_000);
        const lesson = actions.active();
        const planWas = document.querySelector(".session.in-front.with-panel") !== null;
        await wait(300);
        const opened = { drawn: drawn(), asked: pagesAsked };
        if (opened.drawn > FIRST_PAGE || opened.asked !== 1) throw new Error(`a long lesson opened by reading more than its end: ${JSON.stringify(opened)}`);
        await until("the diagram in a lesson reopened on its task", () => diagrams() === 1, 10_000);
        await wait(300);
        const view = document.querySelector<HTMLElement>(".session.in-front main.surface")!;
        const turnAt = (ms: string) => document.querySelector<HTMLElement>(`.session.in-front .now > article.turn[data-ms="${ms}"]`);
        const reading = () => {
          const top = view.getBoundingClientRect().top;
          const turn = [...document.querySelectorAll<HTMLElement>(".session.in-front .now > article.turn")].find((each) => each.getBoundingClientRect().bottom > top + 1);
          return turn?.dataset.ms ? { ms: turn.dataset.ms, y: turn.getBoundingClientRect().top - top } : null;
        };
        let climb = 0;
        const moved: number[] = [];
        for (let tries = 0; drawn() < REPLIES && tries < REPLIES; tries++) {
          const had = drawn();
          let seen: ReturnType<typeof reading> = null;
          climb = Math.max(
            climb,
            await longestBlock(() => {
              view.scrollTop = 0;
              seen = reading();
            }),
          );
          await until("earlier replies drawn above as the reader nears the top", () => drawn() > had, 5000);
          await wait(50);
          const was = seen as ReturnType<typeof reading>;
          const now = was ? turnAt(was.ms) : null;
          if (was && now) {
            const by = Math.round(now.getBoundingClientRect().top - view.getBoundingClientRect().top - was.y);
            if (Math.abs(by) > 1) moved.push(by);
          }
        }
        if (drawn() !== REPLIES || moved.length > 0) throw new Error(`reading up a long lesson did not draw every reply above the reader without moving what was read: ${JSON.stringify({ drawn: drawn(), moved, asked: pagesAsked })}`);
        view.scrollTop = view.scrollHeight;
        await wait(300);
        await until("the long lesson's replies off screen to be measured", () => document.querySelector(".session.in-front [data-sizing]") === null, 20_000);
        const select = () => {
          const range = document.createRange();
          range.selectNodeContents(document.querySelector(".session.in-front .now > article.turn.last .prose > p")!);
          window.getSelection()!.removeAllRanges();
          window.getSelection()!.addRange(range);
        };
        const acts: [string, () => void][] = [
          ["select", select],
          ["clearSelection", () => window.getSelection()!.removeAllRanges()],
          ["planOpen", () => actions.run("plan")],
          ["planClose", () => actions.run("plan")],
          ["toSettings", () => actions.run("settings")],
          ["backToLesson", () => actions.run("tab", lesson)],
          ["hide", () => actions.run("look-back")],
          ["show", () => actions.run("look-back")],
        ];
        const root = document.documentElement;
        const whole = await longestBlock(() => root.toggleAttribute("data-whole", true));
        root.toggleAttribute("data-whole", false);
        await wait(300);
        const limit = Math.round(whole / SHARE);
        const best: Record<string, number> = {};
        for (let round = 0; round < 3; round++) {
          for (const [name, act] of acts) best[name] = Math.min(best[name] ?? Infinity, await longestBlock(act));
        }
        const left = { page: page(), replies: drawn(), front: actions.active() === lesson, plan: document.querySelector(".session.in-front.with-panel") !== null === planWas };
        steps.longLesson = { replies: REPLIES, whole_ms: whole, limit_ms: limit, opened, pages: pagesAsked, firstShow, climb, ...best, left };
        if (left.page !== "open" || left.replies !== REPLIES || !left.front || !left.plan) throw new Error(`the long lesson was not left as it was found: ${JSON.stringify(left)}`);
        const slow = Object.entries(best).filter(([, ms]) => ms > limit);
        if (climb > limit) slow.push(["climb", climb]);
        if (shared.config?.headless === true) {
          steps.longLesson = { ...(steps.longLesson as object), skipped: "the time limit is not judged headless: Playwright's WebKit lays out this lesson slower than the window's WKWebView", over: Object.fromEntries(slow) };
        } else if (firstShow > 2 * limit || slow.length > 0) throw new Error(`in a lesson of ${REPLIES} replies, something a learner does held the window for more than one part in ${SHARE} of what laying out every reply costs (${whole} ms here, so ${limit} ms, and twice that for the first showing): ${JSON.stringify(steps.longLesson)}`);
      } finally {
        api.lessonPage = kept;
      }
      actions.run("close-session");
      await until("the long lesson's tab to close", () => actions.session() === null, 10_000);
    });

    section("start-line", async () => {
      actions.newSession(folder);
      const word = await openModelRow("a new session's model, under More", () => true, 10_000);
      modelRow()!.click();
      await until("the list of models", () => document.querySelector(".session.in-front .model-list") !== null, 3000);
      const rows = document.querySelectorAll('.session.in-front [data-drive="model-row"]').length;
      const chosen = document.querySelector<HTMLElement>('.session.in-front [data-drive="model-row"].on')?.dataset.value ?? null;
      press("Escape");
      await wait(150);
      steps.startLine = { word, rows, chosen, closed: document.querySelector(".session.in-front .model-list") === null, focus: document.activeElement?.getAttribute("data-drive") ?? null };
      if (word !== "Opus 5.5" || rows !== 5 || chosen !== "opus") throw new Error(`the start line's model is not the pick: ${JSON.stringify(steps.startLine)}`);
      if (document.querySelector(".session.in-front .model-list") !== null || document.activeElement?.getAttribute("data-drive") !== "composer") throw new Error(`Esc did not close the list and go back to the line: ${JSON.stringify(steps.startLine)}`);
      actions.run("close-session");
      await until("the new session's tab to close", () => actions.session() === null, 10_000);
    });

    section("card", async () => {
      const sessions = [await keptLesson()];
      actions.prefer({ answer: "card" });
      actions.openSession(folder, sessions[0].session, sessions[0].title);
      await until("the session again, for its answer card", () => document.querySelector(".session.in-front .now.lesson") !== null, 10_000);
      const at = (drive: string) => document.querySelector<HTMLElement>(`.session.in-front [data-drive="${drive}"]`);
      const card = () => document.querySelector<HTMLElement>('.session.in-front [data-role="answer-card"]:not([hidden])');
      const key = (init: KeyboardEventInit, on: EventTarget | null = document.activeElement) => (on ?? document.body).dispatchEvent(new KeyboardEvent("keydown", { bubbles: true, cancelable: true, ...init }));
      await actions.session()!.say("For the copy.\n\nThe half is $\\frac{1}{2}$, so\n\n$$x^2 = 1$$\n\n1. one $a$\n2. two");
      await until("the reply with maths to copy", () => idle() && document.querySelector(".session.in-front article.turn.last .tutor .formula-display") !== null, 15_000);
      const prose = document.querySelector<HTMLElement>(".session.in-front article.turn.last .tutor .prose")!;
      const picked = document.createRange();
      picked.setStartBefore(prose.querySelectorAll("p")[1].firstChild!);
      picked.setEndAfter(prose.lastElementChild!.lastElementChild!.lastChild!);
      window.getSelection()!.removeAllRanges();
      window.getSelection()!.addRange(picked);
      const board = new DataTransfer();
      const copying = new ClipboardEvent("copy", { bubbles: true, cancelable: true, clipboardData: board });
      prose.dispatchEvent(copying);
      const copied = board.getData("text/plain");
      window.getSelection()!.removeAllRanges();
      const into = boxOf(at("composer"))!;
      into.put(copied);
      await wait(150);
      steps.copied = { copied, taken: copying.defaultPrevented, drawn: at("composer")!.querySelectorAll(".line-maths").length };
      if (copied !== "The half is $\\frac{1}{2}$, so\n\n$$x^2 = 1$$\n\n1. one $a$\n2. two" || !copying.defaultPrevented || at("composer")!.querySelectorAll(".line-maths").length !== 3) throw new Error(`maths copied from a lesson is not clean TeX, or the line does not draw it: ${JSON.stringify(steps.copied)}`);
      into.put("");
      const asksIt = (root: ParentNode | null | undefined) => (root?.textContent ?? "").includes("9 + 9");
      await actions.session()!.say("For the card.\n\n**Task.** What is 9 + 9?");
      await until("the task's card", () => idle() && asksIt(card()), 15_000);
      await until("the answer to have the keyboard", () => document.activeElement === at("answer"), 3000);
      const proseShows = [...document.querySelectorAll<HTMLElement>(".session.in-front article.turn.last .tutor .prose > *")].some((block) => asksIt(block) && block.offsetHeight > 0);
      const asked = { once: !proseShows, chat: at("composer") !== null };
      boxOf(at("answer"))!.put("eighteen s");
      key({ key: "Tab" });
      const landed = document.activeElement?.getAttribute("data-drive") ?? null;
      key({ key: "g" });
      await until("Guess to be chosen by its letter", () => at("sure-guess")?.getAttribute("aria-checked") === "true", 3000);
      const guess = { words: boxOf(at("answer"))!.value(), chosen: card()?.querySelector('[role="radio"][aria-checked="true"]')?.getAttribute("data-drive") ?? null };
      key({ key: "ArrowDown" });
      const crossed = document.activeElement === at("composer");
      boxOf(at("composer"))!.put("PACED SAVING why would it be that?");
      key({ key: "Enter" });
      await until("the question asked while the task is open", () => session().live?.learner.startsWith("PACED SAVING why") === true, 5000);
      const beside = { said: session().live?.said ?? null, signals: session().live?.signals ?? null, card: card() !== null };
      await until("the reply to the question", () => idle(), 15_000);
      await wait(300);
      const kept = { draft: boxOf(at("answer"))?.value() ?? null, asks: asksIt(card()) };
      key({ key: "ArrowUp" });
      const returned = document.activeElement === at("answer");
      key({ key: "Enter" });
      await until("the answer sent from the card", () => session().live?.learner === "eighteen s", 5000);
      const answered = { said: session().live?.said ?? null, signals: session().live?.signals ?? null, card: card() !== null };
      await until("the reply to the answer", () => idle(), 15_000);
      await wait(300);
      const lineAfter = boxOf(at("composer"))!.value();
      steps.card = { asked, landed, guess, crossed, beside, kept, returned, answered, lineAfter };
      const right =
        asked.once && asked.chat && landed === "from-memory" && guess.words === "eighteen s" && guess.chosen === "sure-guess" && crossed && beside.said === null && !beside.signals?.answer && beside.card && kept.draft === "eighteen s" && kept.asks && returned && lineAfter === "";
      if (!right || answered.said !== "answer" || !answered.signals?.answer || answered.signals.confidence !== "guess" || answered.card) throw new Error(`the task's card did not keep answers and talk apart: ${JSON.stringify(steps.card)}`);
      await actions.session()!.say("One more.\n\n**Task.** What is 7 + 7?");
      await until("the next task's card", () => idle() && (card()?.textContent ?? "").includes("7 + 7"), 15_000);
      const keptTurnsNow = async () => (await api.lessonPage(folder, sessions[0].session, null, 400)).turns.length;
      const keptBeforeDrop = await keptTurnsNow();
      boxOf(at("answer"))!.put("DROPPED 14");
      await until("how sure he is, on the card", () => at("sure-unsure") !== null, 3000);
      at("sure-unsure")!.click();
      await until("Unsure to be chosen on the card", () => at("sure-unsure")?.getAttribute("aria-checked") === "true", 3000);
      at("answer")!.focus();
      key({ key: "Enter" });
      await until("the answer that reached no tutor", () => actions.session()?.probe().busy === false && session().notices.some((notice) => notice.text.includes("529")), 15_000);
      await wait(400);
      const dropped = {
        onCard: at("answer") ? boxOf(at("answer"))!.value() : null,
        onLine: boxOf(at("composer"))!.value(),
        unsure: at("sure-unsure")?.getAttribute("aria-checked") === "true",
        keyboard: document.activeElement?.getAttribute("data-drive") ?? null,
        task: actions.session()?.probe().task ?? null,
        kept: (await keptTurnsNow()) - keptBeforeDrop,
      };
      steps.droppedFromCard = dropped;
      if (dropped.onCard !== "DROPPED 14" || dropped.onLine !== "" || !dropped.unsure || dropped.keyboard !== "answer" || !dropped.task?.includes("7 + 7") || dropped.kept !== 0) throw new Error(`an answer sent from the card that reached no tutor is not back on the card: ${JSON.stringify(dropped)}`);
      key({ key: "Enter" });
      await until("the reply to the answer sent again from the card", () => idle() && session().live?.learner === "DROPPED 14" && (session().live?.done.join(" ").includes("You said") ?? false), 15_000);
      const againFromCard = { kept: (await keptTurnsNow()) - keptBeforeDrop, task: actions.session()?.probe().task ?? null, card: card() !== null, onLine: boxOf(at("composer"))!.value(), signals: session().live?.signals ?? null };
      steps.againFromCard = againFromCard;
      if (againFromCard.kept !== 1 || againFromCard.task !== null || againFromCard.card || againFromCard.onLine !== "" || !againFromCard.signals?.answer || againFromCard.signals.confidence !== "unsure") throw new Error(`the answer sent again from the card was not taken as one answer: ${JSON.stringify(againFromCard)}`);

      const { openSession: openIt, send: sendIt, marks: marksIt } = api;
      const ways: Record<string, unknown> = {};
      steps.neverLost = ways;
      let posed = 20;
      try {
        for (const design of ["card", "line"] as const) {
          const other = design === "card" ? "line" : "card";
          const boxIn = (which: string) => (which === "card" ? at("answer") : at("composer"));
          const maths = () => document.querySelector<HTMLElement & { getValue: (format: string) => string; setValue: (tex: string) => void }>(".session.in-front .line.lesson math-field");
          const chosen = () => Array.from(document.querySelectorAll('.session.in-front [role="radio"][aria-checked="true"]')).map((each) => each.getAttribute("data-drive"));
          const keptTurnsOf = async (words: string) => (await api.lessonPage(folder, sessions[0].session, null, 400)).turns.filter((turn) => turn.learner.startsWith(words)).length;
          const look = async (words: string, which: string = design) => ({
            box: boxIn(which) ? boxOf(boxIn(which))!.value() : null,
            chat: which === "card" ? boxOf(at("composer"))!.value() : null,
            field: maths()?.getValue("latex") ?? null,
            files: document.querySelectorAll(".session.in-front .attached .file").length,
            chosen: chosen(),
            page: Array.from(document.querySelectorAll(".session.in-front .you")).filter((each) => each.textContent?.startsWith(words)).length,
            kept: await keptTurnsOf(words),
          });
          const whole = (words: string, which: string = design) => ({ box: words, chat: which === "card" ? "" : null, field: "\\frac12", files: 1, chosen: ["sure-unsure"], page: 0, kept: 0 });
          const sent = (n: number, kept = n) => ({ box: design === "card" ? null : "", chat: design === "card" ? "" : null, field: null, files: 0, chosen: [], page: n, kept });
          const is = async (what: string, words: string, wanted: object, which: string = design) => {
            const seen = await look(words, which);
            ways[`${design}: ${what}`] = seen;
            if (JSON.stringify(seen) !== JSON.stringify(wanted)) throw new Error(`${design} design, ${what}: ${JSON.stringify(seen)} where ${JSON.stringify(wanted)} was due`);
          };
          const settled = async (what: string) => {
            await wait(150);
            await until(what, () => actions.session()?.probe().busy === false && at("stop") === null, 15_000);
            await wait(350);
          };
          const pose = async () => {
            posed += 1;
            await actions.session()!.say(`And now.\n\n**Task.** What is ${posed} + ${posed}?`);
            await until("the next task to write on", () => idle() && actions.session()?.probe().task?.includes(`${posed} + ${posed}`) === true && boxIn(design) !== null, 15_000);
            await wait(200);
          };
          const fill = async (words: string) => {
            boxIn(design)!.focus();
            boxOf(boxIn(design))!.put(words);
            actions.session()!.drop([`${folder}/Study/materials/Week 1 slides.pdf`]);
            await until("the file beside the words", () => document.querySelectorAll(".session.in-front .attached .file").length === 1, 10_000);
            at("sure-unsure")!.click();
            boxIn(design)!.focus();
            key({ key: "\\" });
            await until("the finder", () => at("maths-find") !== null, 3000);
            at("maths-find")!.focus();
            key({ key: "Tab" });
            await until("the maths field", () => maths()?.shadowRoot != null && document.activeElement === maths(), 10_000);
            maths()!.setValue("\\frac12");
            maths()!.dispatchEvent(new InputEvent("input", { bubbles: true, composed: true }));
            await wait(150);
          };
          const enter = () => key({ key: "Enter" }, maths() ?? boxIn(design));

          actions.prefer({ answer: design, maths: "built" });
          await wait(300);
          await pose();
          const first = `QUITS before${design} it is`;
          await fill(first);
          await is("what was written", first, whole(first));
          enter();
          await settled("the tutor that quit before its reply");
          await is("the tutor quit before its reply", first, whole(first));
          if (document.activeElement !== maths()) throw new Error(`${design} design: words that came back did not bring the keyboard back to the maths: ${document.activeElement?.tagName}`);
          api.openSession = () => Promise.reject(new Error("the lesson could not be opened"));
          enter();
          await settled("the lesson that could not be opened");
          api.openSession = openIt;
          await is("the lesson could not be opened", first, whole(first));
          api.send = () => Promise.reject(new Error("the message was refused"));
          enter();
          await settled("the message that was refused");
          await is("the message was refused", first, whole(first));
          api.send = async () => {
            await wait(700);
            throw new Error("the message was refused late");
          };
          enter();
          await wait(300);
          boxOf(at("composer"))!.put("written since");
          at("composer")!.focus();
          key({ key: "Enter" });
          await settled("the message that was refused late");
          api.send = sendIt;
          const merged = await look(first);
          ways[`${design}: refused while more was written`] = merged;
          const both = design === "card" ? { ...whole(first), chat: "written since" } : { ...whole(first), box: `${first} $\\frac12$\nwritten since`, field: null };
          if (JSON.stringify(merged) !== JSON.stringify(both)) throw new Error(`${design} design, a message refused while more was written: ${JSON.stringify(merged)} where ${JSON.stringify(both)} was due`);
          if (design === "card") {
            boxOf(at("composer"))!.put("");
            maths()!.focus();
          }
          enter();
          await settled("the message sent at last");
          await is("sent at last", first, sent(1));

          for (const when of ["during", "after"]) {
            await pose();
            const words = `QUITS ${when}${design} it is`;
            await fill(words);
            enter();
            await settled(`the tutor that quit ${when} its reply`);
            await is(`the tutor quit ${when} its reply`, words, sent(1));
          }

          await pose();
          const marked = `QUITS beforemark${design} it is`;
          await fill(marked);
          api.marks = async (inFolder) => [...((await marksIt.call(api, inFolder)) ?? []), { id: `marked-${design}:task.d1`, at: minuteOf(Date.now()), label: "task D1", mark: "right", help: "none", cold: true, paper: null, record: true }];
          enter();
          await settled("the tutor that marked the answer and quit");
          api.marks = marksIt;
          const afterMark = await look(marked);
          ways[`${design}: marked, then quit`] = afterMark;
          if (afterMark.page !== 1 || afterMark.field !== null || afterMark.files !== 0 || (afterMark.box ?? "") !== "") throw new Error(`${design} design: an answer that was marked came back to be sent twice: ${JSON.stringify(afterMark)}`);

          await pose();
          boxOf(boxIn(design))!.put("half of it");
          await until("how sure he is, to stand on", () => at("sure-sure") !== null, 3000);
          at("sure-sure")!.focus();
          void actions.session()!.say("PACED and why is that?");
          await settled("a question answered while the keyboard is on the row");
          const stood = { at: document.activeElement?.getAttribute("data-drive") ?? null, words: boxOf(boxIn(design))!.value() };
          ways[`${design}: the keyboard on the row as a reply ends`] = stood;
          if (stood.at !== "sure-sure" || stood.words !== "half of it") throw new Error(`${design} design: a reply that ended took the keyboard off the row: ${JSON.stringify(stood)}`);

          const carried = `carried ${design}`;
          await fill(carried);
          if (design === "card") boxOf(at("composer"))!.put("a question beside it");
          actions.prefer({ answer: other });
          await wait(400);
          const across = await look(carried, other);
          ways[`${design}: the design changed`] = across;
          const there = design === "card" ? { ...whole(carried, other), box: `${carried} $\\frac12$\na question beside it`, field: null } : whole(carried, other);
          if (JSON.stringify(across) !== JSON.stringify(there)) throw new Error(`words written in the ${design} design did not go whole to the other: ${JSON.stringify(across)} where ${JSON.stringify(there)} was due`);
          actions.prefer({ answer: design });
          await wait(400);
          await is("the design changed back", carried, design === "card" ? { ...whole(carried), chat: "a question beside it" } : whole(carried));
          if (design === "card") boxOf(at("composer"))!.put("");
          await wait(500);
          actions.run("close-session");
          await until("the session with words in it to close", () => actions.session() === null, 10_000);
          actions.openSession(folder, sessions[0].session, sessions[0].title);
          await until("the session with words in it again", () => boxIn(design) !== null && maths()?.shadowRoot != null, 10_000);
          await wait(600);
          await is("the session closed and opened", carried, whole(carried));

          maths()!.focus();
          maths()!.setValue("\\frac{\\frac{\\placeholder{}}{\\placeholder{}}}{\\placeholder{}}");
          maths()!.dispatchEvent(new InputEvent("input", { bubbles: true, composed: true }));
          (maths() as unknown as { executeCommand: (what: string) => void }).executeCommand("moveToMathfieldStart");
          const stops: (string | null)[] = [];
          const places: string[] = [];
          for (let n = 1; n <= 3; n++) {
            key({ key: "Tab" }, maths());
            stops.push(document.activeElement?.getAttribute("data-drive") ?? null);
            (maths() as unknown as { executeCommand: (what: unknown) => void }).executeCommand(["typedText", String(n)]);
            places.push(maths()!.getValue("latex"));
          }
          key({ key: "Tab" }, maths());
          stops.push(document.activeElement?.getAttribute("data-drive") ?? null);
          const before = session().live?.since ?? null;
          const pressed = key({ key: "Enter" });
          await wait(150);
          const toggled = { sent: (session().live?.since ?? null) !== before, leftToTheSwitch: pressed };
          key({ key: "Tab" });
          stops.push(document.activeElement?.getAttribute("data-drive") ?? null);
          key({ key: "ArrowRight" });
          await wait(100);
          const arrowed = { at: document.activeElement?.getAttribute("data-drive") ?? null, chosen: chosen() };
          key({ key: "4" });
          await wait(150);
          const typedOnRow = { at: document.activeElement?.getAttribute("data-drive") ?? null, field: maths()!.getValue("latex") };
          const row = { stops, places, toggled, arrowed, typedOnRow };
          ways[`${design}: the keyboard`] = row;
          const asDue =
            JSON.stringify(stops) === JSON.stringify(["maths-field", "maths-field", "maths-field", "from-memory", "sure-unsure"]) &&
            !places[2].includes("placeholder") &&
            !toggled.sent &&
            toggled.leftToTheSwitch &&
            arrowed.at === "sure-guess" &&
            JSON.stringify(arrowed.chosen) === JSON.stringify(["sure-guess"]) &&
            typedOnRow.at === "maths-field" &&
            typedOnRow.field.length === places[2].length + 1 &&
            (session().live?.since ?? null) === before;
          if (!asDue) throw new Error(`${design} design: the keyboard's way through an answer with maths is not as it was: ${JSON.stringify(row)}`);

          key({ key: "Escape" }, maths());
          await wait(200);
          document.querySelector<HTMLButtonElement>(".session.in-front .attached .take-off")?.click();
          boxOf(boxIn(design))!.put("I don\u2019t know.");
          boxIn(design)!.focus();
          await wait(150);
          key({ key: "Enter" });
          await until("the typed words that decline", () => session().live?.learner === "I don\u2019t know.", 5000);
          const declined = { said: session().live?.said ?? null, signals: session().live?.signals ?? null };
          ways[`${design}: a decline, typed`] = declined;
          const asTyped = design === "card" ? declined.said === "answer" && declined.signals?.answer === true : declined.said === null && !declined.signals?.answer;
          if (!asTyped || declined.signals?.help) throw new Error(`${design} design: typed words were not sent as what they were typed in: ${JSON.stringify(declined)}`);
          await settled("the reply to the typed decline");
        }
      } finally {
        Object.assign(api, { openSession: openIt, send: sendIt, marks: marksIt });
      }
      actions.prefer({ answer: "card" });
      actions.run("close-session");
      await until("the card's session to close", () => actions.session() === null, 10_000);
    });

    section("what-the-window-saw", async () => {
      const sessions = [await keptLesson()];
      actions.prefer({ answer: "card" });
      actions.openSession(folder, sessions[0].session, sessions[0].title);
      await until("the session again, for what the window saw", () => document.querySelector(".session.in-front .now.lesson") !== null, 10_000);
      const at = (drive: string) => document.querySelector<HTMLElement>(`.session.in-front [data-drive="${drive}"]`);
      const key = (init: KeyboardEventInit, on: EventTarget | null = document.activeElement) => (on ?? document.body).dispatchEvent(new KeyboardEvent("keydown", { bubbles: true, cancelable: true, ...init }));
      const settled = async (what: string) => {
        await wait(150);
        await until(what, () => actions.session()?.probe().busy === false && at("stop") === null, 15_000);
        await wait(350);
      };
      const typeInto = async (drive: string, words: string) => {
        at(drive)!.focus();
        boxOf(at(drive))!.put(words);
        await wait(150);
        key({ key: "Enter" });
      };
      const sendFrom = async (drive: string, words: string) => {
        await typeInto(drive, words);
        await until(`"${words}" to be sent`, () => session().live?.learner === words, 5000);
        return session().live?.signals ?? null;
      };
      const memoryOn = () => at("from-memory")?.getAttribute("aria-checked") === "true";
      const seen: Record<string, unknown> = {};
      steps.whatTheWindowSaw = seen;
      const { tellStruck } = await import("./itemMarks");

      await actions.session()!.say("Both boxes.\n\n**Task.** What is 3 + 3?");
      await until("a task to queue an answer to", () => idle() && actions.session()?.probe().task?.includes("3 + 3") === true && at("answer") !== null, 15_000);
      await sendFrom("composer", "WAIT while both boxes queue");
      await typeInto("answer", "QUEUED CARD 6");
      await typeInto("composer", "QUEUED LINE why six?");
      await wait(200);
      const queuedNow = document.querySelectorAll(".session.in-front .line.lesson .queued").length;
      const lessonWords = async () => (await api.lessonPage(folder, sessions[0].session, null, 400)).turns.map((turn) => turn.learner);
      await untilSo("both queued messages kept in the lesson", async () => {
        const words = await lessonWords();
        return words.includes("QUEUED CARD 6") && words.includes("QUEUED LINE why six?");
      }, 30_000);
      await settled("the replies to both queued messages");
      const words = await lessonWords();
      const order = [words.indexOf("WAIT while both boxes queue"), words.indexOf("QUEUED CARD 6"), words.indexOf("QUEUED LINE why six?")];
      actions.run("close-session");
      await until("the session to close before it is opened again", () => actions.session() === null, 10_000);
      actions.openSession(folder, sessions[0].session, sessions[0].title);
      await until("the session opened again", () => document.querySelector(".session.in-front .now.lesson") !== null, 10_000);
      await wait(400);
      const drawn = Array.from(document.querySelectorAll(".session.in-front .you")).map((each) => each.textContent ?? "");
      const shownAgain = ["QUEUED CARD 6", "QUEUED LINE why six?"].map((words) => drawn.some((each) => each.startsWith(words)));
      seen.queued = { queuedNow, order, shownAgain };
      if (queuedNow !== 2 || !(order[0] >= 0 && order[0] < order[1] && order[1] < order[2]) || shownAgain.includes(false)) throw new Error(`card design: two messages queued in both boxes did not both reach the saved lesson, in order: ${JSON.stringify(seen.queued)}`);

      await actions.session()!.say("For the source.\n\n**Task.** What is on the first slide of [Week 1 slides, p. 1](Study/materials/Week%201%20slides.pdf#page=1)?");
      await until("a practice task that cites a source", () => idle() && actions.session()?.probe().task?.includes("first slide") === true && at("answer") !== null, 15_000);
      const asked = actions.session()!.probe().task!;
      seen.startsOff = !memoryOn();
      const onLine = await sendFrom("composer", "LINE ANSWER one");
      seen.onLine = onLine;
      if (memoryOn() || onLine?.source !== undefined || !onLine?.line || onLine.answer || onLine.confidence) throw new Error(`card design: words typed on the line under an untouched practice task did not say where they were typed, or claimed a source: ${JSON.stringify(seen)}`);
      await settled("the reply to the words on the line");

      const link = () => document.querySelector<HTMLElement>(".session.in-front article.turn .tutor a.source, .session.in-front [data-role='answer-card'] a.source");
      await until("the engine to say whether the task is a check", () => session().taskUntold !== true, 30_000);
      await until("the task's link to the slides", () => link() !== null, 5000);
      link()!.click();
      await until("the slides beside the lesson", () => document.querySelector(".session.in-front [data-role='side-panel'] .side-tab.here") !== null, 5000);
      await wait(300);
      at("from-memory")!.click();
      await until("From memory to be on", () => memoryOn(), 3000);
      const read = await sendFrom("answer", "CARD ANSWER after reading");
      seen.afterReading = read;
      if (read?.source !== "peeked" || !read.answer || read.line) throw new Error(`card design: an answer given after the slides were opened was not sent as looked at: ${JSON.stringify(read)}`);
      await settled("the reply to the answer after reading");

      tellStruck(folder, { session: sessions[0].session, marks: [], task: { task: asked } });
      await until("the task open again after Not an answer", () => idle() && actions.session()?.probe().task === asked && at("answer") !== null, 5000);
      seen.againOn = memoryOn();
      const again = await sendFrom("answer", "CARD ANSWER again");
      seen.again = again;
      if (again?.source !== "peeked") throw new Error(`card design: the answer given again after Not an answer forgot the slides were opened: ${JSON.stringify(again)}`);
      await settled("the reply to the answer given again");
      actions.session()!.event({ type: "open_task", task: null, posed: false, fallback: true });
      document.querySelector<HTMLElement>(".session.in-front [data-role='side-panel'] .side-tab.here .side-close")?.click();

      const lineSure = (which: string) => document.querySelector<HTMLElement>(`.session.in-front [data-line="chat"] [data-drive="sure-${which}"]`);
      const pickOnLine = async (words: string, letter: string) => {
        boxOf(at("composer"))!.put(words);
        at("composer")!.focus();
        await wait(150);
        key({ key: "Tab" });
        await wait(100);
        key({ key: letter });
        await wait(100);
        const picked = CONFIDENCE.find((each) => lineSure(each)?.getAttribute("aria-checked") === "true") ?? null;
        key({ key: "Enter" }, at("composer"));
        await until(`"${words}" to be sent`, () => session().live?.learner === words, 5000);
        return { picked, signals: session().live?.signals ?? null, said: session().live?.said ?? null };
      };
      await actions.session()!.say("Sure on the line.\n\n**Task.** What is 4 + 4?");
      await until("a task to answer on the line", () => idle() && actions.session()?.probe().task?.includes("4 + 4") === true && at("answer") !== null, 15_000);
      const unsure = await pickOnLine("LINE UNSURE 8", "u");
      seen.unsureOnLine = unsure;
      if (unsure.picked !== "unsure" || unsure.signals?.confidence !== "unsure" || !unsure.signals?.line || unsure.signals?.answer || unsure.said !== null)
        throw new Error(`card design: Unsure picked on the line with ⇥ U did not go with the answer: ${JSON.stringify(unsure)}`);
      await settled("the reply to the answer on the line");
      const keptUnsure = (await api.lessonPage(folder, sessions[0].session, null, 400)).turns.find((turn) => turn.learner === "LINE UNSURE 8")?.signals ?? null;
      seen.keptUnsure = keptUnsure;
      if (keptUnsure?.confidence !== "unsure" || !keptUnsure.line) throw new Error(`card design: the saved turn lost the sureness picked on the line: ${JSON.stringify(keptUnsure)}`);
      const guess = await pickOnLine("LINE GUESS why eight?", "g");
      await settled("the reply to the question with Guess");
      seen.guessOnLine = { ...guess, task: actions.session()?.probe().task ?? null, card: at("answer") !== null, clearedAfter: CONFIDENCE.every((each) => lineSure(each)?.getAttribute("aria-checked") !== "true") };
      if (guess.signals?.confidence !== "guess" || !actions.session()?.probe().task?.includes("4 + 4") || at("answer") === null)
        throw new Error(`card design: a question sent from the line with Guess closed the task or put the card away: ${JSON.stringify(seen.guessOnLine)}`);
      tellStruck(folder, { session: sessions[0].session, marks: [], task: { task: null } });
      await until("no task open", () => idle() && actions.session()?.probe().task == null && at("answer") === null, 5000);
      boxOf(at("composer"))!.put("NO TASK just talk");
      at("composer")!.focus();
      await wait(150);
      const noRow = document.querySelector(".session.in-front [data-line='chat'] [data-role='answer-row']") === null;
      key({ key: "Enter" }, at("composer"));
      await until(`"NO TASK just talk" to be sent`, () => session().live?.learner === "NO TASK just talk", 5000);
      seen.noTask = { noRow, signals: session().live?.signals ?? null };
      if (!noRow || session().live?.signals?.confidence || session().live?.signals?.line) throw new Error(`card design: with no task open the line showed or sent a sureness: ${JSON.stringify(seen.noTask)}`);
      await settled("the reply with no task open");

      actions.run("close-session");
      await until("that session to close", () => actions.session() === null, 10_000);
    });

    section("check-far-above", async () => {
      const FAR = "selftest-check-far-above";
      const FAR_TURNS = 40;
      const at = Date.now() - 2 * 3_600_000;
      const cited = "It is in [Week 1 slides, p. 1](Study/materials/Week%201%20slides.pdf#page=1).";
      const turnsFar: SavedTurn[] = Array.from({ length: FAR_TURNS }, (_, n) => ({
        session: FAR,
        ms: at + n * 60_000,
        learner: n === 0 ? "Ask me one." : n === FAR_TURNS - 1 ? "the answers to all three parts" : `Why, part ${n}?`,
        tutor: n === 0 ? "**Check.** Say what the standard error is, in words." : `${"Because of what came before, part by part.\n\n".repeat(12)}${cited}`,
        interrupted: false,
        noted: n === 0,
        ...(n === 0 ? { task: "Say what the standard error is, in words.", check: true } : {}),
        ...(n === FAR_TURNS - 1 ? { signals: { answer: true }, mark_ids: ["f1:task.d1", "f2:task.d2", "f3:task.d3"] } : {}),
      }));
      const farMarks = (struck: boolean): Mark[] => ["f1:task.d1", "f2:task.d2", "f3:task.d3"].map((id, n) => ({ id, at: minuteOf(at + (FAR_TURNS - 1) * 60_000), label: `task D${n + 1}`, mark: "right", help: "none", cold: true, paper: null, record: true, ...(struck ? { struck: true } : {}) }));
      const { lessonPage: pageIt, marks: marksIt, strike: strikeIt } = api;
      const { onStruck } = await import("./itemMarks");
      let told = 0;
      const stopTelling = onStruck(folder, () => (told += 1));
      const struck: string[] = [];
      let running = 0;
      let most = 0;
      api.lessonPage = (inFolder, session, before, limit) => (session === FAR ? Promise.resolve(pageOf(turnsFar, before, limit)) : pageIt.call(api, inFolder, session, before, limit));
      api.marks = () => Promise.resolve(farMarks(false));
      api.strike = async (_, session, answer, on) => {
        running += 1;
        most = Math.max(most, running);
        struck.push(`${answer} ${on}`);
        await wait(150);
        running -= 1;
        return { session, marks: farMarks(on), task: null };
      };
      try {
        actions.openSession(folder, FAR, "A check far above");
        await until("the lesson whose check is above what is drawn", () => document.querySelectorAll(".session.in-front .now > article.turn").length > 0 && actions.session()?.probe().task?.includes("standard error") === true, 10_000);
        await wait(400);
        const far = {
          drawn: document.querySelectorAll(".session.in-front .now > article.turn").length,
          open: document.querySelectorAll(".session.in-front .now > article.turn .tutor a.source").length,
          shut: document.querySelectorAll(".session.in-front .now > article.turn .tutor .source-shut").length,
        };
        steps.checkFarAbove = far;
        if (far.drawn >= FAR_TURNS || far.open !== 0 || far.shut === 0) throw new Error(`with a check from memory open, the lesson's links to its sources could be opened: ${JSON.stringify(far)}`);
        const act = () => document.querySelector<HTMLButtonElement>('.session.in-front article.turn [data-drive="not-answer"], .session.in-front article.turn .not-answer .mark-act');
        await until("the button that strikes an answer", () => act() !== null, 5000);
        const top = act()!.closest<HTMLElement>("article.turn")!.getBoundingClientRect().height;
        act()!.click();
        act()!.click();
        act()!.click();
        await until("the answer struck", () => struck.length >= 3 && running === 0, 5000);
        await wait(300);
        const turnNow = act()!.closest<HTMLElement>("article.turn")!;
        const strikes = { asked: [...struck], most, told, state: turnNow.querySelector(".not-answer-said")?.textContent ?? null, button: act()!.textContent, grew: Math.round(turnNow.getBoundingClientRect().height - top) };
        steps.struckOnce = strikes;
        if (struck.join() !== "f1 true,f2 true,f3 true" || most !== 1 || told !== 1) throw new Error(`striking an answer with three parts ran more than once, or told the window more than once: ${JSON.stringify(strikes)}`);
        if (strikes.state !== "Not counted as an answer" || strikes.button !== "Put it back" || strikes.grew !== 0) throw new Error(`a struck answer does not say what it is apart from what can be done: ${JSON.stringify(strikes)}`);
      } finally {
        stopTelling();
        Object.assign(api, { lessonPage: pageIt, marks: marksIt, strike: strikeIt });
      }
      actions.run("close-session");
      await until("that lesson to close", () => actions.session() === null, 10_000);
    });

    section("window-state", async () => {
      await wait(600);
      const left = (await api.windowState()) as { v?: number; tabs?: unknown[] } | null;
      steps.windowState = left ? { v: left.v, tabs: left.tabs?.length } : null;
      if (left?.v !== 1) throw new Error("how the window was left was not kept");
    });
    const asked = await api.source(ONLY_FILE, folder).then((found) => (found.text ?? "").split(/[\s,]+/).filter(Boolean), () => []);
    only = asked.length > 0 ? asked : null;
    const unknown = (only ?? []).filter((name) => !sections.some(([each]) => each === name));
    if (unknown.length > 0) throw new Error(`no section is named ${unknown.join(", ")}; the sections are ${sections.map(([name]) => name).join(", ")}`);
    for (const [name, body] of sections) {
      if (only && !only.includes(name)) continue;
      const from = performance.now();
      try {
        await body();
        took[name] = Math.round(performance.now() - from);
      } catch (problem) {
        throw only ? new Error(`${name}: ${problem instanceof Error ? problem.message : String(problem)}`) : problem;
      }
    }
  } catch (problem) {
    failure = String(problem);
  }
  const errors = [...window.__mgErrors];
  await api.selftestReport({ ok: failure === null && errors.length === 0, failure, errors, steps, took: { ...took, all: Math.round(performance.now() - began) }, waits: longWaits, ...(only ? { only } : {}) });
}
