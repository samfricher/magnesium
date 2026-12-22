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
const { checkKicker, checksAlone, checksDueWords, courseFact, dueWords, nextUp, firstQuestion, latestSkill, namedSessions, nextOf, openedDay, startsOn, startsWithWords, planDay, uncheckedWords } = await import("../src/next.ts");

const item = (id, title, status, day = null, note = null) => ({ id, title, status, day, note });
const session = (session, title, more = {}) => ({ session, title, opening: "", first_ms: 1, last_ms: 1, turns: 2, current: false, opened_ms: 1, ...more });

const plan = [item("1", "Sampling distributions", "done"), item("2", "Confidence intervals", "todo", "2026-11-17", "z and t"), item("3", "Hypothesis tests", "todo")];

assert.deepEqual(nextOf(plan, []), { item: plan[1], carried: null });
const doing = [item("1", "A", "todo"), item("2", "B", "doing")];
assert.equal(nextOf(doing, [])?.item.id, "2");
const named = namedSessions([session("s1", "Sampling distributions"), session("s2", " Confidence intervals ")], null);
assert.equal(nextOf(plan, named)?.carried?.info.session, "s2");
assert.equal(nextOf(plan, namedSessions([session("s3", "Bayes questions")], null))?.carried, null, "a session off the plan is not the plan's");
assert.equal(nextOf([], []), null);
assert.equal(nextOf([item("1", "A", "done")], named), null);
const kept = namedSessions([session("s4", null, { current: true }), session("s5", null)], "Confidence intervals");
assert.equal(kept[0].title, "Confidence intervals");
assert.equal(nextOf(plan, kept)?.carried?.info.session, "s4");

const now = new Date(2026, 10, 16, 9);
assert.equal(planDay("2026-11-16", now), "today");
assert.equal(planDay("2026-11-17", now), "tomorrow");
assert.equal(planDay("2026-11-19", now), "Thu 19 Nov");
assert.equal(planDay(null, now), "");

const opens = (checks, each = null, sitting = null) => ({ opening: { checks }, pace_minutes: each, sitting });
assert.equal(startsWithWords(opens(1, 1)), "Starts with 1 quick check, about a minute.");
assert.equal(startsWithWords(opens(3, 6.4)), "Starts with 3 quick checks, about 19 minutes.", "the minutes are what his own checks have taken");
assert.equal(startsWithWords(opens(2)), "Starts with 2 quick checks.", "with no minutes on the record none are guessed");
assert.equal(startsWithWords(opens(0, 4)), null);
assert.equal(startsWithWords({ opening: null, sitting: null }), null, "a sitting carried on opens with nothing");
assert.equal(startsWithWords(opens(1, 1, { name: "Midterm 2023" })), null, "no tutor while a paper runs");
assert.equal(startsWithWords(null), null);
assert.equal(checksDueWords(1, 0.4), "1 quick check due, about a minute.");
assert.equal(checksDueWords(2, 10.7), "2 quick checks due, about 21 minutes.");
assert.equal(checksDueWords(2), "2 quick checks due.");
assert.equal(checksDueWords(0, 5), null);
assert.equal(checkKicker(1), "A quick check, about a minute.");
assert.equal(checkKicker(3), "First of 3 quick checks, about 3 minutes.");

const paper = { target: "midterm-2", name: "Midterm 2023", path: null, minutes: 75, started_ms: 1 };
assert.equal(checksAlone({ checks_alone: 3, sitting: null }), 3);
assert.equal(checksAlone({ checks_alone: 0, sitting: null }), 0);
assert.equal(checksAlone({ checks_alone: 3, sitting: paper }), 0, "a paper is running");
assert.equal(checksAlone({ sitting: null }), 0, "an older runtime says nothing of them");
assert.equal(checksAlone({ checks_alone: null, sitting: null }), 0);
assert.equal(checksAlone(null), 0);


const due = (more = {}) => ({ checks_alone: 1, sitting: null, opening: { checks: 1 }, first_check: "What is $b$ in $2x^2 - 9x + 4$?", ...more });
assert.deepEqual(firstQuestion(due()), { text: "What is $b$ in $2x^2 - 9x + 4$?", meta: "A quick check, about a minute.", id: null });
assert.equal(firstQuestion(due({ first_check_id: "item-a" }))?.id, "item-a", "the record's ID for the check goes with it");
assert.equal(firstQuestion(due({ checks_alone: 3 }))?.meta, "First of 3 quick checks, about 3 minutes.");
assert.equal(firstQuestion(due({ first_check: null })), null, "with no stored question there is nothing to set");
assert.equal(firstQuestion(due({ first_check: "  " })), null);
assert.equal(firstQuestion(due({ opening: null })), null, "a sitting carried on does not open with the check");
assert.equal(firstQuestion(due({ sitting: { paper: "P" } })), null, "not while a timed paper runs");
assert.equal(firstQuestion(due({ checks_alone: null })), null, "not from a runtime that cannot pose checks alone");
assert.equal(firstQuestion(null), null);

