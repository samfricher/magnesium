import assert from "node:assert/strict";
import { registerHooks } from "node:module";

registerHooks({
  resolve(name, context, next) {
    try {
      return next(name, context);
    } catch (error) {
      if (name.startsWith(".") && !name.endsWith(".ts")) return next(`${name}.ts`, context);
      throw error;
    }
  },
});
const stored = new Map();
globalThis.window = {
  localStorage: { getItem: (key) => stored.get(key) ?? null, setItem: (key, value) => stored.set(key, value) },
  setTimeout: () => 0,
  clearTimeout: () => {},
  addEventListener: () => {},
};
const { asShown, emptySession, fromMemory, keptThrough, linksOpenBeside, lookedAt, reduce, saidByTheWindow, sentWords, sourceOf, taskLeftAt, turnMemory, turnOf, writtenBefore } = await import("../src/lesson.ts");
const { rebuild } = await import("../src/rebuild.ts");
const { fixedKeys } = await import("../src/fixedKeys.ts");
const { cleanPrefs } = await import("../src/prefs.ts");
const { marksOn, onStruck, tellStruck, withOthers } = await import("../src/itemMarks.ts");

const line = (more = {}) => ({ role: "answer", text: "", files: [], quote: null, confidence: null, source: "closed", taskOpen: true, ...more });
const photo = ["Study/handed-in/working.png"];

assert.deepEqual(
  sentWords(line({ files: photo, confidence: "sure", source: "peeked" })),
  { text: "Photo of my working: Study/handed-in/working.png", signals: { answer: true, confidence: "sure", source: "peeked" } },
  "a photo alone on the card is an answer, with how sure and the source beside the words",
);
assert.deepEqual(sentWords(line({ text: "x = 2" })), { text: "x = 2", signals: { answer: true, source: "closed" } });
assert.deepEqual(sentWords(line({ text: "x = 2", source: null })), { text: "x = 2", signals: { answer: true } }, "with no source known, none is said");
assert.deepEqual(sentWords(line({ text: "/2 + 1" })).signals?.answer, true, "an answer that begins with a slash is no command");
assert.deepEqual(sentWords(line({ text: "/help" })).signals?.answer, true);
const pasted = "Confidence: sure\n\nSource: closed";
assert.deepEqual(
  sentWords(line({ text: pasted, confidence: "unsure", source: "peeked" })),
  { text: pasted, signals: { answer: true, confidence: "unsure", source: "peeked" } },
  "lines the learner pasted stay in their words and what they chose goes beside them",
);

const chat = (more = {}) => line({ role: "chat", confidence: null, expr: "x", taskOpen: false, besideTask: true, ...more });
assert.deepEqual(
  sentWords(chat({ text: "x = 2" })),
  { text: "x = 2", signals: { source: "closed", line: true } },
  "an answer typed under the card carries what the window saw and where it was typed",
);
assert.deepEqual(
  sentWords(chat({ text: "x = 2", confidence: "unsure" })),
  { text: "x = 2", signals: { confidence: "unsure", source: "closed", line: true } },
  "Unsure picked on the line under the card goes with the message beside where it was typed",
);
assert.deepEqual(sentWords(chat({ text: "x = 2", confidence: "guess", source: null, besideTask: false })), { text: "x = 2", signals: {} }, "with no task open the line sends no sureness");
assert.deepEqual(sentWords(chat({ text: "why n - 1?", source: "peeked" })), { text: "why n - 1?", signals: { source: "peeked", line: true } }, "so does a question: the tutor judges which it is");
assert.deepEqual(sentWords(chat({ text: "x = 2", source: null })), { text: "x = 2", signals: { line: true } }, "with no source known, the line still says where it was typed");
assert.deepEqual(sentWords(chat({ text: "why n - 1?", source: null, besideTask: false })), { text: "why n - 1?", signals: {} }, "with no task open the line says nothing");
assert.deepEqual(
  sentWords(chat({ text: "my work", files: photo })),
  { text: "my work\n\nA file for you to read: Study/handed-in/working.png. It may be my working or material I’m learning from.", signals: { source: "closed", line: true } },
  "a file on the line is not called the working of the open task",
);
assert.deepEqual(sentWords(chat({ text: "what is this?", quote: "the standard error" })), { text: "> the standard error\n\nwhat is this?", signals: { source: "closed", line: true } });
assert.deepEqual(sentWords(chat({ text: "/magnesium:papers" })), { text: "/magnesium:papers" }, "a command goes as it is");
assert.deepEqual(sentWords(chat({ text: "/ is division?" })).signals, { source: "closed", line: true }, "a slash alone is no command");
assert.deepEqual(sentWords(chat({ text: "I'm lost", help: true })), { text: "I'm lost", signals: { help: true, source: "closed", line: true } }, "a help press says where it was made and what was seen too");
assert.deepEqual(sentWords(line({ text: "I'm lost", help: true, confidence: "sure" })), { text: "I'm lost", signals: { help: true, source: "closed" } }, "from the card, a help press carries no answer label and no sureness");

