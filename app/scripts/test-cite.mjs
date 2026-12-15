import assert from "node:assert/strict";
const { citedIn } = await import("../src/cite.ts");
const { sourceRef } = await import("../src/sources.ts");

const page = ["The standard er", "ror of the ", "mean", " is s/√n.", "A sec-", "ond line about the coe\ufb03cient."];

const whole = citedIn(page, "standard error of the mean");
assert.deepEqual(whole, { first: { piece: 0, from: 4, to: 5 }, last: { piece: 2, from: 3, to: 4 }, words: 5, whole: true });

const cased = citedIn(page, "  Standard   ERROR of  the mean ");
assert.equal(cased?.whole, true);

const ligature = citedIn(page, "the coefficient");
assert.deepEqual([ligature?.first.piece, ligature?.last.piece, ligature?.whole], [5, 5, true]);
assert.deepEqual(ligature?.last, { piece: 5, from: 27, to: 28 });

const partly = citedIn(page, "we call it the standard error of the mean, roughly");
assert.equal(partly?.whole, false);
assert.equal(partly?.words, 6);
assert.deepEqual(partly?.first, { piece: 0, from: 0, to: 1 });
assert.deepEqual(partly?.last, { piece: 2, from: 3, to: 4 });
assert.equal(citedIn(page, "second line")?.whole, true);

assert.equal(citedIn(page, "nothing like this here"), null);
assert.equal(citedIn(page, "mean")?.whole, true);
assert.deepEqual(sourceRef("Study/a%23b.pdf#page=2")?.path, "Study/a#b.pdf");
assert.deepEqual(sourceRef("Study/a#b.pdf#page=2"), { path: "Study/a#b.pdf", page: 2, find: null });
assert.equal(citedIn(page, "a wholly different of phrase"), null);
assert.equal(citedIn(page, "   "), null);
assert.equal(citedIn([], "standard error"), null);

assert.deepEqual(sourceRef("Study/stats/week4.pdf#page=12"), { path: "Study/stats/week4.pdf", page: 12, find: null });
assert.deepEqual(sourceRef("Study/stats/week4.pdf#page=12&q=standard+error+of+the+mean"), { path: "Study/stats/week4.pdf", page: 12, find: "standard error of the mean" });
assert.deepEqual(sourceRef("Study/stats/week4.pdf#q=standard%20error&page=3"), { path: "Study/stats/week4.pdf", page: 3, find: "standard error" });
assert.deepEqual(sourceRef("Study/stats/week4.pdf#page=2&q="), { path: "Study/stats/week4.pdf", page: 2, find: null });
assert.deepEqual(sourceRef("labs/State.hs#q=runState"), { path: "labs/State.hs", page: null, find: "runState" });
assert.equal(sourceRef("labs/build.sh"), null);
assert.equal(sourceRef("notes.md#q=" + "x".repeat(400))?.find?.length, 300);
const inside = ["The covariance of X and Y, then the variance of X."];
assert.deepEqual(citedIn(inside, "variance")?.first, { piece: 0, from: 36, to: 37 });
assert.deepEqual(citedIn(inside, "the variance of X")?.first, { piece: 0, from: 32, to: 33 });
assert.deepEqual(citedIn(["the variances first, the variance second"], "variance")?.first, { piece: 0, from: 25, to: 26 });
assert.deepEqual(citedIn(["the variances only"], "variance")?.first, { piece: 0, from: 4, to: 5 });
assert.deepEqual(citedIn(["covariances and invariance"], "variance")?.first, { piece: 0, from: 2, to: 3 });
assert.deepEqual(citedIn(["thestandarderrorofthemean"], "standard error")?.first, { piece: 0, from: 3, to: 4 });
assert.deepEqual(citedIn(["a co", "variance and a var", "iance"], "variance")?.first, { piece: 1, from: 15, to: 16 });
console.log("cite: ok");
