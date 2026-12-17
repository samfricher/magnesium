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
const { firstRows, pageOf, untriedGroups, untriedWords, whereWords } = await import("../src/notTried.ts");
const { groupsOf, itemName } = await import("../src/courseMap.ts");
const { putOnLine, takeWords, withWords } = await import("../src/lineWords.ts");

const item = (id, more = {}) => ({ item: id, title: `Problem ${id}`, kind: "exercise", idea: null, section: { id: "s1", title: "Intervals" }, file: "Study/week-3.pdf", page: 4, coming_up: null, ...more });
const block = { n: 2, title: "Intervals again" };
const found = {
  count: 5,
  planned: true,
  items: [
    item("a", { coming_up: block }),
    item("b", { title: "from a summary table", kind: "form", idea: "Interval for a mean", page: null }),
    item("c", { section: null, file: "Study/papers/2019-test.pdf", page: 2 }),
    item("d", { section: { id: "s2", title: "Widths" }, file: "Study/notes.md", page: null }),
    item("e", { section: null, file: null, page: null, kind: "task", title: "Sit the 2021 paper", coming_up: block }),
  ],
};
const groups = untriedGroups(found);
assert.deepEqual(
  groups.map((group) => [group.title, group.from, group.rows.map((row) => [row.name, row.where, row.comingUp])]),
  [
    ["Intervals", "Week 3", [["Problem a", "p. 4", "Intervals again"], ["Interval for a mean: from a summary table", null, null]]],
    ["2019 test", null, [["Problem c", "p. 2", null]]],
    ["Widths", "Notes", [["Problem d", null, null]]],
    ["Written for the plan", null, [["Sit the 2021 paper", null, "Intervals again"]]],
  ],
);
assert.equal(groups[0].rows[1].ask, "Set me Interval for a mean: from a summary table");
const mixed = untriedGroups({ ...found, items: [item("a"), item("b", { file: "Study/extra.pdf", page: 9 })] });
assert.deepEqual([mixed[0].from, mixed[0].rows.map((row) => row.where)], [null, ["Week 3, p. 4", "Extra, p. 9"]], "a section drawn from two files says which file each is in");
const same = untriedGroups({ ...found, items: [item("a", { section: { id: "s3", title: "Week 3 exercises" }, file: "Study/exercises-week3.md", page: null })] });
assert.equal(same[0].from, null, "a file whose name is the section's own words is not named twice");
assert.deepEqual(firstRows(groups, 3).map((group) => group.rows.length), [2, 1]);
assert.deepEqual(untriedGroups(undefined), []);

assert.equal(untriedWords(found), "5 problems you have never been asked. 2 come up in the plan; 3 are in no block of it.");
assert.equal(untriedWords({ ...found, planned: false }), "5 problems you have never been asked.");
assert.equal(untriedWords({ count: 1, planned: true, items: [item("a", { coming_up: block })] }), "1 problem you have never been asked. It comes up in the plan.");
assert.equal(untriedWords({ count: 2, planned: true, items: [item("a"), item("b")] }), "2 problems you have never been asked. None of them is in a block of the plan.");

assert.equal(whereWords("Study/week-3.pdf", 4, 6), "Week 3, pp. 4–6");
assert.equal(whereWords("Study/notes.md", 10, 20), "Notes, lines 10–20");
assert.equal(pageOf("Study/week-3.pdf", 4), 4);
assert.equal(pageOf("Study/notes.md", 40), null, "a line number is never taken for a page");

const onMap = new Map([
  ["i", { id: "i", title: "Interval for a mean", kind: "idea", parent: "s" }],
  ["f", { id: "f", title: "from a summary table", kind: "form", parent: "i" }],
  ["g", { id: "g", title: "with the spread missing", kind: "form", parent: "f" }],
]);
assert.equal(itemName(onMap.get("f"), onMap), "Interval for a mean: from a summary table");
assert.equal(itemName(onMap.get("g"), onMap), "Interval for a mean: with the spread missing");
assert.equal(itemName(onMap.get("f"), onMap, "i"), "from a summary table", "under its own idea a form is not named twice");
assert.equal(itemName(onMap.get("i"), onMap), "Interval for a mean");

assert.equal(withWords("", "Set me a", undefined), "Set me a");
assert.equal(withWords("half an answer ", "Set me a", undefined), "half an answer\nSet me a", "what he was typing stays");
let line = "half an answer";
const write = (next) => (line = next);
putOnLine("k", "Set me a");
const leave = takeWords("k", { text: () => line, write });
assert.equal(line, "half an answer\nSet me a", "words put before the line is on screen wait for it");
putOnLine("k", "Set me b");
assert.equal(line, "half an answer\nSet me b", "a second pick takes the first one's place");
line = "Set me b, but with new numbers";
putOnLine("k", "Set me c");
assert.equal(line, "Set me b, but with new numbers\nSet me c");
leave();
putOnLine("k", "Set me d");
assert.equal(line, "Set me b, but with new numbers\nSet me c");

const on = (id, parent, leaf = true) => ({ id, parent, leaf, title: id, kind: leaf ? "idea" : "section" });
assert.deepEqual(
  groupsOf({ items: [on("raw data", "mean"), on("week", null, false), on("table", "mean"), on("mean", "week", false), on("margin", "week"), on("loose", null)] }).map((g) => [g.title, g.items.map((i) => i.id)]),
  [
    ["week", ["raw data", "table", "margin"]],
    ["Beside the material", ["loose"]],
  ],
  "a form stands under its idea's section, wherever the map lists it",
);

console.log("not tried: ok");
