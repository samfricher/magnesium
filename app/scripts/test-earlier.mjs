import assert from "node:assert/strict";
const { detailLines, earlierGroups, earlierGroupWords, earlierWords, shortWords, stateOf, tally } = await import("../src/courseMap.ts");

const row = (label, at, mark, question = `Q on ${label}`) => ({ question, label, mark, at, paper: null, paper_question: null });
const groups = earlierGroups([
  row("vanexp", "2026-11-10 09:00", "wrong", "first"),
  row("Vanexp", "2026-11-12 09:00", "partly", "latest"),
  row("ravine", "2026-11-11 09:00", "right"),
]);
assert.deepEqual(groups.map((g) => [g.label, g.count, g.last.question]), [["vanexp", 2, "latest"], ["ravine", 1, "Q on ravine"]]);
assert.equal(earlierGroupWords(groups[0]), "vanexp: 2 answers, the last partly right on 2026-11-12");
assert.equal(earlierGroupWords(groups[1]), "ravine: 1 answer, the last right on 2026-11-11");

assert.equal(earlierWords({ total: 200, placed: 11, unsorted: [] }), "200 answers from before this record, kept as they were: 11 are placed on an idea on this map. They count toward no pass.");
assert.equal(earlierWords({ total: 1, placed: 0, unsorted: [] }), "1 answer from before this record, kept as it was: it is on no idea on this map yet. It counts toward no pass.");
assert.equal(earlierWords({ total: 3, placed: 3, unsorted: [] }), "3 answers from before this record, kept as they were: each is placed on an idea on this map. They count toward no pass.");
assert.equal(earlierWords({ total: 200, placed: 181, by_model: 170, unsorted: [] }), "200 answers from before this record, kept as they were: 181 are placed on an idea on this map, 170 of them by a model that read the question. They count toward no pass.");
assert.equal(earlierWords({ total: 4, placed: 4, by_model: 4, unsorted: [] }), "4 answers from before this record, kept as they were: each is placed on an idea on this map, by a model that read each question. They count toward no pass.");
assert.equal(earlierWords({ total: 1, placed: 1, by_model: 1, unsorted: [] }), "1 answer from before this record, kept as it was: it is placed on an idea on this map, by a model that read the question. It counts toward no pass.");

const evidence = (more = {}) => ({ answers: 0, passes: 0, shown: 0, due: false, ...more });
const worked = evidence({ earlier: { answers: 3, right_unaided_cold: 1, last_day: "2026-11-20", last_mark: "wrong", by_model: 3, worked_on_earlier: true } });
assert.equal(stateOf(worked), "earlier");
assert.equal(shortWords(worked), "worked on earlier");
assert.deepEqual(detailLines(worked, "2026-12-06"), [
  "Not asked on this record yet.",
  "Before this record: 3 answers, 1 right on your own. The last was 20 Nov, not right. They count toward no pass.",
  "The plan checks it once before teaching it again.",
]);
const tried = evidence({ earlier: { answers: 1, right_unaided_cold: 0, last_day: "2026-11-19", last_mark: "partly", by_model: 1, worked_on_earlier: false } });
assert.equal(shortWords(tried), "answered earlier");
assert.deepEqual(detailLines(tried, "2026-12-06"), ["Not asked on this record yet.", "Before this record: 1 answer, 19 Nov, partly right. It counts toward no pass."]);
const once = evidence({ earlier: { answers: 1, right_unaided_cold: 1, last_day: "2026-11-19", last_mark: "right", by_model: 0, worked_on_earlier: true } });
assert.equal(detailLines(once, "2026-12-06")[1], "Before this record: 1 answer, 19 Nov, right on your own. It counts toward no pass.");
const asked = evidence({ answers: 1, passes: 0, missed: 1, last_day: "2026-12-05", earlier: { answers: 2, right_unaided_cold: 2, last_day: "2026-11-18", last_mark: "right", by_model: 2, worked_on_earlier: false } });
assert.equal(stateOf(asked), "missed", "once it is asked on this record, the record's state shows");
assert.deepEqual(detailLines(asked, "2026-12-06"), [
  "1 answer: 1 not right. Last yesterday.",
  "Before this record: 2 answers, 2 right on your own. The last was 18 Nov, right. They count toward no pass.",
]);
assert.equal(stateOf(evidence()), "new");
assert.deepEqual(detailLines(evidence(), "2026-12-06"), ["Not started."]);
const leaf = (id, e) => ({ id, title: id, kind: "idea", parent: null, file: null, anchor_start: null, anchor_end: null, leaf: true, evidence: e, asked_by_plan: false, uses: [], used_by: [] });
const counts = tally({ items: [leaf("a", worked), leaf("b", tried), leaf("c", evidence()), leaf("d", asked)] });
assert.deepEqual([counts.items, counts.workedEarlier, counts.untouched, counts.started, counts.passed], [4, 1, 1, 1, 0]);

console.log("earlier: ok");

const { errorRows, slipLines } = await import("../src/courseMap.ts");
const errors = { slips: 2, gaps: 1, unsaid: 3, latest_slips: [{ item: "w6.2", title: "Margin of error", note: "dropped a minus sign", day: "2026-12-04" }, { item: "w6.4", title: null, note: null, day: "2026-12-02" }] };
assert.deepEqual(errorRows(errors).map((row) => [row.key, row.name, row.words]), [["slip", "Slips", "2 answers"], ["gap", "Gaps", "1 answer"], ["unsaid", "Kind not said", "3 answers"]]);
assert.deepEqual(errorRows({ slips: 1, gaps: 0, unsaid: 0, latest_slips: [] }).map((row) => row.words), ["1 answer", "0 answers"], "a slip is always set against the gaps");
assert.deepEqual(errorRows({ slips: 0, gaps: 0, unsaid: 4, latest_slips: [] }), [], "with no kind said on any answer there is nothing to show by kind");
assert.deepEqual(errorRows(null), []);
assert.deepEqual(slipLines(errors).map((slip) => [slip.name, slip.note, slip.day]), [["Margin of error", "dropped a minus sign", "2026-12-04"], ["w6.4", null, "2026-12-02"]]);
