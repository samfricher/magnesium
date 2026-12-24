import assert from "node:assert/strict";
import "./resolve-ts.mjs";

const { shortWords, tally } = await import("../src/courseMap.ts");
const { noticedKey, strikeOf, wishGroups } = await import("../src/noticed.ts");
const { checksAlone } = await import("../src/next.ts");
const { heldAnswerGoes } = await import("../src/render.ts");

const gap = { line: 4, saw: "gap", words: "why divide by two?", day: "2026-11-12", event: "e1", struck: false };
const form = { turn: 9, item: "pairs", saw: "explained", words: "two coins", day: "2026-11-12", struck: false };
assert.deepEqual([strikeOf(gap, true), strikeOf(form, false)], [{ line: 4, struck: true }, { turn: 9, item: "pairs", struck: false }]);
assert.notEqual(noticedKey(gap), noticedKey(form));

const evidence = (more = {}) => ({ answers: 0, passes: 0, shown: 0, due: false, ...more });
const missed = evidence({ answers: 1, missed: 1, noticed: [{ ...gap, saw: "used", in_an_answer: true, credit: "soon" }] });
const items = [missed, { ...missed, steps: 1 }, { ...missed, steps: 1, passes: 2 }, evidence({ noticed: [gap] }), evidence({ noticed: [{ ...gap, struck: true }] })];
assert.deepEqual(items.map(shortWords), ["not right yet", "passed once", "passed 3 times", "not asked yet", "not started"]);
const counts = tally({ items: items.map((each, id) => ({ id, leaf: true, evidence: each })) });
assert.deepEqual([counts.passed, counts.untouched], [2, 1]);

const wish = (id, every_course, at_ms) => ({ id, words: id, every_course, at_ms });
const groups = wishGroups([wish("e1", true, 1), wish("s1", false, 2)], [wish("s1", false, 2), wish("e2", true, 5)]);
assert.deepEqual(groups.map(({ every, rows }) => [every, rows.map((row) => [row.id, row.gone])]), [[true, [["e2", true], ["e1", false]]], [false, [["s1", false]]]]);

assert.equal(checksAlone({ checks_alone: 3, sitting: null }), 3);
assert.equal(checksAlone({ checks_alone: 3, sitting: { name: "Midterm 2023" } }), 0, "no tutor while a paper runs");

const asked = "Two samples of 10 students have variances $s_1^2 = 4$ and $s_2^2 = 9$. What is their pooled variance?";
const other = asked.replace("= 4", "= 16");
const goes = (more, id = null) => heldAnswerGoes({ question: asked, id }, { posed: undefined, task: null, taskUnseen: false, reply: "", ...more });
assert.equal(goes({ posed: "a", task: `Quick check 1: ${asked}` }, "a"), "answer");
assert.equal(goes({ posed: "a", task: `Quick check 1: ${other}` }, "a"), "line", "an answer is never sent to a problem the learner has not seen");
assert.equal(goes({ posed: "b", task: `Quick check 1: ${asked}` }, "a"), "line");
assert.equal(goes({ task: `Quick check 1: ${asked}` }), "answer");
assert.equal(goes({ task: `Quick check 1: ${other}` }), "line", "the same template with other numbers is another check");
assert.equal(goes({ taskUnseen: true, reply: `Quick check 1: ${asked}` }), "unmarked");

console.log("the record on the page: ok");
