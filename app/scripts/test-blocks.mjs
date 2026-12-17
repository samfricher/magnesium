import assert from "node:assert/strict";

const { keptCount } = await import("../src/blocks.ts");

const p = (words) => `<p>${words}</p>`;
assert.equal(keptCount(undefined, [p("a")], 0), 0, "nothing drawn yet keeps nothing");
assert.equal(keptCount([p("a"), p("b")], [p("a"), p("b"), p("c")], 2), 2, "blocks that read the same stay where they are");
assert.equal(keptCount([p("a"), p("b")], [p("a"), p("b more")], 2), 1, "the block still being written is drawn again");
assert.equal(keptCount([p("a"), p("b")], [p("a changed"), p("b")], 2), 0, "a change at the top redraws all below it");
assert.equal(keptCount([p("a"), p("b"), p("c")], [p("a")], 3), 1, "a shorter reply keeps what still matches");
assert.equal(keptCount([p("a"), p("b")], [p("a"), p("b")], 3), 0, "a page whose blocks were changed by other code is drawn afresh");
assert.equal(keptCount([p("a"), p("b")], [p("a"), p("b")], 2), 2);

console.log("blocks: ok");
