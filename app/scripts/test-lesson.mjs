import assert from "node:assert/strict";
import "./resolve-ts.mjs";

const { askInShort, askOf } = await import("../src/ask.ts");
const { quotable } = await import("../src/selection.ts");
const { inSpan } = await import("../src/maths.ts");

const stored = new Map();
globalThis.localStorage = { getItem: (key) => stored.get(key) ?? null, setItem: (key, value) => stored.set(key, value) };
globalThis.window = { localStorage, setTimeout: () => 0, clearTimeout() {}, addEventListener() {} };
const { keptAmong, markedSince, marksSoFar, NO_DRAFT, together } = await import("../src/draft.ts");
const { emptySession, fromMemory, linksOpenBeside, lookedAt, reduce, sentWords, sourceOf, splitAttached, splitQuote, heardSince, openTask, turnMemory, turnsOf } = await import("../src/lesson.ts");
const { untriedGroups } = await import("../src/notTried.ts");
const { keepPlace, movePlace, placeKey, placeOf } = await import("../src/prefs.ts");
const { passDay, passDaySpoken, passWords } = await import("../src/words.ts");

const draft = (more = {}) => ({ ...NO_DRAFT, ...more });
const heard = (state, ...events) => events.reduce((now, event) => reduce(now, { type: "event", event }), state);
const send = (state, turn) => reduce(state, { type: "sent", turn });
const ended = { type: "turn_ended", ok: true, interrupted: false, error: null };

{
  const photo = ["Study/working.png"];
  const beside = { source: "closed", line: true };
  const cases = [
    ["answer", { text: "x = 2" }, "closed", true, "x = 2", { answer: true, source: "closed" }],
    ["answer", { files: photo }, "peeked", true, "Photo of my working: Study/working.png", { answer: true, source: "peeked" }],
    ["answer", { text: "6/2" }, null, true, "$\\frac{6}{2}$", { answer: true }],
    ["answer", { text: "6/2", asTyped: true }, null, true, "6/2", { answer: true }],
    ["answer", { text: "/help me" }, "closed", true, "/help me", { answer: true, source: "closed" }],
    ["chat", { text: "x = 2" }, "closed", true, "x = 2", beside],
    ["chat", { text: "x = 2" }, null, false, "x = 2", {}],
    ["chat", { text: "my work", files: photo }, "closed", true, "my work\n\nA file for you to read: Study/working.png. It may be my working or material I’m learning from.", beside],
    ["chat", { text: "why?", quote: "the error" }, "closed", true, "> the error\n\nwhy?", beside],
    ["chat", { text: "/magnesium:papers" }, "closed", true, "/magnesium:papers", undefined],
    ["rest", { text: "week 3/4" }, "closed", false, "week 3/4", undefined],
  ];
  for (const [role, given, source, besideTask, text, signals] of cases) assert.deepEqual(sentWords(role, draft(given), source, besideTask), signals ? { text, signals } : { text }, `${role}: ${text}`);
  assert.deepEqual(splitQuote(cases[8][4]), { quote: "the error", text: "why?" });
  assert.deepEqual(splitAttached(cases[7][4]), { text: "my work", files: photo, working: false });
  assert.deepEqual(splitAttached(cases[1][4]), { text: "", files: photo, working: true });
}

{
  const answered = heard(send(emptySession, { learner: "x = 2", ms: 1 }), { type: "turn_started" }, { type: "text_done", text: "Right." }, ended);
  const unasked = heard(answered, { type: "turn_started" }, { type: "text_done", text: "The plan is ready." }, ended);
  assert.deepEqual(turnsOf(unasked).map(({ learner, tutor }) => [learner, tutor]), [["x = 2", "Right."], ["", "The plan is ready."]], "a reply nobody asked for is a turn of its own, as it is in the record");
}

