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
