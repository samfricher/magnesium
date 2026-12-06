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

const { disputeWords, withoutDispute, splitConfidence } = await import("../src/lesson.ts");
const { markWords } = await import("../src/words.ts");

const sent = disputeWords({ id: "a7:variance-definition", label: "the definition of variance" });
assert.equal(sent, "I think this mark is wrong: the definition of variance.\n\nMark disputed: a7:variance-definition");
assert.equal(withoutDispute(sent), "I think this mark is wrong: the definition of variance.");
assert.equal(disputeWords({ id: "a7:x", label: " " }), "I think this mark is wrong.\n\nMark disputed: a7:x");

const typed = "I wrote Mark disputed: in my notes, is that a word?";
assert.equal(withoutDispute(typed), typed, "the learner's own words are left alone");

const both = "x = 2\n\nConfidence: sure\n\nMark disputed: a1:b";
assert.deepEqual(splitConfidence(withoutDispute(both)), { text: "x = 2", confidence: "Sure" });

const mark = { id: "a1:b", at: "", label: "b", mark: "right", help: "none", cold: true, paper: null };
assert.equal(markWords(mark), "Marked right, on your own.");
assert.equal(markWords({ ...mark, cold: false }), "Marked right.");

const { reduce, emptySession } = await import("../src/lesson.ts");
const wrong = { ...mark, mark: "wrong", record: true };
const other = { ...mark, id: "a2:c", label: "c", record: true };
const turn = (marks) => ({ session: "s", ms: 1, learner: "x = 3", tutor: "Not quite.", interrupted: false, marks });
const before = { ...emptySession, earlier: [turn([wrong, other]), turn([])] };
const after = reduce(before, { type: "event", event: { type: "marked", mark: { ...wrong, mark: "right", corrected: true } } });
assert.deepEqual(
  after.earlier[0].marks.map((m) => [m.id, m.mark, m.corrected === true]),
  [["a1:b", "right", true], ["a2:c", "right", false]],
  "a mark that comes again replaces the one its own turn holds",
);
assert.equal(after.live, null, "and it is not shown a second time under the newest message");

console.log("a disputed mark: every case passed");