const exam = (days_left) => ({ target: "t", title: "Midterm 2", date: null, day: null, days_left });

const { heldAnswerGoes } = await import("../src/render.ts");
const Q = "Two samples of 10 students have variances $s_1^2 = 4$ and $s_2^2 = 9$. What is their pooled variance?";
const held = (question = Q, id = null) => ({ question, id });
const after = (more) => ({ posed: undefined, task: null, taskUnseen: false, reply: "", ...more });
assert.equal(heldAnswerGoes(held(Q, "item-a"), after({ posed: "item-a", task: `Quick check 1: ${Q}` })), "answer", "the record says Home's check was posed, as Home asked it");
assert.equal(heldAnswerGoes(held(Q, "item-a"), after({ posed: "item-a", reply: `Quick check 1: ${Q}` })), "answer", "the page sees no task; the record and the reply say it is Home's");
assert.equal(
  heldAnswerGoes(held(Q, "item-a"), after({ posed: "item-a", task: "Quick check 1: Two samples of 8 have variances 1 and 4. What is their pooled variance?" })),
  "line",
  "Home's check, posed with a new problem the learner has not seen",
);
assert.equal(heldAnswerGoes(held(Q, "item-a"), after({ posed: "item-b", task: `Quick check 1: ${Q}` })), "line", "another check was posed, whatever its words");
assert.equal(heldAnswerGoes(held(Q, "item-a"), after({ posed: null, task: `Quick check 1: ${Q}` })), "line", "the record says none was posed");
assert.equal(heldAnswerGoes(held(), after({ task: `Quick check 1: ${Q}` })), "answer", "the open task is Home's question");
assert.equal(heldAnswerGoes(held(), after({ task: `Quick check 1:\n${Q.replace(/ /g, "  ")}` })), "answer", "spacing aside");
const otherNumbers = "Two samples of 10 students have variances $s_1^2 = 16$ and $s_2^2 = 25$. What is their pooled variance?";
assert.equal(heldAnswerGoes(held(), after({ task: `Quick check 1: ${otherNumbers}` })), "line", "the same template with other numbers is another check");
assert.equal(heldAnswerGoes(held(), after({ taskUnseen: true, reply: `Quick check 1: ${otherNumbers}` })), "line", "and in the reply, with the task unseen");
const derivative = "What is $\\frac{d}{dx}\\sin(x^2)$?";
const integral = "What is $\\int_0^1 x\\,dx$?";
assert.equal(heldAnswerGoes(held(derivative), after({ task: `Quick check 1: ${integral}` })), "line", "formula questions that share only \"what\" are different checks");
assert.equal(heldAnswerGoes(held(derivative), after({ taskUnseen: true, reply: `Quick check 1: ${integral}` })), "line");
assert.equal(heldAnswerGoes(held(), after({ task: "What is b in 2x² − 7x − 4 = 0?", reply: `Quick check 1: ${Q}` })), "line", "another task is open");
assert.equal(heldAnswerGoes(held(), after({ taskUnseen: true, reply: `Quick check 1: ${Q}` })), "unmarked", "the engine has not said; the reply posed Home's question");
assert.equal(heldAnswerGoes(held(), after({ taskUnseen: false, reply: `Quick check 1: ${Q}` })), "line", "the engine says no task is open");


const mark = (id, at, label = "") => ({ id, at, label, mark: "right", help: "none", cold: true, paper: null });
assert.equal(latestSkill([mark("a", "2026-11-16 09:00", "pooled variance"), mark("b", "2026-11-17 08:00", "margin of error")]), "margin of error");
assert.equal(latestSkill([]), null);
assert.equal(latestSkill([mark("a", "2026-10-29 09:00", "interval width"), mark("41:week6.clt", "2026-12-05 10:00", "The central limit theorem")]), "The central limit theorem", "the last thing worked on is named by the answers list alone");
assert.equal(latestSkill([mark("a", "2026-12-05 10:00", "  ")]), null);

