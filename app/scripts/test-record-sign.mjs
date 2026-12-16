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
const { firstWords, passDay, passDaySpoken, passDaysNeeded, passWords } = await import("../src/words.ts");

const mark = (more = {}) => ({ id: "a-1", at: "2026-11-17 10:00", label: "standard error of a mean", mark: "right", help: "none", cold: true, paper: null, ...more });

assert.equal(passDay(mark({ pass: 1, next_day: "2026-11-18" })), 1);
assert.equal(passDay(mark({ pass: 2, next_day: "2026-11-20" })), 2);
assert.equal(passDay(mark({ pass: 3 })), 3);
assert.equal(passDay(mark({ pass: 5, settled: true })), 5, "a settled item goes on earning days");
assert.equal(passDay(mark()), null, "a right answer that earned no day");
assert.equal(passDay(mark({ pass: null })), null);
assert.equal(passDay(mark({ help: "hint", pass: 1 })), null, "a helped answer keeps its words alone");
assert.equal(passDay(mark({ mark: "partly", pass: 1 })), null);
assert.equal(passDay(mark({ mark: "wrong", pass: 1 })), null);
assert.equal(passDay(mark({ mark: "declined", pass: 1 })), null);
assert.equal(passDay(mark({ pass: 0 })), null);

assert.equal(passDaysNeeded(mark({ needed: 2 })), 2, "never missed or helped: two days");
assert.equal(passDaysNeeded(mark({ needed: 3 })), 3, "since a miss or help: three");
assert.equal(passDaysNeeded(mark()), 3, "a row that does not say draws three");

const today = new Date(2026, 10, 17, 12);
const first = mark({ pass: 1, needed: 2, next_day: "2026-11-18" });
assert.equal(passWords(first, today), "The next check can count from tomorrow.", "a pass says when the next check can count");
assert.equal(passDaySpoken(first), "First of two days.");
const afterMiss = mark({ pass: 2, needed: 3, next_day: "2026-11-20", new_setting: true });
assert.equal(passWords(afterMiss, today), "The next check can count from Fri 20 Nov, on a problem you have not seen.", "the settling pass is said to need a new setting");
assert.equal(passDaySpoken(afterMiss), "Second of three days.");
assert.equal(passWords(mark({ pass: 1, needed: 2, next_day: "2026-11-17" }), today), "The next check can count today.");
const settled = mark({ pass: 2, needed: 2, settled: true, next_day: "2026-11-20" });
assert.equal(passWords(settled, today), "Settled. The next check can count from Fri 20 Nov.", "a settled item still says when it is checked again");
assert.equal(passDaySpoken(settled), null, "settled is said once");
assert.equal(passWords(mark({ pass: 2, needed: 2, settled: true }), today), "Settled.");
assert.equal(passWords(mark({ pass: 1, needed: 2 }), today), "First of two days.", "a pass with no next day says which it was");
assert.equal(passWords(mark({ pass: 1 }), today), "First of three days.");
assert.equal(passWords(mark({ pass: 4, needed: 3 }), today), "Pass day 4.");
assert.equal(passDaySpoken(mark({ pass: 1 })), null);
assert.equal(passDaySpoken(mark({ help: "hint", pass: 1, next_day: "2026-11-18" })), null, "no day earned, nothing said");
assert.equal(passWords(mark({ mark: "wrong", cold: false, error: "slip" }), today), "A slip, not a gap: it clears no days.", "true whether or not a day has been earned: a first slip now stays a slip before any pass");
assert.equal(passWords(mark({ mark: "partly", cold: false, error: "slip" }), today), "A slip, not a gap: it clears no days.");
assert.equal(passWords(mark({ mark: "wrong", cold: false, error: "gap" }), today), null, "a gap says nothing more than the mark");
assert.equal(passWords(mark({ mark: "wrong", cold: false, help: "step", error: "slip" }), today), null, "a slip with help says nothing more than the mark");
assert.equal(passWords(mark({ mark: "wrong", cold: false }), today), null);
assert.equal(passWords(mark({ cold: false, source: "peeked" }), today), null, "a peek is not held against him on the page");

assert.equal(firstWords("Waiting times at a clinic are strongly skewed to the right. What does the central limit theorem say about the mean of 50 of them, and what does it not say? It belongs with the slides."), "Waiting times at a clinic are strongly skewed to the right. What does the central limit…", "a long question is cut between words");
assert.equal(firstWords(`${"word ".repeat(15)}and $a + b + c + d$ follows here`), `${"word ".repeat(15)}and…`, "and never inside a formula");

console.log("record sign: ok");
