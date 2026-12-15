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

const { joinCopied, quotable } = await import("../src/selection.ts");
const { splitQuote, withQuote } = await import("../src/lesson.ts");

assert.equal(quotable("  a   b\n c "), "a b c");

const plain = quotable("word ".repeat(150));
assert.ok(plain.endsWith("…"));
assert.ok(plain.length <= 601);

const inline = quotable(`${"x ".repeat(285)}$a + b + c + d + e + f + g + h + i + j + k + l$ and more ${"y ".repeat(40)}`);
assert.ok(inline.endsWith("…"));
assert.equal(inline.includes("$"), false, "a cut inside a formula stops before it");

const display = quotable(`${"x ".repeat(284)}$$a + b + c + d + e + f + g + h + i + j + k + l$$ and more ${"y ".repeat(40)}`);
assert.equal(display.includes("$"), false, "a cut inside a display formula stops before it");

const whole = quotable(`${"x ".repeat(200)}$t^*$ ${"y ".repeat(200)}`);
assert.ok(whole.includes("$t^*$"), "a formula before the cut is kept whole");

const price = quotable(`A ticket costs $5 at the door. ${"and then some more words ".repeat(40)}`);
assert.ok(price.startsWith("A ticket costs $5 at the door. and then"), `a dollar amount is not a formula: ${price.slice(0, 60)}`);
assert.ok(price.length > 500);

assert.deepEqual(splitQuote(withQuote("falls because $t^*$ falls", "Why?")), { quote: "falls because $t^*$ falls", text: "Why?" });

const words = (text) => ({ kind: "words", text });
const inlineTex = { kind: "maths", text: "\\frac{1}{2}" };
const block = { kind: "block" };
assert.equal(joinCopied([words("The half is "), inlineTex, words(", so")]), "The half is $\\frac{1}{2}$, so", "a formula keeps the spacing around it");
assert.equal(joinCopied([block, words("One."), block, block, words("Two."), block]), "One.\n\nTwo.", "paragraphs stay apart by one empty line");
assert.equal(
  joinCopied([words("So"), { kind: "display", text: "\\begin{aligned}\na &= b \\\\\nc &= d\n\\end{aligned}" }, words("\n done")]),
  "So\n\n$$\\begin{aligned}\na &= b \\\\\nc &= d\n\\end{aligned}$$\n\ndone",
  "a display stands on its own with its own lines",
);
assert.equal(joinCopied([{ kind: "line" }, words("1. "), words("First"), { kind: "line" }, { kind: "line" }, words("2. "), inlineTex, { kind: "line" }]), "1. First\n2. $\\frac{1}{2}$", "list items are lines");
assert.equal(joinCopied([{ kind: "cell" }, words("a"), { kind: "cell" }, words("b"), { kind: "line" }, { kind: "cell" }, words("c")]), "a\tb\nc", "table cells are parted by tabs");
assert.equal(joinCopied([{ kind: "kept", text: "x = 1\n  y = 2" }]), "x = 1\n  y = 2", "code keeps its own spacing");

console.log("quotes: every case passed");
