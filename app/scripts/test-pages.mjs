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

const { pageOf, FIRST_PAGE, OLDER_PAGE } = await import("../src/ahead.ts");
const { rebuild } = await import("../src/rebuild.ts");
const { reduce, emptySession } = await import("../src/lesson.ts");

const base = Date.UTC(2026, 10, 20, 14, 0);
const minute = (ms) => {
  const d = new Date(ms);
  const pad = (n) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
};
const all = Array.from({ length: 41 }, (_, n) => {
  const ms = base + n * 90_000;
  const turn = { session: "s", ms, learner: n === 0 ? "Teach me standard errors" : `answer ${n}`, tutor: `Reply ${n}.\n\n**Task.** Question ${n}?`, interrupted: false };
  if (n > 0) turn.signals = n % 5 === 0 ? {} : { answer: true };
  if (n % 3 === 0) Object.assign(turn, { noted: true, task: `Question ${n}?`, posed: n % 6 === 0 });
  if (n % 7 === 0) turn.mark_ids = [`m-${n}`];
  if (n % 11 === 0) turn.closing = [`Closing ${n}`];
  return turn;
});
const mark = (id, at) => ({ id, at, label: id, mark: "right", help: "none", cold: true, paper: null });
const marks = [
  ...all.filter((turn) => turn.mark_ids).map((turn) => mark(turn.mark_ids[0], minute(turn.ms))),
  ...all.filter((_, n) => n % 4 === 1).map((turn, k) => mark(`free-${k}`, minute(turn.ms))),
];

const whole = rebuild(all, marks, "s");
const pages = [];
let before = null;
let limit = FIRST_PAGE;
for (;;) {
  const page = pageOf(all, before, limit);
  if (page.turns.length === 0) break;
  pages.unshift(rebuild(page.turns, marks, "s", { open: page.open_task ?? null, beforeMs: page.before_ms ?? null }));
  assert.equal(page.total, all.length);
  assert.equal(page.from + page.turns.length, before === null ? all.length : all.findIndex((turn) => turn.ms >= before));
  if (page.from === 0) {
    assert.equal(page.before_ms, undefined);
    break;
  }
  before = page.turns[0].ms;
  limit = OLDER_PAGE;
}
assert.deepEqual(pages.flat(), whole, "a lesson read page by page from its end is the lesson read whole: questions, marks, closings and steps alike");
assert.ok(whole.some((turn) => turn.question) && whole.some((turn) => turn.marks?.some((m) => m.id.startsWith("free-"))), "the lesson exercises open tasks and marks found by the minute");

const first = pageOf(all, null, FIRST_PAGE);
assert.equal(first.last_noted?.task, "Question 39?", "the first page says which task the lesson last noted, even when it lies before the page");
assert.equal(first.open_task, "Question 33?");

const shown = reduce(emptySession, { type: "shown", turns: rebuild(first.turns, null, "s", { open: first.open_task ?? null, beforeMs: first.before_ms ?? null }) });
const olderPage = pageOf(all, first.turns[0].ms, OLDER_PAGE);
const older = rebuild(olderPage.turns, null, "s", { open: olderPage.open_task ?? null, beforeMs: olderPage.before_ms ?? null });
const grown = reduce(shown, { type: "older", turns: older });
assert.deepEqual(
  [...grown.earlier.map((turn) => turn.ms), grown.live.since],
  [...olderPage.turns, ...first.turns].map((turn) => turn.ms),
  "an earlier page goes above what is drawn, and the turn being answered stays the live one",
);
assert.equal(reduce(grown, { type: "older", turns: older }), grown, "a page that arrives twice is not drawn twice");
const sending = { ...grown, live: { ...grown.live, status: "streaming" } };
const marked = reduce(sending, { type: "marks", turns: rebuild([...olderPage.turns, ...first.turns], marks, "s", { open: olderPage.open_task ?? null, beforeMs: olderPage.before_ms ?? null }) });
assert.deepEqual(
  marked.earlier.filter((turn) => turn.marks).map((turn) => turn.ms),
  whole.filter((turn) => turn.marks && turn.ms < grown.live.since && turn.ms >= olderPage.turns[0].ms).map((turn) => turn.ms),
  "marks that arrive after an earlier page find their turns by time, even while a reply is being written",
);
assert.equal(marked.live, sending.live, "a reply being written is left alone");

console.log("pages: ok");
