import assert from "node:assert/strict";

const { readingSpot } = await import("../src/reading.ts");

let frames = [];
globalThis.requestAnimationFrame = (run) => frames.push(run);
const frame = () => frames.splice(0).forEach((run) => run());

const page = { classList: { contains: () => false }, children: [] };
const view = {
  clientHeight: 500,
  scrollHeight: 1000,
  at: 0,
  get scrollTop() {
    return this.at;
  },
  set scrollTop(top) {
    this.at = Math.max(0, Math.min(top, this.scrollHeight - this.clientHeight));
  },
  getBoundingClientRect: () => ({ top: 0 }),
};
const spot = readingSpot(() => view, () => page);
const foot = () => view.scrollHeight - view.clientHeight;
const browserMoves = (by) => (view.at += by);

spot.settle();
assert.equal(view.at, foot(), "the page follows the foot");

spot.wrote();
frame();
spot.wrote();
frame();
browserMoves(-30);
spot.settle();
assert.equal(view.at, foot(), "an earlier keystroke's frames do not end a later one's hold");

frame();
browserMoves(-30);
spot.settle();
assert.equal(view.at, foot() - 30, "once the writing has rested, a move is the reader's own");

spot.wrote();
browserMoves(-30);
spot.settle();
assert.equal(view.at, foot() - 60, "writing does not pull back a reader who has scrolled away");

console.log("the reader's place while writing: every case passed");
