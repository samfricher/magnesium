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
const { passDay, passDaySpoken, passDaysNeeded, passWords } = await import("../src/words.ts");
const { agendaOf, againOf } = await import("../src/agenda.ts");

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
assert.equal(passWords(mark({ mark: "wrong", cold: false, error: "slip" }), today), "A slip: the days you have earned stand.", "a slip is said with what it leaves standing");
assert.equal(passWords(mark({ mark: "partly", cold: false, error: "slip" }), today), "A slip: the days you have earned stand.");
assert.equal(passWords(mark({ mark: "wrong", cold: false, error: "gap" }), today), null, "a gap says nothing more than the mark");
assert.equal(passWords(mark({ mark: "wrong", cold: false, help: "step", error: "slip" }), today), null, "a slip with help cleared the days, so it does not say they stand");
assert.equal(passWords(mark({ mark: "wrong", cold: false }), today), null);
const looked = "You looked back, so this counts as practice, not a pass.";
assert.equal(passWords(mark({ cold: false, source: "peeked" }), today), looked, "a right answer after a look back says why it earned no day");
assert.equal(passWords(mark({ cold: false, source: "open" }), today), null, "a task that covered nothing says no more than its mark");
assert.equal(passWords(mark({ cold: false, source: "peeked", help: "hint" }), today), null, "help is already said on the mark");
assert.equal(passWords(mark({ mark: "wrong", cold: false, source: "peeked" }), today), null);

const now = new Date(2026, 10, 17, 10);
const row = (name, dots, due, next_day, needs_repair = false) => ({ name, dots, due, next_day, needs_repair, what: "", note: "" });
const rows = [
  row("pooled variance", [0, 0, 0], true, null),
  row("reading a confidence interval", [2, 0, 0], false, "2026-11-16"),
  row("degrees of freedom", [0, 0, 0], false, "2026-11-18"),
  row("t or normal", [2, 0, 0], false, "2026-11-18"),
  row("margin of error", [2, 0, 0], false, "2026-11-20"),
  row("a gap in a paper", [0, 0, 0], false, null, true),
  row("a repaired gap with no redo date", [0, 0, 0], false, null),
  row("standard error of a mean", [2, 2, 2], false, null),
  row("after the exam", [2, 2, 0], false, "2026-12-01"),
];
const ranked = (list) => list.map((each) => ({ row: each, next: againOf(each, now) })).sort((a, b) => a.next.rank - b.next.rank || a.next.day.localeCompare(b.next.day));
const work = ranked(rows);
const exam = { target: "midterm-2", title: "Midterm 2", date: "2026-11-27", day: "Fri 27 Nov", days_left: 10 };
const said = (days) => days.map((day) => `${day.label}: ${day.exam ?? day.items.map((item) => item.row.name).join(", ")}`);
assert.deepEqual(said(agendaOf(work, exam, now)), [
  "Today: pooled variance, reading a confidence interval",
  "To repair: a gap in a paper",
  "Tomorrow: degrees of freedom, t or normal",
  "Fri 20 Nov: margin of error",
  "Fri 27 Nov: Midterm 2",
  "Tue 1 Dec: after the exam",
  "No day yet: a repaired gap with no redo date",
  "Proven: standard error of a mean",
]);
assert.equal(againOf(row("x", [0, 0, 0], false, null), now).rank, 4);
assert.equal(againOf({ name: "x", dots: [0, 0, 0], due: false, next_day: null, what: "", note: "" }, now).rank, 4);
assert.equal(againOf(row("x", [0, 0, 0], false, null, true), now).rank, 3);
const dateless = ranked([row("a gap in a paper", [0, 0, 0], false, null, true), row("after the exam", [2, 2, 0], false, "2026-12-01")]);
assert.deepEqual(said(agendaOf(dateless, exam, now)), ["To repair: a gap in a paper", "Fri 27 Nov: Midterm 2", "Tue 1 Dec: after the exam"]);
assert.deepEqual(said(agendaOf(dateless, { ...exam, date: "2026-11-18", days_left: 1 }, now)), ["Wed 18 Nov: Midterm 2", "To repair: a gap in a paper", "Tue 1 Dec: after the exam"]);
assert.deepEqual(said(agendaOf(dateless, { ...exam, date: "2026-11-17", days_left: 0 }, now)), ["Tue 17 Nov: Midterm 2", "To repair: a gap in a paper", "Tue 1 Dec: after the exam"]);
assert.deepEqual(said(agendaOf(work, { ...exam, date: "2026-11-18", days_left: 1 }, now)).slice(0, 4), [
  "Today: pooled variance, reading a confidence interval",
  "Tomorrow: degrees of freedom, t or normal",
  "Wed 18 Nov: Midterm 2",
  "To repair: a gap in a paper",
]);
assert.deepEqual(said(agendaOf(dateless, { ...exam, date: "2026-11-19", days_left: 2 }, now)).slice(0, 2), ["To repair: a gap in a paper", "Thu 19 Nov: Midterm 2"]);
const days = agendaOf(work, exam, now);
assert.equal(days[0].today, true, "today is the only day drawn in the ink");
assert.equal(days.filter((day) => day.today).length, 1);
assert.equal(days[days.length - 1].proven, true);
assert.ok(said(agendaOf(work, { ...exam, date: "2026-11-17", days_left: 0 }, now)).includes("Tue 17 Nov: Midterm 2"));
assert.equal(said(agendaOf(work, { ...exam, date: "2026-11-16", days_left: -1 }, now)).some((line) => line.includes("Midterm")), false);
assert.equal(said(agendaOf(work, { ...exam, date: null, days_left: null }, now)).some((line) => line.includes("Midterm")), false);
assert.deepEqual(said(agendaOf(dateless, null, now)), ["To repair: a gap in a paper", "Tue 1 Dec: after the exam"]);
assert.deepEqual(said(agendaOf(work.slice(0, 2), exam, now)), ["Today: pooled variance, reading a confidence interval", "Fri 27 Nov: Midterm 2"]);
assert.deepEqual(agendaOf([], null, now), []);

console.log("record sign: ok");
