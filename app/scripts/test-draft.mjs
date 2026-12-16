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
const stored = new Map();
globalThis.window = {
  localStorage: { getItem: (key) => stored.get(key) ?? null, setItem: (key, value) => stored.set(key, value) },
  setTimeout: () => 0,
  clearTimeout: () => {},
  addEventListener: () => {},
};
const { holdsWords, keptAmong, markedSince, marksSoFar, NO_DRAFT, onTheLine, readDraft, readSent, sameDraft, together } = await import("../src/draft.ts");
const { emptySession, reduce, sentWords, unanswered } = await import("../src/lesson.ts");

const draft = (more = {}) => ({ ...NO_DRAFT, ...more });
const answer = draft({ text: "the mean is", field: "\\frac{1}{2}", files: ["a.png"], confidence: "unsure" });

assert.equal(holdsWords(NO_DRAFT), false);
assert.equal(holdsWords(draft({ text: " $$ " })), false);
for (const more of [{ text: "x" }, { field: "x" }, { files: ["a.png"] }, { quote: "a passage" }]) assert.equal(holdsWords(draft(more)), true, JSON.stringify(more));

assert.deepEqual(readDraft(JSON.parse(JSON.stringify(answer))), answer, "a kept draft comes back whole");
assert.deepEqual(readDraft("from an older window"), draft({ text: "from an older window" }));
assert.deepEqual(readDraft({ text: 3, field: "  ", files: "no", confidence: "certain" }), NO_DRAFT);
assert.equal(readDraft(undefined), NO_DRAFT);

assert.deepEqual(together(answer, NO_DRAFT), answer, "nothing else was typed: the words, the maths field, the files and how sure are as they were");
assert.deepEqual(together(NO_DRAFT, answer), answer);
assert.deepEqual(
  together(answer, draft({ text: "and then", files: ["a.png", "b.png"] })),
  draft({ text: "the mean is $\\frac{1}{2}$\nand then", files: ["a.png", "b.png"], confidence: "unsure" }),
  "words typed since stand after the ones that came back, and no file is there twice",
);
assert.deepEqual(
  together(draft({ text: "first" }), draft({ field: "x^2", confidence: "sure" })),
  draft({ text: "first", field: "x^2", confidence: "sure" }),
  "the field the learner has open stays open, after the words that came back",
);
assert.deepEqual(
  together(draft({ text: "why?", quote: "one" }), draft({ text: "and this?", quote: "two" })),
  draft({ text: "why?\n\n> two\n\nand this?", quote: "one" }),
  "two passages are both kept",
);
assert.equal(together(draft({ text: "a", asTyped: true }), draft({ text: "b" })).asTyped, true, "words sent as typed are not read as maths because something was added");
assert.deepEqual(onTheLine(draft({ field: "\\frac{1}{\\placeholder{}}" })), draft({ text: "$\\frac{1}{\\square }$" }));
assert.equal(sameDraft(answer, { ...answer, files: ["a.png"] }), true);
assert.equal(sameDraft(answer, { ...answer, confidence: null }), false);

const at = Date.parse("2026-12-15T09:41:30");
const sent = { role: "answer", learner: "x = 2", ms: at, draft: draft({ text: "x = 2" }), marks: ["a1:task.d1"] };
assert.deepEqual(readSent(JSON.parse(JSON.stringify(sent))), sent);
assert.equal(readSent({ ...sent, role: "other" }), null);
assert.equal(readSent({ ...sent, draft: NO_DRAFT }), null, "a message with nothing to give back is not waited for");
assert.equal(keptAmong(sent, [{ learner: "x = 2", ms: at - 1 }]), false, "the same words said before are another message");
assert.equal(keptAmong(sent, [{ learner: "x = 2 ", ms: at + 4000 }]), true);
assert.equal(keptAmong(sent, [{ learner: "why?", ms: at + 4000 }]), false);

const mark = (id, when, more = {}) => ({ id, at: when, record: true, ...more });
const earlier = [mark("a0:task.d0", "2026-12-15 09:38"), mark("a1:task.d1", "2026-12-15 09:41")];
assert.deepEqual(marksSoFar(earlier, at), ["a1:task.d1"], "only a mark of the same minute could be taken for this answer's");
assert.equal(markedSince(sent, earlier), false, "the mark of the answer before it, in the same minute, is not its mark");
assert.equal(markedSince(sent, [...earlier, mark("a2:task.d1", "2026-12-15 09:41")]), true);
assert.equal(markedSince(sent, [...earlier, mark("a2:task.d1", "2026-12-15 09:40")]), false);
assert.equal(markedSince(sent, [mark("a2:task.d1", "2026-12-15 09:42", { record: false })]), false);

assert.equal(unanswered({ ok: false, interrupted: false }, false), true);
assert.equal(unanswered({ ok: false, interrupted: false }, true), false, "a reply that broke off after its first words was an answer, and the lesson keeps it");
assert.equal(unanswered({ ok: false, interrupted: true }, false), false, "a reply the learner stopped is kept, and nothing comes back");
assert.equal(unanswered({ ok: true, interrupted: false }, false), false);

