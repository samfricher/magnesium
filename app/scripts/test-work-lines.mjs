import assert from "node:assert/strict";
import "./resolve-ts.mjs";
const { carriedBy, carryingWords, detailLines, sureLaterWords } = await import("../src/courseMap.ts");

assert.equal(sureLaterWords(null), null);
assert.equal(sureLaterWords(undefined), null);
assert.equal(sureLaterWords({ asked: 9, held: 5 }), "You were sure on 9 answers that came up again on a later day, and right on 5 of them with no help.");
assert.equal(sureLaterWords({ asked: 7, held: 7 }), "You were sure on 7 answers that came up again on a later day, and right on all 7 of them with no help.");
assert.equal(sureLaterWords({ asked: 8, held: 0 }), "You were sure on 8 answers that came up again on a later day, and right on none of them with no help.");
for (const words of [sureLaterWords({ asked: 9, held: 5 }), sureLaterWords({ asked: 12, held: 12 })]) {
  assert.doesNotMatch(words, /\d\.\d|%|Brier|ECE|calibrat/i, "counts only, and no measure's name");
}

const one = { task: "ex.612", title: "Exercise 6.12", carries: [{ item: "t", title: "A t interval for one mean" }] };
const two = { task: "ex.618", title: "Exercise 6.18", carries: [{ item: "m", title: "Margin of error" }, { item: "w", title: "What 95% means" }] };
const three = { ...two, carries: [...two.carries, { item: "s", title: "Sample size and width" }] };
assert.equal(carryingWords(one), "Exercise 6.12, next in the plan, carries 1 idea due today: A t interval for one mean. It gets no question of its own.");
assert.equal(carryingWords(two), "Exercise 6.18, next in the plan, carries 2 ideas due today: Margin of error and What 95% means. They get no question of their own.");
assert.equal(carryingWords(three), "Exercise 6.18, next in the plan, carries 3 ideas due today: Margin of error, What 95% means and Sample size and width. They get no question of their own.");

const map = { carrying: [one, two] };
assert.equal(carriedBy(map, "w")?.title, "Exercise 6.18");
assert.equal(carriedBy(map, "ex.618"), null);
assert.equal(carriedBy({}, "w"), null);

const due = { answers: 1, passes: 0, missed: 1, shown: 0, due: true, last_day: "2026-12-05" };
assert.equal(detailLines(due, "2026-12-06").at(-1), "Due today: it is on the ask-again list.");
assert.equal(detailLines(due, "2026-12-06", "Exercise 6.18").at(-1), "Due today: Exercise 6.18, next in the plan, carries it, so it gets no question of its own.");
assert.ok(!detailLines({ ...due, due: false }, "2026-12-06", "Exercise 6.18").some((line) => line.includes("carries")));
console.log("your work lines: ok");
