import assert from "node:assert/strict";
const { earlierGroups, earlierGroupWords, earlierWords } = await import("../src/courseMap.ts");

const row = (label, at, mark, question = `Q on ${label}`) => ({ question, label, mark, at, paper: null, paper_question: null });
const groups = earlierGroups([
  row("vanexp", "2026-11-10 09:00", "wrong", "first"),
  row("Vanexp", "2026-11-12 09:00", "partly", "latest"),
  row("ravine", "2026-11-11 09:00", "right"),
]);
assert.deepEqual(groups.map((g) => [g.label, g.count, g.last.question]), [["vanexp", 2, "latest"], ["ravine", 1, "Q on ravine"]]);
assert.equal(earlierGroupWords(groups[0]), "vanexp: 2 answers, the last partly right on 2026-11-12");
assert.equal(earlierGroupWords(groups[1]), "ravine: 1 answer, the last right on 2026-11-11");

assert.equal(earlierWords({ total: 200, placed: 11, unsorted: [] }), "200 answers from before this record, kept as they were: 11 name an idea on this map. They count toward no pass.");
assert.equal(earlierWords({ total: 1, placed: 0, unsorted: [] }), "1 answer from before this record, kept as it was: it names no idea on this map yet. It counts toward no pass.");
assert.equal(earlierWords({ total: 3, placed: 3, unsorted: [] }), "3 answers from before this record, kept as they were: each names an idea on this map. They count toward no pass.");

console.log("earlier: ok");
