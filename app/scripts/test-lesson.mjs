import assert from "node:assert/strict";
import { registerHooks } from "node:module";
import { build } from "vite";
import "./resolve-ts.mjs";

const drawnTasks = 'export const hasTask = (reply) => /\\*\\*task\\b/i.test(reply); export const poses = (reply, task) => reply.includes(task);';
registerHooks({
  resolve(name, context, next) {
    if (name === "./render" && context.parentURL?.endsWith("/openTask.ts")) return { url: `data:text/javascript,${encodeURIComponent(drawnTasks)}`, shortCircuit: true };
    return next(name, context);
  },
});
const { askInShort, askOf, parkedAsk, taskPlain } = await import("../src/taskLine.ts");
const { quotable } = await import("../src/selection.ts");
const { mathsKey, symbolOnto } = await import("../src/mathsKeys.ts");

const stored = new Map();
globalThis.localStorage = { getItem: (key) => stored.get(key) ?? null, setItem: (key, value) => stored.set(key, value) };
globalThis.window = { localStorage, setTimeout: () => 0, clearTimeout() {}, addEventListener() {} };
const { keptAmong, markedSince, marksSoFar, NO_DRAFT, together } = await import("../src/draft.ts");
const { disputeWords, emptySession, fromMemory, linksOpenBeside, lookedAt, reduce, sentWords, sourceOf, splitAttached, splitQuote, turnMemory, unanswered } = await import("../src/lesson.ts");
const { putOnLine, takeWords } = await import("../src/lineWords.ts");
const { firstRows, untriedGroups, untriedWords } = await import("../src/notTried.ts");
const { openTaskOf } = await import("../src/openTask.ts");
const { keepPlace, movePlace, placeKey, placeOf } = await import("../src/prefs.ts");
const { passDay, passDaySpoken, passWords } = await import("../src/words.ts");

const draft = (more = {}) => ({ ...NO_DRAFT, ...more });
const heard = (state, ...events) => events.reduce((now, event) => reduce(now, { type: "event", event }), state);
const send = (state, turn) => reduce(state, { type: "sent", turn });
const turnsOf = (state) => (state.live ? [...state.earlier, state.live] : state.earlier);
const ended = { type: "turn_ended", ok: true, interrupted: false, error: null };

{
  const typed = { text: "x = 2", files: [], quote: null, confidence: null, source: "closed" };
  const card = { ...typed, role: "answer", taskOpen: true };
  const chat = { ...typed, role: "chat", taskOpen: false, besideTask: true, expr: "x" };
  const line = { ...typed, role: "line", taskOpen: true, besideTask: true };
  const photo = ["Study/working.png"];
  const beside = { source: "closed", line: true };
  const cases = [
    [card, "x = 2", { answer: true, source: "closed" }],
    [{ ...card, text: "", files: photo, confidence: "sure", source: "peeked" }, "Photo of my working: Study/working.png", { answer: true, confidence: "sure", source: "peeked" }],
    [{ ...card, text: "Source: closed", confidence: "unsure", source: "open" }, "Source: closed", { answer: true, confidence: "unsure", source: "open" }],
    [{ ...card, text: "/help me" }, "/help me", { answer: true, source: "closed" }],
    [{ ...card, expr: "2" }, "x = 2", { answer: true, source: "closed", expr: "2" }],
    [{ ...card, text: "I'm lost", help: true, confidence: "sure" }, "I'm lost", { help: true, source: "closed" }],
    [chat, "x = 2", beside],
    [{ ...chat, confidence: "guess" }, "x = 2", { ...beside, confidence: "guess" }],
    [{ ...chat, confidence: "guess", source: null, besideTask: false }, "x = 2", {}],
    [{ ...chat, text: "my work", files: photo }, "my work\n\nA file for you to read: Study/working.png. It may be my working or material I’m learning from.", beside],
    [{ ...chat, text: "why?", quote: "the error" }, "> the error\n\nwhy?", beside],
    [{ ...chat, text: "/magnesium:papers" }, "/magnesium:papers", undefined],
    [{ ...line, confidence: "guess", expr: "2" }, "x = 2", { ...beside, confidence: "guess", expr: "2" }],
    [{ ...line, taskOpen: false, confidence: "guess" }, "x = 2", beside],
    [{ ...typed, role: "rest", taskOpen: false }, "x = 2", undefined],
  ];
  for (const [given, text, signals] of cases) assert.deepEqual(sentWords(given), signals ? { text, signals } : { text }, `${given.role}: ${text}`);
  assert.equal(disputeWords({ label: "variance" }), "I think this mark is wrong: variance.");
  assert.deepEqual(splitQuote(cases[10][1]), { quote: "the error", text: "why?" });
  assert.deepEqual(splitAttached(cases[9][1]), { text: "my work", files: photo, working: false });
  assert.deepEqual(splitAttached(cases[1][1]), { text: "", files: photo, working: true });
}

