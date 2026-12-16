import assert from "node:assert/strict";

const { scaled, setClock } = await import("../src/clock.ts");

assert.equal(scaled(2000), 2000, "before any config, a timer keeps its length");
setClock(undefined);
assert.equal(scaled(12_000), 12_000, "a config with no clock, as a normal launch sends, keeps every timer");
setClock(1);
assert.equal(scaled(2000), 2000);
for (const odd of [0, -1, 2, Number.NaN, Infinity, "0.2", null]) {
  setClock(odd);
  assert.equal(scaled(2000), 2000, String(odd));
}
setClock(0.2);
assert.equal(scaled(12_000), 2400);
assert.equal(scaled(2000), 400);
assert.equal(scaled(1000), 300, "a scaled timer keeps a floor");
assert.equal(scaled(200), 200, "a timer under the floor is not lengthened");
setClock(1);
assert.equal(scaled(12_000), 12_000);
console.log("clock: ok");