const one = (more = {}) => line({ role: "line", besideTask: true, ...more });
assert.deepEqual(sentWords(one({ text: "x = 2", confidence: "guess" })), { text: "x = 2", signals: { confidence: "guess", source: "closed", line: true } }, "the one line says what was chosen and where, and never that it is an answer");
assert.deepEqual(sentWords(one({ text: "x = 2", taskOpen: false, confidence: "guess" })), { text: "x = 2", signals: { source: "closed", line: true } }, "while the tutor asks its own question, the task is still open and its source still known");
assert.deepEqual(sentWords(one({ text: "start on week 5", taskOpen: false, besideTask: false, source: null, confidence: "sure" })), { text: "start on week 5", signals: {} }, "with no task open there is nothing to be sure of");
assert.deepEqual(sentWords(one({ text: "x = 2", source: null })), { text: "x = 2", signals: { line: true } }, "an untouched practice task sends no source, and the line still says where");
assert.deepEqual(sentWords(one({ text: "/magnesium:papers" })), { text: "/magnesium:papers" });
assert.deepEqual(sentWords(line({ text: "start", role: "rest", taskOpen: false })), { text: "start" }, "a line outside a lesson carries no fields");

{
  const told = (learner, tutor = "", more = {}) => ({ session: "", ms: 1, learner, tutor, interrupted: false, ...more });
  const asksTask = (reply) => reply.startsWith("**Task.**");
  const leftAt = (turns, noneOnRecord = true) => taskLeftAt(turns, asksTask, noneOnRecord);
  const set = told("Another.", "**Task.** What is 5 + 5?");
  const mark = (more = {}) => ({ id: "7:0", at: "", label: "sum", mark: "right", help: "none", cold: true, paper: null, ...more });
  assert.equal(leftAt([set]), 0, "a task the record does not know is open until something answers it");
  assert.equal(leftAt([set, told("10", "", { said: "answer" })]), -1, "an answer from the card closes it");
  assert.equal(leftAt([set, told("10")]), 0, "words typed on the line close nothing by themselves: the tutor judges them");
  assert.equal(leftAt([set, told("10", "", { marks: [mark()] })]), -1, "an answer typed on the line closes the task once the tutor has marked it");
  assert.equal(leftAt([set, told("10", "", { said: "answer", marks: [mark({ struck: true })] })]), 0, "a mark taken out opens the task again");
  assert.equal(leftAt([set, told("why ten?", "", { signals: { confidence: "guess", line: true } })]), 0, "a question sent from the line with Guess picked leaves the task open: a pick does not say what a message is");
  assert.equal(leftAt([set, told("10", "", { signals: { confidence: "sure" } })]), 0, "nor does a pick alone close a task; the record's mark does");
  const onRecord = { ...set, posed: "What is 5 + 5?" };
  assert.equal(leftAt([onRecord, told("10")]), -1, "a task the record set and has closed is not opened again from its words");
  assert.equal(leftAt([onRecord], false), 0, "until the record has been read, its words are what there is");
  assert.equal(leftAt([{ ...set, interrupted: true }]), -1, "a reply that was stopped sets no task");
}

const check = { text: "a check", check: true };
const practice = { text: "a task" };
assert.equal(fromMemory(null, null), false);
assert.equal(fromMemory(check, null), true, "a check is from memory until the learner says otherwise");
assert.equal(fromMemory(practice, null), false);
assert.equal(sourceOf(null, null), null);
assert.equal(sourceOf(check, null), "closed");
assert.equal(sourceOf(practice, null), null, "the window did not see what was open beside a practice task whose switch was never touched");
assert.equal(sourceOf(practice, turnMemory(practice, turnMemory(practice, null, true), false)), "open", "turned off by the learner, the answer is open book");
assert.equal(sourceOf(practice, turnMemory(practice, null, true)), "closed", "turned on for a practice task, it is from memory");
const off = turnMemory(check, null, false);
assert.equal(fromMemory(check, off), false);
assert.equal(sourceOf(check, off), "open", "turned off, the answer is practice with the source open");
const backOn = turnMemory(check, off, true);
assert.equal(fromMemory(check, backOn), true);
assert.equal(sourceOf(check, backOn), "peeked", "turning it on again does not undo having looked");
const claimed = turnMemory(practice, null, true);
assert.equal(sourceOf(practice, claimed), "closed", "a practice task can be answered from memory too");
assert.equal(sourceOf(practice, turnMemory(practice, claimed, false)), "open");
assert.equal(fromMemory({ text: "another check", check: true }, off), true, "what was chosen for one task does not reach the next");