{
  const check = { text: "a check", check: true };
  const practice = { text: "a task" };
  const off = turnMemory(check, null, false);
  const read = lookedAt(practice, null);
  const sources = [
    [check, null, "closed"],
    [practice, null, null],
    [check, off, "open"],
    [check, turnMemory(check, off, true), "peeked"],
    [practice, turnMemory(practice, null, true), "closed"],
    [practice, read, "peeked"],
    [practice, turnMemory(practice, read, true), "peeked"],
    [{ ...check, text: "the next check" }, off, "closed"],
  ];
  for (const [task, kept, source] of sources) assert.equal(sourceOf(task, kept), source, `${task.text} ${JSON.stringify(kept)}`);
  assert.equal(fromMemory(check, null), true);
  assert.equal(lookedAt({ ...check, known: false }, null), null, "a look counts only against a task whose kind is known");
}

{
  const asks = heard(send(emptySession, { learner: "Go", ms: 1 }), { type: "turn_started" }, { type: "text_done", text: "**Task.** Find b." });
  const told = (task, more) => heard(asks, ended, { type: "open_task", task, posed: true, ...more });
  const openIn = (state) => openTaskOf(state, turnsOf(state));
  assert.deepEqual([openIn(asks).known, linksOpenBeside(asks, false)], [false, false], "until the record says, a task may be a check, so its links stay plain");
  const check = told("Find b.", { check: true });
  assert.deepEqual(openIn(check), { text: "Find b.", at: 0, check: true, known: true });
  assert.deepEqual([linksOpenBeside(check, true), linksOpenBeside(check, false)], [false, true]);
  assert.equal(openIn(told(null)), null, "a task the record has closed is not opened again from its words");

  const unrecorded = told(null, { fallback: true, posed: false });
  const answered = (turn) => openIn({ ...unrecorded, earlier: [{ ...unrecorded.live, posed: undefined }], live: { ms: 2, learner: "10", tutor: "", interrupted: false, ...turn } })?.at;
  const mark = { id: "7:0", mark: "right" };
  assert.equal(answered({}), 0, "words on the line close nothing until the tutor has marked them");
  assert.equal(answered({ said: "answer" }), undefined);
  assert.equal(answered({ marks: [mark] }), undefined);
  assert.equal(answered({ said: "answer", marks: [{ ...mark, struck: true }] }), 0, "a mark taken out opens the task again");
}

{
  const mark = (id, more = {}) => ({ id, label: id, mark: "wrong", record: true, ...more });
  const drawn = { ms: 1, learner: "x = 3", tutor: "Not quite.", interrupted: false, marks: [mark("a1:b"), mark("a2:c")] };
  const talking = send({ ...emptySession, earlier: [drawn] }, { learner: "look again", ms: 5 });
  const marked = (id, more, quiet) => heard(talking, { type: "marked", mark: mark(id, more), quiet });
  const corrected = marked("a1:b", { mark: "right", corrected: true });
  assert.deepEqual(corrected.earlier[0].marks.map((each) => each.mark), ["right", "wrong"], "a corrected mark replaces the one its own turn holds");
  assert.equal(corrected.live.marks, undefined);
  assert.deepEqual(marked("a0:z").live.marks.map((each) => each.id), ["a0:z"], "one no drawn turn holds shows under the message that asked");
  assert.equal(marked("a0:z", {}, true).live.marks, undefined, "a change that only follows from another answer is not a new mark");
  const struck = reduce(talking, { type: "struck", marks: [mark("a1:b", { struck: true }), mark("a2:c")], task: { task: "Find b." } });
  assert.deepEqual([struck.earlier[0].marks.map((each) => each.struck === true), struck.task], [[true, false], { task: "Find b." }]);
}

