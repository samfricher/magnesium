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
const { canSaySure, saidByTheWindow, sentWords, sourceOf, splitConfidence, splitSource, withoutSource } = await import("../src/lesson.ts");

const line = (more = {}) => ({ text: "", files: [], quote: null, confidence: null, source: "closed", ask: null, place: "lesson", taskOpen: true, talk: false, ...more });
const photo = ["Study/handed-in/working.png"];

assert.equal(canSaySure(line({ files: photo })), true, "a photo with no typed text is an answer, so it can say how sure");
assert.equal(canSaySure(line({ text: "x = 2" })), true);
assert.equal(canSaySure(line()), false, "an empty line has nothing to be sure of");
assert.equal(canSaySure(line({ files: photo, taskOpen: false })), false);
assert.equal(canSaySure(line({ files: photo, quote: "a passage" })), false, "words about a passage are talk");

assert.equal(
  sentWords(line({ files: photo, confidence: "sure", source: "peeked" })).text,
  "Confidence: sure\n\nSource: peeked\n\nPhoto of my working: Study/handed-in/working.png",
  "a photo alone carries the sureness and the peek",
);
assert.equal(sentWords(line({ text: "x = 2" })).text, "x = 2\n\nSource: closed", "every answer to a task says the source state");
assert.equal(sentWords(line({ text: "x = 2", source: "open" })).text, "x = 2\n\nSource: open");
assert.equal(sentWords(line({ text: "x = 2", confidence: "guess", source: "peeked" })).text, "x = 2\n\nConfidence: guess\n\nSource: peeked");
assert.deepEqual(sentWords(line({ text: "why n - 1?", talk: true })), { text: "why n - 1?", talk: true }, "talk is not an answer and says nothing of the source");
assert.equal(sentWords(line({ text: "what does this mean?", quote: "the standard error" })).talk, true);
assert.equal(sentWords(line({ text: "what does this mean?", quote: "the standard error" })).text.includes("Source:"), false);
assert.equal(sentWords(line({ text: "start on week 5", taskOpen: false, source: null })).text, "start on week 5", "with no task open nothing is said of the source");
assert.equal(sentWords(line({ text: "start", place: "rest", taskOpen: false })).text, "start");
assert.equal(sentWords(line({ text: "12", ask: { prefix: "Step 2: " } })).text, "Step 2: 12\n\nSource: closed");

assert.equal(sourceOf(null, false), null);
assert.equal(sourceOf({ check: true }, false), "closed", "a check holds the source covered");
assert.equal(sourceOf({ check: true }, true), "peeked");
assert.equal(sourceOf({ check: false }, false), "open", "a task that is no check does not hold the source closed");
assert.equal(sourceOf({}, true), "open");

assert.equal(withoutSource("x = 2\n\nConfidence: sure\n\nSource: closed"), "x = 2\n\nConfidence: sure");
assert.equal(withoutSource("Source: peeked\n\nPhoto of my working: a.png"), "Photo of my working: a.png");
assert.equal(withoutSource("The source: closed form of the sum"), "The source: closed form of the sum", "only the window's own line is taken out");
assert.deepEqual(splitConfidence(withoutSource("x = 2\n\nConfidence: sure\n\nSource: open")), { text: "x = 2", confidence: "Sure" });

const handedIn = "/magnesium:papers Mark my Paper B. I used 40 of 50 minutes. My work: Study/handed-in/Paper B/a.png\n\nSource: closed";
assert.deepEqual(
  splitSource(handedIn),
  { text: "/magnesium:papers Mark my Paper B. I used 40 of 50 minutes. My work: Study/handed-in/Paper B/a.png", source: "closed" },
  "a paper handed in from the window's clock says the source was closed, and the line is not drawn",
);
assert.equal(saidByTheWindow(withoutSource("Mark my Paper B. I used 40 of 50 minutes. My work: a.png\n\nSource: closed")), true);

console.log("answer: ok");