{
  const kept = { ms: 1, learner: "x = 2", tutor: "Right.", interrupted: false };
  const marks = [{ id: "e1:slope", mark: "right" }];
  const opened = reduce(reduce(emptySession, { type: "shown", turns: [kept], task: null }), { type: "reopened" });
  const later = reduce(send(opened, { ms: 2, learner: "next" }), { type: "marks", turns: [{ ...kept, marks }] });
  assert.deepEqual(turnsOf(later).map((turn) => turn.marks), [marks, undefined], "marks read after the learner has already sent still reach their turns");
}

{
  const check = { text: "a check", check: true };
  const practice = { text: "a task", check: false };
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
}

{
  const asks = heard(send(emptySession, { learner: "Go", ms: 1 }), { type: "turn_started" }, { type: "text_done", text: "**Task.** Find b." });
  const told = (task, more) => heard(asks, ended, { type: "open_task", task, posed: true, ...more });
  assert.deepEqual([openTask(asks), linksOpenBeside(asks, false)], [null, false], "until the record says, a task may be a check, so its links stay plain");
  const check = told("Find b.", { check: true });
  assert.deepEqual([openTask(check), check.live.posed], [{ text: "Find b.", check: true }, "Find b."]);
  assert.deepEqual([linksOpenBeside(check, true), linksOpenBeside(check, false)], [false, true]);
  assert.equal(openTask(told(null, { posed: false })), null, "a task the record has closed is not opened again from its words");
  assert.deepEqual([heardSince(send(asks, { learner: "x", ms: 9 }), 9), heardSince(asks, 1)], [false, true], "only a message nothing answered comes back");
}

{
  const mark = (id, more = {}) => ({ id, label: id, mark: "wrong", ...more });
  const drawn = { ms: 1, learner: "x = 3", tutor: "Not quite.", interrupted: false, marks: [mark("a1:b"), mark("a2:c")] };
  const sent = send({ ...emptySession, earlier: [drawn] }, { learner: "look again", ms: 5 });
  const talking = heard(sent, { type: "turn_started" });
  const marked = (id, more, quiet) => heard(talking, { type: "marked", mark: mark(id, more), quiet });
  const corrected = marked("a1:b", { mark: "right", corrected: true });
  assert.deepEqual(corrected.earlier[0].marks.map((each) => each.mark), ["right", "wrong"], "a corrected mark replaces the one its own turn holds");
  assert.equal(corrected.live.marks, undefined);
  assert.deepEqual(marked("a0:z").live.marks.map((each) => each.id), ["a0:z"], "one no drawn turn holds shows under the message that asked");
  const late = heard(sent, { type: "marked", mark: mark("a3:d") });
  assert.deepEqual([late.earlier[0].marks.length, late.live.marks], [3, undefined], "one that comes before the tutor has begun on a message belongs to the turn before");
  assert.deepEqual(heard(talking, { type: "unmarked", id: "a1:b" }).earlier[0].marks.map((each) => each.id), ["a2:c"], "a mark that was no answer leaves its turn");
  assert.equal(marked("a0:z", {}, true).live.marks, undefined, "a change that only follows from another answer is not a new mark");

}

