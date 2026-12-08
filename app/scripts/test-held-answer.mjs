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
const { CHECKS_WORDS, emptySession, reduce } = await import("../src/lesson.ts");
const { becameTurn, giveToLine, heldTurn, hold, turnKey, withHeld } = await import("../src/heldAnswer.ts");

const ONE_MILLISECOND = 1_796_749_773_743;
const said = (session) => [...session.earlier, ...(session.live ? [{ ms: session.live.since, learner: session.live.learner, held: session.live.held }] : [])];
const count = (turns, words) => turns.filter((turn) => turn.learner === words).length;

const held = hold({ words: " 0.75 ", question: "What is 3/4 as a decimal?", id: null }, ONE_MILLISECOND);
assert.equal(held.words, "0.75");

let session = reduce(emptySession, { type: "opened", turns: [] });
session = reduce(session, { type: "sent", shown: CHECKS_WORDS, now: ONE_MILLISECOND, said: "opening" });
assert.equal(session.live.since, held.ms, "the order under test: the opening is stamped in the millisecond the answer was handed over");
assert.equal(becameTurn(held, session), false, "the opening is not the answer from Home, whatever millisecond it carries");
assert.equal(count(withHeld(said(session), held, session), "0.75"), 1, "the answer is still drawn, waiting, under the opening");

session = reduce(session, { type: "sent", shown: held.words, now: ONE_MILLISECOND, said: "answer", held: held.key });
assert.equal(becameTurn(held, session), true, "the turn sent for the answer carries its key");
assert.equal(count(withHeld(said(session), held, session), "0.75"), 1, "once it is a turn it is drawn once, not also as the waiting copy");
assert.equal(turnKey(heldTurn(held), 1), turnKey(said(session)[1], 1), "the waiting copy and the turn it becomes are drawn under one key");
assert.equal(session.earlier[0].held, undefined);
assert.notEqual(turnKey(said(session)[0], 0), turnKey(said(session)[1], 1));

session = reduce(session, { type: "sent", shown: "next words", now: ONE_MILLISECOND + 5, said: "talk" });
assert.equal(becameTurn(held, session), true, "it is still that turn after later turns");

const other = hold({ words: "0.75", question: "What is 3/4 as a decimal?", id: null }, ONE_MILLISECOND);
assert.notEqual(other.key, held.key, "two answers handed over in one millisecond are two answers");
assert.equal(becameTurn(other, session), false);

const line = (text) => ({
  text,
  holds() {
    return this.text.trim() !== "";
  },
  write(chars) {
    this.text += chars;
  },
});
assert.equal(giveToLine(held, null, 0, 20), "no-line", "with no line on the page the answer stays held");
assert.equal(giveToLine(held, null, 99, 20), "no-line", "however long it has waited");
const empty = line("");
assert.equal(giveToLine(held, empty, 0, 20), "given");
assert.equal(empty.text, "0.75");
const going = line("words about to be sent");
assert.equal(giveToLine(held, going, 0, 20), "wait", "words on the line get a moment to go first");
assert.equal(going.text, "words about to be sent");
going.text = "";
assert.equal(giveToLine(held, going, 3, 20), "given");
assert.equal(going.text, "0.75");
const staying = line("a draft");
assert.equal(giveToLine(held, staying, 20, 20), "given", "a draft that stays is added to, after a space");
assert.equal(staying.text, "a draft 0.75");

console.log("Home's held answer: every case passed");