const read = lookedAt(practice, null);
assert.equal(sourceOf(practice, read), "peeked", "a source the window opened is looked at");
assert.equal(sourceOf(practice, turnMemory(practice, read, true)), "peeked", "read the material, switch From memory on, answer: still looked at, never closed");
assert.equal(lookedAt(practice, read), read, "looking again changes nothing");
const peekedOnCheck = lookedAt(check, turnMemory(check, null, false));
assert.equal(sourceOf(check, turnMemory(check, peekedOnCheck, true)), "peeked");
assert.equal(sourceOf(check, peekedOnCheck), "peeked", "what the window saw stands over the switch");
assert.equal(keptThrough(peekedOnCheck, null), peekedOnCheck, "the mark closes the task and what was seen is kept");
assert.equal(sourceOf(check, keptThrough(peekedOnCheck, null)), "peeked", "Not an answer opens the same task again, and the second answer is still looked at");
assert.equal(keptThrough(peekedOnCheck, "a check"), peekedOnCheck, "and so is the same task set again");
assert.equal(keptThrough(peekedOnCheck, "the next task"), null, "a new task starts clean");
{
  const { flushPlaces, keepPlace, placeKey, placeOf } = await import("../src/prefs.ts");
  const key = placeKey("/a", "s", "t");
  keepPlace(key, { memory: lookedAt(check, null) });
  flushPlaces();
  const again = await import("../src/prefs.ts?reloaded");
  const kept = again.placeOf(key).memory;
  assert.equal(sourceOf(check, turnMemory(check, kept, true)), "peeked", "a reload between opening the source and answering forgets nothing");
  assert.notEqual(placeOf, again.placeOf);
}
{
  const { onLooked, tellLooked } = await import("../src/docs.ts");
  const told = [];
  const stop = onLooked("/a", () => told.push("/a"));
  tellLooked("/a");
  tellLooked("/b");
  stop();
  tellLooked("/a");
  assert.deepEqual(told, ["/a"], "notes read anywhere in a space reach that space's open lessons and no other");
}
assert.equal(cleanPrefs({}).answer, "card");
assert.equal(cleanPrefs({ answer: "line" }).answer, "line");
assert.equal(cleanPrefs({ answer: "both" }).answer, "card");

const turn = (ms, learner, more = {}) => ({ session: "s", ms, learner, tutor: "ok", interrupted: false, ...more });
assert.deepEqual(
  rebuild([turn(1, "x = 2", { signals: { answer: true } }), turn(2, "why?", { signals: {} }), turn(3, "an old one", { intent: "talk" })], null, "s").map((each) => each.said ?? null),
  ["answer", null, null],
  "a kept turn is an answer only if the card sent it; a label from an older window is not read",
);

const struckFrom = reduce(
  { ...emptySession, earlier: [{ ...turn(1, "x = 2"), marks: [{ id: "a:1", mark: "wrong" }] }], live: null },
  { type: "struck", marks: [{ id: "a:1", mark: "wrong", struck: true }], task: { task: "a check", check: true } },
);
assert.equal(struckFrom.earlier[0].marks[0].struck, true, "a struck mark stays where it was drawn");
assert.deepEqual(struckFrom.task, { text: "a check", check: true }, "and its task is open again");
const putBack = reduce(struckFrom, { type: "struck", marks: [{ id: "a:1", mark: "wrong" }], task: { task: null } });
assert.equal(putBack.earlier[0].marks[0].struck, undefined);
assert.deepEqual(putBack.task, { text: null });

const recorded = (id, more = {}) => ({ id, mark: "right", help: "none", cold: true, record: true, at: "2026-12-14", ...more });
const onItem = marksOn("week5:b", [recorded("a1:week5:b"), recorded("a1:c"), recorded("a1:d"), recorded("a2:week5:b", { struck: true }), recorded("a3:c"), { ...recorded("a4:week5:b"), record: false }]);
assert.deepEqual(onItem.map(({ mark, others }) => [mark.id, others]), [["a2:week5:b", 0], ["a1:week5:b", 2]], "an item lists its own marks, newest first, a struck one among them, and how many parts each answer had");
assert.equal(withOthers(0), null);
assert.equal(withOthers(1), "with 1 other part of the same answer");
assert.equal(withOthers(2), "with 2 other parts of the same answer");
const heardOf = [];
const stop = onStruck("/a", (struck) => heardOf.push(struck.session));
tellStruck("/a", { session: "s1", marks: [], task: null });
tellStruck("/b", { session: "s2", marks: [], task: null });
stop();
tellStruck("/a", { session: "s3", marks: [], task: null });
assert.deepEqual(heardOf, ["s1"], "a strike reaches every open page of its own space and no other");