{
  const said = (state) => [...state.earlier.map((turn) => turn.learner), ...(state.live ? [state.live.learner] : [])];
  let state = reduce(emptySession, { type: "sent", shown: "start", now: 1 });
  state = reduce(state, { type: "event", event: { type: "text_done", text: "Hello." } });
  state = reduce(state, { type: "sent", shown: "x = 2", now: 2 });
  assert.deepEqual(said(reduce(state, { type: "unsent", ms: 2 })), ["start"], "a message that comes back leaves the page");
  const next = reduce(reduce(state, { type: "event", event: { type: "turn_ended", ok: false, interrupted: false, error: null } }), { type: "sent", shown: "why?", now: 3 });
  assert.deepEqual(said(reduce(next, { type: "unsent", ms: 2 })), ["start", "why?"], "also when another message has gone since, which stays");
  const picked = reduce(state, { type: "picked", shown: "the second", now: 4 });
  assert.deepEqual(said(reduce(picked, { type: "unsent", ms: 2 })), ["start"], "with what was picked in its reply");
  assert.equal(reduce(state, { type: "unsent", ms: 9 }), state);
}

const line = (more = {}) => ({ role: "answer", text: "", files: [], quote: null, confidence: "sure", source: "closed", taskOpen: true, besideTask: true, ...more });
for (const role of ["answer", "line"])
  for (const text of ["I don't know", "I don’t know.", "idk", "Hint", "can I have a hint?", "I’m lost", "no idea", "No idea!", "skip", "?", "??", "I'm stuck", "I’M STUCK.", "i am stuck"])
    assert.deepEqual(sentWords(line({ role, text })), { text, signals: role === "line" ? { source: "closed", line: true } : { source: "closed" } }, `${role}: ${text} asks for help, however it is typed, and is not called an answer`);
assert.equal(sentWords(line({ text: "I don't know the mean but x = 2" })).signals.answer, true);
for (const text of ["x = 2", "2", "is it 2?", "/help", "skip to b: x = 2", "...", "stuck at x = 2"]) assert.equal(sentWords(line({ text })).signals.answer, true, `${text} is an answer`);
{
  const { HELP, asksForHelp } = await import("../src/help.ts");
  const { rebuild } = await import("../src/rebuild.ts");
  for (const words of Object.values(HELP)) assert.equal(asksForHelp(words), true, `${words}, sent from Stuck, asks for help`);
  const saved = (learner) => ({ session: "s", ms: 1, learner, tutor: "ok", interrupted: false });
  assert.deepEqual(["no idea", "skip", "?", "I'm stuck"].map((words) => rebuild([saved(words)], null, "s")[0].said), ["help", "help", "help", "help"], "a lesson shown again reads help words as the window sent them");
}
assert.equal(sentWords(line({ text: "I don't know", files: ["work.png"] })).signals.answer, true, "with working beside it there is something to mark");

const { keepPlace, movePlace, placeKey, placeOf } = await import("../src/prefs.ts");
stored.set("mg.place", JSON.stringify({ by: { "/a#s": { draft: "typed in an older window", answerDraft: "an answer", seenMs: 5 } } }));
const key = placeKey("/a", "s", "t");
assert.deepEqual(placeOf(key).line, draft({ text: "typed in an older window" }));
assert.deepEqual(placeOf(key).answer, draft({ text: "an answer" }));
assert.equal(placeOf(key).sent, null);
keepPlace(key, { answer, sent });
keepPlace(key, { fromFoot: 12 });
assert.deepEqual(placeOf(key).answer, answer);
assert.deepEqual(placeOf(key).sent, sent);
assert.deepEqual(placeOf(key).line, draft({ text: "typed in an older window" }), "what an older window kept is not dropped by the first thing written");
const first = placeKey("/a", null, "t");
keepPlace(first, { sent });
movePlace(first, placeKey("/a", "s2", "t"));
assert.deepEqual(placeOf(placeKey("/a", "s2", "t")).sent, sent, "the message on its way goes with the session when it gets its name");
console.log("what is typed, sent and brought back: ok");

{
  const { NONE_WAITING, nextToGo, reached, waits } = await import("../src/sendQueue.ts");
  const program = { buffer: null, saved: [], busy: false };
  const send = (words) => {
    program.buffer = words;
    program.busy = true;
  };
  const replyEnds = () => {
    program.saved.push(program.buffer);
    program.buffer = null;
    program.busy = false;
  };
  const typed = { card: "x = 2", line: "why n - 1?" };
  let waiting = NONE_WAITING;
  send("first message");
  waiting = waits(waiting, "card", true);
  waiting = waits(waiting, "line", true);
  waiting = waits(waiting, "card", true);
  assert.deepEqual(waiting.boxes, ["card", "line"], "one queue for the lesson, in the order the boxes asked");
  const release = () => {
    const { waiting: next, box } = nextToGo(waiting, () => !program.busy);
    waiting = next;
    if (box) send(typed[box]);
    if (program.busy) waiting = reached(waiting);
    return box;
  };
  assert.equal(release(), null, "nothing goes while the tutor replies");
  replyEnds();
  assert.equal(release(), "card");
  assert.equal(release(), null, "the second waits for the reply to the first");
  replyEnds();
  assert.equal(release(), "line");
  replyEnds();
  assert.deepEqual(program.saved, ["first message", "x = 2", "why n - 1?"], "every word reaches the saved lesson");
  const held = waits(waits(NONE_WAITING, "card", true), "line", true);
  assert.deepEqual(waits(held, "card", false).boxes, ["line"], "a box that takes its message back leaves the queue");
  assert.equal(nextToGo(held, (box) => box === "line").box, null, "the first in the queue goes first, even when only the other could");
  const going = nextToGo(held, () => true).waiting;
  assert.equal(nextToGo(going, () => true).box, null, "one at a time until the first has reached the tutor");
  assert.equal(nextToGo(reached(going), () => true).box, "line");
}
console.log("one queue for both boxes: ok");