{
  const answer = draft({ text: "the mean is", field: "\\frac{1}{2}", files: ["a.png"], confidence: "unsure" });
  const joined = [
    [answer, NO_DRAFT, answer],
    [NO_DRAFT, answer, answer],
    [answer, draft({ text: "and then", files: ["a.png", "b.png"] }), draft({ text: "the mean is $\\frac{1}{2}$\nand then", files: ["a.png", "b.png"], confidence: "unsure" })],
    [draft({ text: "first" }), draft({ field: "x^2", confidence: "sure" }), draft({ text: "first", field: "x^2", confidence: "sure" })],
    [draft({ text: "why?", quote: "one" }), draft({ text: "and this?", quote: "two" }), draft({ text: "why?\n\n> two\n\nand this?", quote: "one" })],
    [draft({ text: "a", asTyped: true, files: ["a.png"] }), draft({ text: "b" }), draft({ text: "a\nb", asTyped: true, files: ["a.png"] })],
  ];
  for (const [older, newer, both] of joined) assert.deepEqual(together(older, newer), both, `${older.text} + ${newer.text}`);

  const at = Date.parse("2026-12-15T09:41:30");
  const sent = { role: "answer", learner: "x = 2", ms: at, draft: draft({ text: "x = 2" }), marks: ["a1:t"] };
  const kept = [["x = 2", -1], ["x = 2 ", 4000], ["why?", 4000]].map(([learner, later]) => keptAmong(sent, [{ learner, ms: at + later }]));
  assert.deepEqual(kept, [false, true, false], "a message is in the lesson only if its own words were kept after it was sent");
  const mark = (id, minute, record = true) => ({ id, at: `2026-12-15 09:${minute}`, record });
  assert.deepEqual(marksSoFar([mark("a0:t", 38), mark("a1:t", 41)], at), ["a1:t"]);
  const already = [mark("a1:t", 41), mark("a2:t", 41), mark("a2:t", 40), mark("a2:t", 42, false)].map((each) => markedSince(sent, [each]));
  assert.deepEqual(already, [false, true, false, false], "only a new mark of this answer keeps it from coming back");
  const outcomes = [[false, false, false], [false, false, true], [false, true, false], [true, false, false]].map(([ok, interrupted, words]) => unanswered({ ok, interrupted }, words));
  assert.deepEqual(outcomes, [true, false, false, false], "only a message nothing answered comes back");

  const first = placeKey("/a", null, "tab");
  const named = placeKey("/a", "s", "tab");
  keepPlace(first, { answer, sent });
  keepPlace(first, { fromFoot: 12 });
  movePlace(first, named);
  assert.deepEqual([placeOf(named).answer, placeOf(named).sent, placeOf(first).sent], [answer, sent, null], "what is typed and on its way goes with the session when it gets its name");

  const learnerIn = (state) => turnsOf(state).map((turn) => turn.learner);
  const said = send(heard(send(emptySession, { learner: "start", ms: 1 }), { type: "text_done", text: "Hello." }), { learner: "x = 2", ms: 2 });
  assert.deepEqual(learnerIn(reduce(said, { type: "unsent", ms: 2 })), ["start"], "a message that comes back leaves the page");
  assert.deepEqual(learnerIn(reduce(send(said, { learner: "why?", ms: 3 }), { type: "unsent", ms: 2 })), ["start", "why?"]);
}

{
  let line = "half an answer";
  const write = (next) => (line = next);
  putOnLine("k", "Set me a");
  takeWords("k", { text: () => line, write });
  assert.equal(line, "half an answer\nSet me a", "what he was typing stays, and words put before the line is on screen wait for it");
  putOnLine("k", "Set me b");
  assert.equal(line, "half an answer\nSet me b");

  assert.deepEqual(mathsKey({ key: "/" }, "x+1", { from: 0, to: 3 }, 0), { head: "(x+1)/", tail: "", pairs: 0 });
  assert.deepEqual(mathsKey({ key: "(" }, "2", { from: 1, to: 1 }, 0), { head: "2(", tail: ")", pairs: 1 });
  assert.equal(mathsKey({ key: "(" }, "cost $x", { from: 7, to: 7 }, 0), null, "nothing is closed inside maths typed by hand");
  assert.deepEqual(symbolOnto("so x", { from: 3, to: 4 }, "\\sqrt{|}"), { head: "so $\\sqrt{x", tail: "}$" });
}

{
  const problem = "## Problem 2: same shape\n\nTest $H_0$ against $H_1$.\n\n**(a)** Give the region.";
  const reply = `**(a) is right.** The rest follows.\n\n## Why\n\nThe errors cancel.\n\n---\n\n${problem}`;
  const code = "Run this:\n\n```\n**Task.** not this\n```\n\nWhat does it print?";
  const earlier = "Teaching that goes on.\n\n".repeat(10);
  assert.equal(askOf(reply), problem, "the question is the last headed part, with its lettered parts");
  assert.equal(askOf(code), code, "nothing inside code begins a question");
  assert.equal(askInShort(reply), "Problem 2: same shape");
  assert.equal(parkedAsk(`${earlier}**Task.** What is 7 + 7?`), "**Task.** What is 7 + 7?");
  assert.equal(parkedAsk(`${earlier}What is 7 + 7?`), null, "a whole reply is never parked on the line");
  assert.equal(taskPlain("**Quick check 2:** What is $V_{\\text{max}}$ in `a_b`, at $5 a go?"), "What is V_max in a_b, at $5 a go?");

  assert.equal(quotable(`${"x ".repeat(285)}$a + b + c + d + e + f + g + h + i + j + k + l$ ${"y ".repeat(40)}`).includes("$"), false, "a cut inside a formula stops before it");
}