{
  const answer = draft({ text: "the mean is", files: ["a.png"] });
  const joined = [
    [answer, NO_DRAFT, answer],
    [NO_DRAFT, answer, answer],
    [answer, draft({ text: "and then", files: ["a.png", "b.png"] }), draft({ text: "the mean is\nand then", files: ["a.png", "b.png"] })],
    [draft({ text: "why?", quote: "one" }), draft({ text: "and this?", quote: "two" }), draft({ text: "why?\n\n> two\n\nand this?", quote: "one" })],
    [draft({ text: "a", asTyped: true, files: ["a.png"] }), draft({ text: "b" }), draft({ text: "a\nb", asTyped: true, files: ["a.png"] })],
  ];
  for (const [older, newer, both] of joined) assert.deepEqual(together(older, newer), both, `${older.text} + ${newer.text}`);

  const at = Date.parse("2026-12-15T09:41:30");
  const sent = { role: "answer", learner: "x = 2", ms: at, draft: draft({ text: "x = 2" }), marks: ["a1:t"] };
  const kept = [["x = 2", -1], ["x = 2 ", 4000], ["why?", 4000]].map(([learner, later]) => keptAmong(sent, [{ learner, ms: at + later }]));
  assert.deepEqual(kept, [false, true, false], "a message is in the lesson only if its own words were kept after it was sent");
  const mark = (id, minute) => ({ id, at: `2026-12-15 09:${minute}` });
  assert.deepEqual(marksSoFar([mark("a0:t", 38), mark("a1:t", 41)], at), ["a1:t"]);
  const already = [mark("a1:t", 41), mark("a2:t", 41), mark("a2:t", 40)].map((each) => markedSince(sent, [each]));
  assert.deepEqual(already, [false, true, false], "only a new mark of this answer keeps it from coming back");
  const first = placeKey("/a", null, "tab");
  const named = placeKey("/a", "s", "tab");
  keepPlace(first, { answer: { ...answer, task: "t" }, sent });
  keepPlace(first, { fromFoot: 12 });
  movePlace(first, named);
  assert.deepEqual([placeOf(named).answer, placeOf(named).sent, placeOf(first).sent], [{ ...answer, task: "t" }, sent, null], "what is typed and on its way goes with the session when it gets its name");

  const learnerIn = (state) => turnsOf(state).map((turn) => turn.learner);
  const said = send(heard(send(emptySession, { learner: "start", ms: 1 }), { type: "text_done", text: "Hello." }), { learner: "x = 2", ms: 2 });
  assert.deepEqual(learnerIn(reduce(said, { type: "unsent", ms: 2 })), ["start"], "a message that comes back leaves the page");
  assert.deepEqual(learnerIn(reduce(send(said, { learner: "why?", ms: 3 }), { type: "unsent", ms: 2 })), ["start", "why?"]);
}

{
  for (const before of ["it costs $5\nso f", "use `x` then ", "$a$$b$\nso f", "$a$$b$ so f", "it costs $$ a lot\nso f", "$$x$$\nso f"]) assert.equal(inSpan(before), false, before);
  for (const before of ["cost $x", "$$", "$$x", "$$\nx", "so $$x"]) assert.equal(inSpan(before), true, `inside maths typed by hand: ${before}`);
}

{
  const problem = "## Problem 2: same shape\n\nTest $H_0$ against $H_1$.\n\n**(a)** Give the region.";
  const reply = `**(a) is right.** The rest follows.\n\n## Why\n\nThe errors cancel.\n\n---\n\n${problem}`;
  const code = "Run this:\n\n```\n**Task.** not this\n```\n\nWhat does it print?";
  assert.equal(askOf(reply), problem, "the question is the last headed part, with its lettered parts");
  assert.equal(askOf(code), code, "nothing inside code begins a question");
  assert.equal(askInShort(reply), "Problem 2: same shape");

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

  const item = (id, more = {}) => ({ item: id, title: `Problem ${id}`, idea: null, section: { id: "s1", title: "Intervals" }, file: "Study/week-3.pdf", page: 4, coming_up: null, solution_given: false, ...more });
  const groups = untriedGroups([item("a", { coming_up: { n: 2, title: "Again" } }), item("b", { file: "Study/extra.pdf", page: 9 }), item("c", { section: null, file: null, page: null })]);
  assert.deepEqual(groups.map(({ title, rows }) => [title, rows.map((row) => [row.name, row.where, row.coming_up?.title ?? null])]), [
    ["Intervals", [["Problem a", "Week 3, p. 4", "Again"], ["Problem b", "Extra, p. 9", null]]],
    ["Written for the plan", [["Problem c", null, null]]],
  ]);
}

console.log("lesson: ok");
