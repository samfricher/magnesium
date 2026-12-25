import assert from "node:assert/strict";
import "./resolve-ts.mjs";

const { FIRST_PAGE, OLDER_PAGE } = await import("../src/ahead.ts");
const { rebuild } = await import("../src/rebuild.ts");
const { reduce, emptySession } = await import("../src/lesson.ts");

const base = new Date(2026, 10, 20, 14, 0).getTime();
const all = Array.from({ length: 41 }, (_, n) => ({
  session: "s",
  ms: base + n * 90_000,
  learner: n === 0 ? "Teach me standard errors" : `answer ${n}`,
  tutor: `Reply ${n}.\n\n**Task.** Question ${n}?`,
  interrupted: false,
  signals: n % 5 === 0 ? {} : { answer: true },
  ...(n % 3 === 0 && { noted: true, task: `Question ${n}?`, posed: n % 6 === 0 }),
  ...(n % 7 === 0 && { mark_ids: [`m-${n}`] }),
  ...(n % 11 === 0 && { closing: [`Closing ${n}`] }),
}));
const mark = (id, ms) => ({ id, at: `2026-11-20 ${new Date(ms).toTimeString().slice(0, 5)}`, label: id, mark: "right", help: "none", cold: true, paper: null });
const marks = all.flatMap(({ ms, mark_ids }, n) => [...(mark_ids ? [mark(mark_ids[0], ms)] : []), ...(n % 4 === 1 ? [mark(`by-minute-${n}`, ms)] : [])]);
const pageOf = (before, limit) => {
  const upTo = before === null ? all.length : all.findIndex((turn) => turn.ms === before);
  const from = Math.max(0, upTo - limit);
  return { from, turns: all.slice(from, upTo), before_ms: all[from - 1]?.ms, open_task: all.slice(0, from).findLast((turn) => turn.noted)?.task };
};
const drawn = (page, marks) => rebuild(page.turns, marks, "s", { open: page.open_task ?? null, beforeMs: page.before_ms ?? null });

const whole = rebuild(all, marks, "s");
const pages = [pageOf(null, FIRST_PAGE)];
while (pages[0].from > 0) pages.unshift(pageOf(pages[0].turns[0].ms, OLDER_PAGE));
assert.deepEqual(pages.flatMap((page) => drawn(page, marks)), whole, "a lesson read page by page from its end is the lesson read whole");

const saidBy = (signals) => rebuild([{ ...all[0], learner: "Let's work on question 3.", signals }], null, "s")[0].said;
assert.deepEqual([saidBy({}), saidBy(undefined)], [undefined, "opening"], "words typed in a lesson are never taken for the window's own opening");

const [older, first] = pages.slice(-2);
const shown = reduce(emptySession, { type: "shown", turns: drawn(first, null) });
const grown = reduce(shown, { type: "older", turns: drawn(older, null) });
const both = [...older.turns, ...first.turns].map((turn) => turn.ms);
assert.deepEqual([...grown.earlier.map((turn) => turn.ms), grown.live.ms], both, "an earlier page goes above what is drawn");
assert.equal(reduce(grown, { type: "older", turns: drawn(older, null) }), grown, "a page that arrives twice is not drawn twice");

const writing = { ...grown, live: { ...grown.live, status: "streaming" } };
const marked = reduce(writing, { type: "marks", turns: drawn({ ...older, turns: [...older.turns, ...first.turns] }, marks) });
assert.deepEqual(
  marked.earlier.filter((turn) => turn.marks).map((turn) => turn.ms),
  whole.filter((turn) => turn.marks && both.includes(turn.ms) && turn.ms < grown.live.ms).map((turn) => turn.ms),
  "marks that arrive late find their turns, even while a reply is being written",
);
assert.equal(marked.live, writing.live, "a reply being written is left alone");

console.log("pages: ok");