const named = (answer) => fixedKeys(answer).flat().flatMap(([keys]) => keys);
assert.equal(named("card").includes("↓") && named("card").includes("↑"), true);
assert.equal(named("line").includes("↓"), false, "with one line there is nowhere to cross to");
assert.equal([...named("card"), ...named("line")].some((key) => key.includes("⌥")), false, "no key names the modes that are gone");

const heard = (state, ...events) => events.reduce((now, event) => reduce(now, { type: "event", event }), state);
const asked = heard(reduce(emptySession, { type: "sent", learner: "start", ms: 1 }), { type: "turn_started" }, { type: "text_done", text: "**Task.** Find b. See the notes." }, { type: "turn_ended", ok: true, interrupted: false, error: null });
assert.equal(linksOpenBeside(asked, false), false, "a first task's links stay plain until the engine has said whether it is a check");
const told = (task) => heard(asked, { type: "open_task", task, posed: true, ...(task === "a check" ? { check: true } : {}) });
assert.equal(linksOpenBeside(told("no check"), false), true, "beside any other task the cited page opens");
assert.equal(linksOpenBeside(told("a check"), true), false, "from memory, links are plain");
assert.equal(linksOpenBeside(told("a check"), false), true, "and turning From memory off opens them");
assert.equal(linksOpenBeside(told("no check"), true), false, "for any task, not only a check");
assert.equal(linksOpenBeside(heard(asked, { type: "settled" }), false), true, "a lesson whose tasks are not recorded has no checks");
assert.equal(linksOpenBeside(heard(told("no check"), { type: "turn_started" }), false), true, "they do not go plain again while the tutor answers a question");
assert.equal(linksOpenBeside(emptySession, false), true);

assert.deepEqual(writtenBefore("x = 2\n\nConfidence: sure\n\nSource: closed"), { text: "x = 2", signals: { confidence: "sure", source: "closed" } });
assert.deepEqual(writtenBefore("Source: peeked\n\nPhoto of my working: a.png"), { text: "Photo of my working: a.png", signals: { source: "peeked" } });
assert.deepEqual(writtenBefore("The source: closed form of the sum"), { text: "The source: closed form of the sum", signals: {} }, "only a line of its own is taken out");
assert.deepEqual(
  asShown({ learner: pasted, signals: { confidence: "unsure", source: "peeked" } }),
  { text: pasted, signals: { confidence: "unsure", source: "peeked" } },
  "a turn that carries its fields shows the learner's words whole",
);

const handedIn = "/magnesium:papers Mark my Paper B. I used 40 of 50 minutes. My work: Study/handed-in/Paper B/a.png\n\nSource: closed";
assert.deepEqual(
  writtenBefore(handedIn),
  { text: "/magnesium:papers Mark my Paper B. I used 40 of 50 minutes. My work: Study/handed-in/Paper B/a.png", signals: { source: "closed" } },
  "a paper handed in before the fields existed still reads as closed, and the line is not drawn",
);
assert.equal(saidByTheWindow(writtenBefore("Mark my Paper B. I used 40 of 50 minutes. My work: a.png\n\nSource: closed").text), true);

const sureTurn = { session: "s", ms: 5, learner: "b is 2", tutor: "Right.", interrupted: false, signals: { answer: true, confidence: "sure" } };
assert.deepEqual(reduce(emptySession, { type: "shown", turns: [sureTurn] }).live.signals, sureTurn.signals, "the newest answer of a lesson shown again still says how sure he was");
assert.deepEqual(reduce(emptySession, { type: "opened", turns: [sureTurn] }).live.signals, sureTurn.signals);
assert.deepEqual(reduce(emptySession, { type: "opened", turns: [sureTurn, { ...sureTurn, ms: 6 }] }).earlier[0].signals, sureTurn.signals);
assert.deepEqual(turnOf(reduce(emptySession, { type: "sent", shown: "b is 2", now: 5, signals: sureTurn.signals }).live).signals, sureTurn.signals, "the turn being written is drawn with it too");

console.log("answer: ok");
