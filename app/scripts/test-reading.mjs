import assert from "node:assert/strict";
import "./resolve-ts.mjs";

const { readingSpot } = await import("../src/reading.ts");

const lesson = () => {
  const boxed = (from, height, more) => ({ from, height, isConnected: true, ...more });
  const rect = (el) => ({ getBoundingClientRect: () => ({ top: el.from - view.at, bottom: el.from + el.height - view.at }) });
  const view = {
    clientHeight: 500,
    scrollHeight: 0,
    at: 0,
    get scrollTop() {
      return this.at;
    },
    set scrollTop(top) {
      this.at = Math.max(0, Math.min(top, this.foot()));
    },
    foot: () => view.scrollHeight - view.clientHeight,
    getBoundingClientRect: () => ({ top: 0 }),
    querySelectorAll: () => turns,
  };
  const turns = [];
  const add = (height, at = turns.length) => {
    const piece = boxed(0, height);
    const turn = boxed(0, height, { dataset: { ms: String(100 * (turns.length + 1)) }, querySelectorAll: () => [piece] });
    turns.splice(at, 0, Object.assign(turn, rect(turn), { piece: Object.assign(piece, rect(piece)) }));
    lay();
  };
  const lay = () => {
    let from = 0;
    for (const turn of turns) {
      turn.from = turn.piece.from = from;
      turn.height = turn.piece.height;
      from += turn.height;
    }
    view.scrollHeight = from;
  };
  add(600);
  add(400);
  const spot = readingSpot(() => view);
  spot.settle();
  return {
    view,
    spot,
    scroll: (by) => ((view.at += by), spot.scrolled()),
    grow: (by, turn = 1) => ((turns[turn].piece.height += by), lay(), spot.settle()),
    before: (height) => (add(height, 0), spot.settle()),
  };
};

{
  const { view, scroll, grow } = lesson();
  grow(60);
  assert.equal(view.at, view.foot(), "the page follows what is written");
  scroll(-200);
  grow(60);
  assert.equal(view.at, 360, "a reader who scrolls up is left there");
  scroll(view.foot() - view.at);
  grow(60);
  assert.equal(view.at, view.foot(), "one who comes back to the foot is followed again");
}

{
  const { view, grow } = lesson();
  view.at -= 120;
  grow(60);
  assert.equal(view.at, 380, "a reader who scrolls as the page grows is left there too");
}

{
  const { view, scroll, before } = lesson();
  scroll(-200);
  before(700);
  assert.equal(view.at, 1000, "older turns that arrive above do not move what is being read");
}

{
  const { view, spot, scroll } = lesson();
  scroll(-200);
  const kept = spot.reader(view);
  spot.restore({ fromFoot: 0, words: null });
  assert.equal(view.at, view.foot());
  spot.restore(kept);
  assert.equal(view.at, 300, "a lesson opens again at the words it was left at");
}

console.log("the reader's place: ok");
