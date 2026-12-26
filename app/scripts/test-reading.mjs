import assert from "node:assert/strict";
import "./resolve-ts.mjs";

const { readingSpot } = await import("../src/reading.ts");

let frames = [];
globalThis.requestAnimationFrame = (run) => frames.push(run);
const frame = () => frames.splice(0).forEach((run) => run());

const section = { classList: { contains: () => false }, children: [] };
const lesson = () => {
  const view = {
    clientWidth: 700,
    clientHeight: 500,
    scrollHeight: 1000,
    at: 0,
    get scrollTop() {
      return this.at;
    },
    set scrollTop(top) {
      this.at = Math.max(0, Math.min(top, this.foot()));
    },
    foot: () => view.scrollHeight - view.clientHeight,
    getBoundingClientRect: () => ({ top: 0 }),
  };
  const spot = readingSpot(() => view, () => section);
  spot.settle();
  const scroll = (by) => {
    view.at += by;
    spot.scrolled();
  };
  const grow = (by) => {
    view.scrollHeight += by;
    spot.settle();
  };
  return { view, spot, scroll, grow };
};

{
  const { view, spot, scroll, grow } = lesson();
  grow(60);
  assert.equal(view.at, view.foot(), "the page follows what is written");
  scroll(-200);
  grow(60);
  assert.equal(view.at, 360, "a reader who scrolls up is left there");
  scroll(256);
  spot.settle();
  assert.equal(view.at, 616, "one who scrolls back near the foot is not pulled the last few pixels");
  grow(60);
  assert.equal(view.at, view.foot(), "but is followed again once more comes");
}

{
  const { view, spot } = lesson();
  spot.wrote();
  frame();
  spot.wrote();
  frame();
  view.at -= 30;
  spot.settle();
  assert.equal(view.at, view.foot(), "a move the browser makes while the learner types is taken back");
  frame();
  view.at -= 30;
  spot.settle();
  assert.equal(view.at, view.foot() - 30, "once the typing has rested, a move is the reader's own");
}

{
  const { view, spot } = lesson();
  view.clientWidth += 200;
  view.scrollHeight -= 40;
  view.scrollTop = view.at;
  view.scrollHeight += 14;
  spot.scrolled();
  assert.equal(view.at, view.foot(), "a window made wider keeps a reader at the foot there");
}

{
  const { view, scroll } = lesson();
  view.scrollHeight -= 0.6;
  scroll(-60);
  assert.equal(view.at, 440, "a reader who leaves the foot as the page gets a hair shorter is not pulled back");
}

console.log("the reader's place while writing: every case passed");