{
  const today = new Date(2026, 10, 17, 12);
  const mark = (more = {}) => ({ id: "a:1", mark: "right", help: "none", cold: true, paper: null, needed: 2, ...more });
  const said = [
    [mark({ pass: 1, next_day: "2026-11-18" }), 1, "First of two days.", "The next check can count from tomorrow."],
    [mark({ pass: 2, settled: true, next_day: "2026-11-20" }), 2, null, "Settled. The next check can count from Fri 20 Nov."],
    [mark({ pass: 1, help: "hint" }), null, null, null],
    [mark({ mark: "wrong", pass: 1, error: "slip" }), null, null, "A slip, not a gap: it clears no days."],
    [mark({ mark: "wrong", error: "gap" }), null, null, null],
  ];
  for (const [given, day, spoken, words] of said) assert.deepEqual([passDay(given), passDaySpoken(given), passWords(given, today)], [day, spoken, words], JSON.stringify(given));

  const item = (id, more = {}) => ({ item: id, title: `Problem ${id}`, idea: null, section: { id: "s1", title: "Intervals" }, file: "Study/week-3.pdf", page: 4, coming_up: null, ...more });
  const found = { count: 3, planned: true, items: [item("a", { coming_up: { n: 2, title: "Again" } }), item("b", { file: "Study/extra.pdf", page: 9 }), item("c", { section: null, file: null, page: null })] };
  const groups = untriedGroups(found);
  assert.deepEqual(groups.map(({ title, rows }) => [title, rows.map((row) => [row.name, row.where, row.comingUp])]), [
    ["Intervals", [["Problem a", "Week 3, p. 4", "Again"], ["Problem b", "Extra, p. 9", null]]],
    ["Written for the plan", [["Problem c", null, null]]],
  ]);
  assert.deepEqual(firstRows(groups, 2).map((group) => group.rows.length), [2]);
  assert.equal(untriedWords(found), "3 problems you have never been asked. 1 comes up in the plan; 2 are in no block of it.");
}

if (process.platform !== "darwin") {
  console.log("lesson: ok, without the checks that draw in WebKit");
  process.exit(0);
}

const modules = ["render", "taskRule"].map((name) => `export * from "${new URL(`../src/${name}.ts`, import.meta.url).pathname}";`);
const asEntry = { name: "entry", resolveId: (id) => (id.endsWith("/task-page") ? id : null), load: (id) => (id.endsWith("/task-page") ? modules.join("\n") : null) };
const [{ output }] = await build({ configFile: false, logLevel: "error", build: { write: false, lib: { entry: "task-page", formats: ["iife"], name: "page" } }, plugins: [asEntry] });
const { webkit } = await import("playwright-core");
const browser = await webkit.launch();
const view = await browser.newPage();
await view.addScriptTag({ content: output[0].code });
const FOUND = [
  ["Good.\n\nIt cancels.\n\n**Task.** Expand $(x+4)(x+5)$.", "Expand $(x + 4)(x + 5)$.", ["Good.", "It cancels."], [2]],
  ["First.\n\nFind $V_{max}$ from the slope.\n\n## Why it helps\n\nIt reads off.", "Find $V_\\text{max}$ from the slope.", null, [1]],
  ["Take $x^2+5x+6$ apart.\n\n## Next\n\nRead on.", "5x+6", null, []],
];
const found = await view.evaluate((cases) => cases.map(([reply, task]) => {
  const root = document.createElement("div");
  root.innerHTML = page.renderMarkdown(reply);
  document.body.append(root);
  const blocks = [...root.querySelectorAll("p, h2")];
  page.drawTaskRule(root, task);
  const [top, height] = ["--task-top", "--task-height"].map((name) => parseFloat(root.style.getPropertyValue(name)));
  const middles = blocks.map((block) => block.getBoundingClientRect().top + block.offsetHeight / 2 - root.getBoundingClientRect().top);
  const ruled = middles.flatMap((middle, at) => (middle > top && middle < top + height ? [at] : []));
  const left = page.liftTask(root, task) ? blocks.filter((block) => !block.closest("[data-lifted]")).map((block) => block.textContent) : null;
  return [left, ruled];
}), FOUND);
assert.deepEqual(found, FOUND.map(([, , left, ruled]) => [left, ruled]), "only the question goes to the card, and the rule stands beside it");
await browser.close();
console.log("lesson: ok");