assert.equal(nextUp({ next_up: { name: "When x-bar is normal", day: "2026-12-04" }, sitting: null }), "When x-bar is normal, from Fri 4 Dec");
assert.equal(nextUp({ next_up: { name: "When x-bar is normal", day: null }, sitting: null }), "When x-bar is normal");
assert.equal(nextUp({ next_up: null, sitting: null }), null, "nothing is named when the record has nothing due");
assert.equal(nextUp({ next_up: { name: "When x-bar is normal", day: null }, sitting: { name: "Midterm 2023" } }), null, "not while a paper runs");
assert.equal(nextUp(null), null);

const waits = (next_up, checks_due = 0) => ({ next_up, checks_due, sitting: null });
const block = { title: "Intervals", note: "z and t" };
assert.deepEqual(startsOn(waits({ name: "Width and n", day: null, block: "Intervals" }, 2), block), { next: "Intervals", where: "First: Width and n." });
assert.deepEqual(startsOn(waits({ name: "Mock final", day: null, block: "Mock final" }, 2), block), { next: "Mock final", where: "The whole paper, in one sitting." }, "a paper is never called a question from earlier");
assert.deepEqual(startsOn(waits({ name: "Width and n", day: "2026-12-04", block: null }), null), { next: "Width and n", where: "First, from Fri 4 Dec. Or say what else this session is about." }, "with no block left, what is next in line is still named");
assert.deepEqual(startsOn(waits(null, 2), block), { next: "Intervals", where: "First: a question from earlier." });
assert.deepEqual(startsOn(waits(null), block), { next: "Intervals", where: "z and t" });
assert.equal(startsOn(waits(null), null), null);

const day = new Date(2026, 10, 17, 12);
const at = (daysAgo) => new Date(2026, 10, 17 - daysAgo, 9).getTime();
assert.equal(openedDay(at(0), day), "today");
assert.equal(openedDay(at(1), day), "yesterday");
const course = (checks_due, days, can) => ({ checks_due, exam: days === null ? null : exam(days), can_count_today: can });
assert.equal(courseFact(course(2, 10, 1), at(1), false, day), "2 quick checks due", "another course leads with its checks");
assert.equal(courseFact(course(2, 10, 1), at(1), true, day), "Midterm 2 in 10 days", "the offered course leaves its checks to the cue");
assert.equal(courseFact({ ...course(2, 10, 1), sitting: { name: "Midterm 2023" } }, at(1), false, day), "Midterm 2 in 10 days", "no checks are said due while a paper runs there");
assert.equal(courseFact(course(0, 20, 3), at(1), false, day), "3 can count today", "an exam past two weeks gives way");
assert.equal(courseFact(course(0, null, 0), at(1), false, day), "studied yesterday");
assert.equal(courseFact(course(0, null, 0), null, false, day), "not studied yet");
assert.equal(courseFact(null, null, false, day), "not studied yet");

assert.equal(dueWords({ checks_due: 2, pace_minutes: 3 }), "2 quick checks due, about 6 minutes.");
assert.equal(dueWords({ checks_due: 2 }), "2 quick checks due.");
assert.equal(dueWords({ checks_due: null }), null);
assert.equal(dueWords({ checks_due: 0, pace_minutes: 3 }), null);
assert.equal(dueWords({ checks_due: 1, pace_minutes: 3, sitting: { name: "Midterm 2023" } }), null, "nothing is said due while a paper runs");

const unchecked = { never_passed: 12, fit: 2, cannot: ["Pooled variance", "Sign of b", "Margin of error", "Width and n", "The t test"] };
assert.equal(
  uncheckedWords({ unchecked, sitting: null }),
  "12 items not yet checked on your own. At this sitting's length 2 can be before the test and 5 cannot: Pooled variance, Sign of b, Margin of error and 2 more.",
);
assert.equal(
  uncheckedWords({ unchecked: { never_passed: 1, fit: 0, cannot: ["Sign of b"] }, sitting: null }),
  "1 item not yet checked on your own. At this sitting's length 0 can be before the test and 1 cannot: Sign of b.",
);
assert.equal(uncheckedWords({ unchecked: null, sitting: null }), null);
assert.equal(uncheckedWords({ unchecked: { never_passed: 3, fit: 3, cannot: [] }, sitting: null }), null, "when all fit nothing is said");
assert.equal(uncheckedWords(null), null);

console.log("next checks passed");
