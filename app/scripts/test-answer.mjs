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
const { asShown, canSaySure, saidByTheWindow, sentWords, sourceOf, writtenBefore } = await import("../src/lesson.ts");

const line = (more = {}) => ({ text: "", files: [], quote: null, confidence: null, source: "closed", ask: null, place: "lesson", taskOpen: true, talk: false, ...more });
const photo = ["Study/handed-in/working.png"];

assert.equal(canSaySure(line({ files: photo })), true, "a photo with no typed text is an answer, so it can say how sure");
assert.equal(canSaySure(line({ text: "x = 2" })), true);
assert.equal(canSaySure(line()), false, "an empty line has nothing to be sure of");
assert.equal(canSaySure(line({ files: photo, taskOpen: false })), false);
assert.equal(canSaySure(line({ files: photo, quote: "a passage" })), false, "words about a passage are talk");

assert.deepEqual(
  sentWords(line({ files: photo, confidence: "sure", source: "peeked" })),
  { text: "Photo of my working: Study/handed-in/working.png", talk: false, signals: { confidence: "sure", source: "peeked" } },
  "a photo alone carries the sureness and the peek, beside the words",
);
assert.deepEqual(sentWords(line({ text: "x = 2" })), { text: "x = 2", talk: false, signals: { source: "closed" } }, "every answer to a task says the source state");
assert.deepEqual(sentWords(line({ text: "x = 2", source: "open" })).signals, { source: "open" });
assert.deepEqual(sentWords(line({ text: "x = 2", confidence: "guess", source: "peeked" })), { text: "x = 2", talk: false, signals: { confidence: "guess", source: "peeked" } });
const pasted = "Confidence: sure\n\nSource: closed";
assert.deepEqual(
  sentWords(line({ text: pasted, confidence: "unsure", source: "peeked" })),
  { text: pasted, talk: false, signals: { confidence: "unsure", source: "peeked" } },
  "lines the learner pasted stay in their words and what they chose goes beside them",
);
assert.deepEqual(sentWords(line({ text: "why n - 1?", talk: true })), { text: "why n - 1?", talk: true, signals: {} }, "talk is not an answer and says nothing of the source");
assert.equal(sentWords(line({ text: "what does this mean?", quote: "the standard error" })).talk, true);
assert.deepEqual(sentWords(line({ text: "what does this mean?", quote: "the standard error" })).signals, {});
assert.deepEqual(sentWords(line({ text: "start on week 5", taskOpen: false, source: null })), { text: "start on week 5", talk: false, signals: {} }, "with no task open nothing is said of the source");
assert.deepEqual(sentWords(line({ text: "start", place: "rest", taskOpen: false })), { text: "start", talk: false }, "a line outside a lesson carries no fields");
assert.deepEqual(sentWords(line({ text: "/magnesium:papers", taskOpen: false, source: null })), { text: "/magnesium:papers", talk: false }, "a command carries no fields");
assert.deepEqual(sentWords(line({ text: "12", ask: { prefix: "Step 2: " } })), { text: "Step 2: 12", talk: false, signals: { source: "closed" } });

assert.equal(sourceOf(null, false), null);
assert.equal(sourceOf({ check: true }, false), "closed", "a check holds the source covered");
assert.equal(sourceOf({ check: true }, true), "peeked");
assert.equal(sourceOf({ check: false }, false), "open", "a task that is no check does not hold the source closed");
assert.equal(sourceOf({}, true), "open");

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
