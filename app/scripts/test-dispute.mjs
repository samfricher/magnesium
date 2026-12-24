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

const { disputeWords, asShown } = await import("../src/lesson.ts");
const { markWords } = await import("../src/words.ts");

assert.equal(disputeWords({ label: "the definition of variance" }), "I think this mark is wrong: the definition of variance.", "the mark's id travels beside the words, not in them");
assert.equal(disputeWords({ label: " " }), "I think this mark is wrong.");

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


const marked = (state, mark, quiet) => reduce(state, { type: "event", event: { type: "marked", mark, ...(quiet ? { quiet } : {}) } });
const talking = reduce(before, { type: "sent", turn: { learner: "that one was from memory", ms: 5 } });
assert.notEqual(talking.live, null);
const older = { ...wrong, id: "a0:z", mark: "right", corrected: true };
assert.deepEqual(marked(talking, older).live.marks?.map((m) => m.id), ["a0:z"], "a correction to an answer no drawn turn holds shows under the message that asked for it");
assert.equal(marked(talking, older, true).live.marks, undefined, "a change that only follows from another answer is not drawn as a new mark");
assert.equal(marked(talking, { ...other, next_day: "2026-12-20" }, true).earlier[0].marks[1].next_day, "2026-12-20", "but the turn that holds it is brought up to date");

console.log("a disputed mark: every case passed");
