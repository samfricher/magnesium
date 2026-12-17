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
const { detailLines, shortWords, stateOf, tally } = await import("../src/courseMap.ts");
const { besideName, noticedAfter, noticedKey, noticedLabel, strikeOf, wishGroups } = await import("../src/noticed.ts");

const gap = { line: 4, saw: "gap", words: "why divide by two?", day: "2026-11-12", event: "e1", struck: false };
const form = { turn: 9, item: "pairs", saw: "explained", words: "two coins", day: "2026-11-12", after: "broke", event: "e2", struck: false };
assert.equal(noticedLabel(gap), "Missing");
assert.equal(noticedLabel({ ...gap, saw: "used" }), "Right");
assert.equal(noticedLabel({ ...gap, saw: "used", in_an_answer: true }), "Right, inside a larger answer");
assert.equal(noticedLabel(form), "Explained");
assert.equal(noticedAfter(gap), null);
assert.equal(noticedAfter(form), "next answer not right");
assert.equal(noticedAfter({ ...form, after: "nothing" }), null);
const step = (credit) => ({ ...gap, saw: "used", in_an_answer: true, credit });
assert.deepEqual(
  ["pass", "once", "soon", "helped", "open", "unsaid", "guess", "supplied", undefined].map((credit) => noticedAfter(step(credit))),
  [
    "counted as a pass",
    "already passed that day",
    "too soon after it was shown",
    "with help",
    "notes open",
    "not said if from memory",
    "a guess",
    "the task gave a step",
    null,
  ],
);

const evidence = (more = {}) => ({ answers: 0, passes: 0, shown: 0, due: false, ...more });
const missed = evidence({ answers: 1, missed: 1, shown: 1, last_day: "2026-12-05", noticed: [step("soon")] });
assert.equal(shortWords(missed), "not right yet", "a step that earned no day leaves the badge as it was");
const stepped = { ...missed, steps: 1, noticed: [step("pass")] };
assert.equal(stateOf(stepped), "passed");
assert.equal(shortWords(stepped), "passed once");
assert.equal(shortWords({ ...stepped, passes: 2 }), "passed 3 times");
assert.deepEqual(detailLines(stepped, "2026-12-06"), ["1 answer: 1 not right. Last yesterday.", "Passed once inside a larger answer."]);
const only = evidence({ steps: 2, noticed: [step("pass")] });
assert.deepEqual(detailLines(only, "2026-12-06"), ["Not asked on its own yet.", "Passed twice inside a larger answer."]);
const asked = evidence({ noticed: [gap] });
assert.equal(shortWords(asked), "not asked yet", "something was shown on it, so it is not untouched");
assert.deepEqual(detailLines(asked, "2026-12-06"), ["Not asked yet."]);
assert.equal(shortWords(evidence({ noticed: [{ ...gap, struck: true }] })), "not started");
const leaf = (id, e) => ({ id, title: id, kind: "idea", parent: null, leaf: true, evidence: e });
const counts = tally({ items: [leaf("a", stepped), leaf("b", asked), leaf("c", evidence()), leaf("d", missed)] });
assert.deepEqual([counts.passed, counts.untouched, counts.started], [1, 1, 2]);
assert.notEqual(noticedKey(gap), noticedKey(form));
assert.deepEqual(strikeOf(gap, true), { line: 4, struck: true });
assert.deepEqual(strikeOf(form, false), { turn: 9, item: "pairs", struck: false });

assert.equal(besideName({ id: "estimator-mean.variance", title: null, noticed: [] }), "Estimator mean variance");
assert.equal(besideName({ id: "pairs", title: "Counting pairs", noticed: [] }), "Counting pairs");

const wish = (id, every_course, at_ms) => ({ id, words: id, every_course, at_ms });
const groups = wishGroups([wish("e1", true, 1), wish("s1", false, 2), wish("s2", false, 3)], [wish("s1", false, 2), wish("e2", true, 5)]);
assert.deepEqual(
  groups.map((group) => [group.every, group.rows.map((row) => [row.id, row.gone])]),
  [
    [true, [["e2", true], ["e1", false]]],
    [false, [["s2", false], ["s1", false]]],
  ],
);
assert.deepEqual(wishGroups([], []), []);
console.log("noticed lines and requests: ok");
