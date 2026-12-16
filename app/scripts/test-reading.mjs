import assert from "node:assert/strict";

const { readingSpot } = await import("../src/reading.ts");

let frames = [];
globalThis.requestAnimationFrame = (run) => frames.push(run);
const frame = () => frames.splice(0).forEach((run) => run());

const page = { classList: { contains: () => false }, children: [] };
const view = {
  clientWidth: 700,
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

const another = () => Object.defineProperties({}, { ...Object.getOwnPropertyDescriptors(view), scrollHeight: { value: 1000, writable: true }, at: { value: 0, writable: true } });
const footOf = (shown) => shown.scrollHeight - shown.clientHeight;

const shrinking = another();
const held = readingSpot(() => shrinking, () => page);
held.settle();
shrinking.clientWidth += 200;
shrinking.scrollHeight -= 40;
shrinking.scrollTop = shrinking.at;
shrinking.scrollHeight += 14;
held.scrolled();
assert.equal(shrinking.at, footOf(shrinking), "a page that shrinks as the window widens keeps a reader at the foot there");
shrinking.scrollHeight += 60;
held.settle();
assert.equal(shrinking.at, footOf(shrinking), "and keeps following what comes after");
shrinking.clientHeight += 80;
shrinking.scrollTop = shrinking.at;
shrinking.scrollHeight += 14;
held.scrolled();
assert.equal(shrinking.at, footOf(shrinking), "so does a window that only grows taller");

const leaving = another();
const left = readingSpot(() => leaving, () => page);
left.settle();
leaving.scrollHeight -= 0.6;
leaving.at -= 60;
left.scrolled();
assert.equal(leaving.at, 440, "a reader who scrolls up as the page gets a little shorter stays where they went");
leaving.scrollHeight += 60;
left.settle();
assert.equal(leaving.at, 440, "and is left there when more comes");

const returning = another();
const back = readingSpot(() => returning, () => page);
const readerMoves = (by) => {
  returning.at += by;
  back.scrolled();
};
back.settle();
readerMoves(-200);
readerMoves(197);
assert.equal(returning.at, footOf(returning) - 3, "a reader scrolling back near the foot is not pulled the last few pixels");
for (let n = 0; n < 3; n++) back.settle();
assert.equal(returning.at, footOf(returning) - 3, "nor by the page settling again with nothing changed");
readerMoves(-2);
back.settle();
assert.equal(returning.at, footOf(returning) - 5, "nor when they move a little up");
readerMoves(3);
back.settle();
assert.equal(returning.at, footOf(returning) - 2, "or a little down");
returning.scrollHeight += 60;
back.settle();
assert.equal(returning.at, footOf(returning), "but is followed again once more comes");

readerMoves(-200);
readerMoves(196);
back.settle();
assert.equal(returning.at, footOf(returning) - 4, "a reader can rest near the foot again");
back.follow();
back.settle();
assert.equal(returning.at, footOf(returning), "and is taken to the foot when the page is told to follow");

readerMoves(-200);
readerMoves(196);
returning.clientWidth += 200;
returning.scrollHeight -= 40;
returning.scrollTop = returning.at;
returning.scrollHeight += 40;
back.scrolled();
assert.equal(returning.at, footOf(returning), "a resize that leaves the page as long as it was takes a resting reader to the foot");

readerMoves(-200);
readerMoves(196);
readerMoves(-30);
returning.scrollHeight += 60;
back.settle();
assert.equal(returning.at, footOf(returning) - 94, "a reader who rests near the foot and then scrolls away is left there");

readerMoves(90);
back.wrote();
returning.at -= 30;
back.settle();
assert.equal(returning.at, footOf(returning), "writing still pulls a resting reader back from a move the browser made");

console.log("the reader's place while writing: every case passed");
