import assert from "node:assert/strict";
import { registerHooks } from "node:module";

const inline = (code) => ({ url: `data:text/javascript,${encodeURIComponent(code)}`, shortCircuit: true });
registerHooks({
  resolve(name, context, next) {
    if (name === "./render") return inline("export const hasTask = (reply) => /\\*\\*(task|check)\\b/i.test(reply); export const poses = (reply, task) => reply.includes(task);");
    try {
      return next(name, context);
    } catch (error) {
      if (name.startsWith(".") && !name.endsWith(".ts")) return next(`${name}.ts`, context);
      throw error;
    }
  },
});
const { emptySession, fromMemory, lookedAt, reduce, sourceOf } = await import("../src/lesson.ts");
const { openTaskOf } = await import("../src/openTask.ts");

const heard = (state, ...events) => events.reduce((now, event) => reduce(now, { type: "event", event }), state);
const turnsOf = (state) => (state.live ? [...state.earlier, state.live] : state.earlier);
const taskNow = (state) => openTaskOf(state, turnsOf(state));
const ended = { type: "turn_ended", ok: true, interrupted: false, error: null };
const talked = heard(reduce(emptySession, { type: "sent", turn: { learner: "Round 1", ms: 1 } }), { type: "turn_started" }, { type: "text_done", text: "Rounds and rounds." }, ended, { type: "open_task", task: null, posed: false, fallback: true });
const words = "**Check.** A sample of 25 has mean 8.2. Give the 95% interval for the mean.";
const streaming = heard(reduce(talked, { type: "sent", turn: { learner: "Check me now", ms: 2 } }), { type: "turn_started" }, { type: "text_done", text: words });
let kept = lookedAt(taskNow(streaming), null);
const done = heard(streaming, ended);
kept = lookedAt(taskNow(done), kept);
const flagged = heard(done, { type: "open_task", task: words, posed: true, check: true });
const check = taskNow(flagged);
assert.equal(check?.check, true);
assert.equal(fromMemory(check, kept), true, "a check whose flag came after its words lost From memory to a picture left beside while it streamed");
assert.equal(sourceOf(check, kept), "closed", "a check whose flag came after its words counted a look made before it was known to be a check");
const practice = taskNow(heard(done, { type: "open_task", task: words, posed: true }));
assert.equal(sourceOf(practice, lookedAt(practice, kept)), "peeked", "a practice task known as one counts what is open beside it");
const unrecorded = heard(reduce(emptySession, { type: "sent", turn: { learner: "Go", ms: 1 } }), { type: "turn_started" }, { type: "text_done", text: "**Task.** Find b." }, ended);
const plain = taskNow(unrecorded);
assert.equal(sourceOf(plain, lookedAt(plain, null)), "peeked", "with no record to say otherwise, a task whose reply has ended is known by its words");

console.log("open task: a look counts only against a task whose kind is known");
