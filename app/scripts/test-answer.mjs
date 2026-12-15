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
const { asShown, canSaySure, emptySession, linksOpenBeside, mayGoUnmarked, reduce, saidByTheWindow, sentWords, sourceOf, writtenBefore } = await import("../src/lesson.ts");

const line = (more = {}) => ({ text: "", files: [], quote: null, confidence: null, source: "closed", place: "lesson", taskOpen: true, talk: false, ...more });
const photo = ["Study/handed-in/working.png"];

assert.equal(canSaySure(line({ files: photo })), true, "a photo with no typed text is an answer, so it can say how sure");
assert.equal(canSaySure(line({ text: "x = 2" })), true);
assert.equal(canSaySure(line()), false, "an empty line has nothing to be sure of");
assert.equal(canSaySure(line({ files: photo, taskOpen: false })), false);
assert.equal(canSaySure(line({ text: "it is the spread", quote: "a passage" })), true, "an answer may quote a passage");

const unseen = (more = {}) => line({ taskUnseen: false, ...more });
assert.equal(mayGoUnmarked(unseen({ files: photo })), true, "a photo alone can go without a mark, as ⌥↩ sends it");
assert.equal(mayGoUnmarked(unseen({ text: "why?" })), true);
assert.equal(mayGoUnmarked(unseen({ text: "why?", taskOpen: false, taskUnseen: true })), true, "the window may not have seen the task yet");
assert.equal(mayGoUnmarked(unseen()), false);
assert.equal(mayGoUnmarked(unseen({ files: photo, taskOpen: false })), false, "with no task open there is no mark to go without");

assert.deepEqual(
  sentWords(line({ files: photo, confidence: "sure", source: "peeked" })),
  { text: "Photo of my working: Study/handed-in/working.png", intent: "answer", signals: { confidence: "sure", source: "peeked" } },
  "a photo alone carries the sureness and the peek, beside the words",
);
assert.deepEqual(sentWords(line({ text: "x = 2" })), { text: "x = 2", intent: "answer", signals: { source: "closed" } }, "an answer to a check says the source state");
assert.deepEqual(sentWords(line({ text: "x = 2", source: null })), { text: "x = 2", intent: "answer", signals: {} }, "an answer to any other task says nothing of the source");
assert.deepEqual(sentWords(line({ text: "x = 2", confidence: "guess", source: "peeked" })), { text: "x = 2", intent: "answer", signals: { confidence: "guess", source: "peeked" } });
const pasted = "Confidence: sure\n\nSource: closed";
assert.deepEqual(
  sentWords(line({ text: pasted, confidence: "unsure", source: "peeked" })),
  { text: pasted, intent: "answer", signals: { confidence: "unsure", source: "peeked" } },
  "lines the learner pasted stay in their words and what they chose goes beside them",
);
assert.deepEqual(sentWords(line({ text: "why n - 1?", talk: true })), { text: "why n - 1?", intent: "talk", signals: {} }, "talk is not an answer and says nothing of the source");
const quoting = line({ text: "it is the spread of the mean", quote: "the standard error", confidence: "sure" });
assert.deepEqual(
  sentWords(quoting),
  { text: "> the standard error\n\nit is the spread of the mean", signals: { confidence: "sure", source: "closed" } },
  "a message quoting a passage goes with no intent, and says how sure if the learner said",
);
assert.equal(sentWords({ ...quoting, talk: true }).intent, "talk", "⌥↩ is talk whatever it quotes");
assert.deepEqual(sentWords({ ...quoting, taskOpen: false, source: null }).signals, {});
assert.deepEqual(sentWords(line({ text: "start on week 5", taskOpen: false, source: null })), { text: "start on week 5", signals: {} }, "with no task open the window says neither what the words are nor the source");
assert.deepEqual(sentWords(line({ text: "start", place: "rest", taskOpen: false })), { text: "start" }, "a line outside a lesson carries no fields");
assert.deepEqual(sentWords(line({ text: "/magnesium:papers", taskOpen: false, source: null })), { text: "/magnesium:papers" }, "a command carries no fields");

assert.equal(sourceOf(null, false), null);
assert.equal(sourceOf({ check: true }, false), "closed", "a check holds the source covered");
assert.equal(sourceOf({ check: true }, true), "peeked");
assert.equal(sourceOf({ check: false }, false), null, "the window did not see what was open beside a task that is no check");
assert.equal(sourceOf({}, true), null);

const heard = (state, ...events) => events.reduce((now, event) => reduce(now, { type: "event", event }), state);
const asked = heard(reduce(emptySession, { type: "sent", learner: "start", ms: 1 }), { type: "turn_started" }, { type: "text_done", text: "**Task.** Find b. See the notes." }, { type: "turn_ended", ok: true, interrupted: false, error: null });
assert.equal(linksOpenBeside(asked, false), false, "a first task's links stay plain until the engine has said whether it is a check");
const told = (task) => heard(asked, { type: "open_task", task, posed: true, ...(task === "a check" ? { check: true } : {}) });
assert.equal(linksOpenBeside(told("no check"), false), true, "beside any other task the cited page opens");
assert.equal(linksOpenBeside(told("a check"), false), false, "a check keeps its links plain");
assert.equal(linksOpenBeside(told("a check"), true), true, "and Peek opens them with the document");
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

console.log("answer: ok");
