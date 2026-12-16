import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
const { answerLabel, casesOf, closeMath, formatBlocks, stepsOf } = await import("../src/formats.ts");

const { cases: stepsCases } = JSON.parse(readFileSync(new URL("./steps-cases.json", import.meta.url), "utf8"));
assert.ok(stepsCases.length > 20);
for (const each of stepsCases) {
  const read = stepsOf(each.body, each.closed ?? true);
  const blank = Object.fromEntries(read.steps.filter((step) => step.blank).map((step) => [String(step.n), step.wanted]));
  assert.deepEqual({ intro: read.intro, steps: read.steps.map((step) => step.text), blank }, { intro: each.intro, steps: each.steps, blank: each.blank }, each.name);
  assert.deepEqual(read.steps.map((step) => step.n), each.steps.map((_text, at) => at + 1), each.name);
  for (const step of read.steps) if (!step.blank) assert.equal(step.wanted, step.text.replace(/\s+/g, " "), each.name);
}

const steps = "Here it is.\n\n**Task:** Fill in the missing step.\n\n```steps\nA sample of 36.\n1. The standard error is $2$.\n2. ?\n3. So it is plausible.\n```\n";
const [block] = formatBlocks(steps);
assert.equal(block.kind, "steps");
const parsed = stepsOf(block.body);
assert.equal(parsed.intro, "A sample of 36.");
assert.deepEqual(parsed.steps.map((step) => [step.n, step.blank]), [[1, false], [2, true], [3, false]]);
assert.equal(answerLabel(steps), "Step 2");

const named = stepsOf("1. The spread is $3$.\n2. ? $\\operatorname{SD}(Y) = $ ?\n3. Is it large? Yes.\n4. So $n = ?$").steps;
assert.deepEqual(named.map((step) => step.blank), [false, true, false, true]);
assert.equal(named[3].wanted, "So $n = $");
assert.equal(named[1].wanted, "$\\operatorname{SD}(Y) = $");
assert.equal(named[0].wanted, "The spread is $3$.");

assert.equal(closeMath("$a$ and $b = $"), "$a$ and $b =$");
assert.equal(closeMath("costs $5 a bag"), "costs $5 a bag");
assert.equal(closeMath("$$ x $$"), "$$ x $$");

const twoBlanks = "```steps\n1. ?\n2. ?\n```";
assert.equal(answerLabel(twoBlanks), null);

const compare = "```compare\n## Case A\nOne sample.\n## Case B\nPaired.\n```\nWhich is which?";
const cases = casesOf(formatBlocks(compare)[0].body).cases;
assert.deepEqual(cases.map((c) => [c.title, c.body]), [["Case A", "One sample."], ["Case B", "Paired."]]);
assert.equal(answerLabel(compare), null);

assert.equal(answerLabel("```predict\nWhat happens with n = 100?\n```"), "Your prediction");

const streaming = "```steps\n1. First.\n2. ?";
assert.equal(formatBlocks(streaming)[0].kind, "steps");
assert.equal(formatBlocks(streaming)[0].closed, false);
assert.equal(block.closed, true);
assert.equal(answerLabel(streaming), "Step 2");

const stepWord = "```steps\nStep 1. The standard error is $2$.\nStep 2. $t = $ ?\n```\n\n**Your step:** fill in Step 2.";
assert.equal(answerLabel(stepWord), "Step 2");
assert.equal(answerLabel("```steps\nThe standard error is $2$.\n?\n```"), "Step 2");
assert.equal(answerLabel("```steps\nThe standard error is $2$.\n?"), null);
assert.equal(answerLabel("```steps\nThe standard error is $2$.\nThe statistic is $1.5$.\n?"), "Step 3");
assert.equal(formatBlocks("```python\nprint(1)\n```").length, 0);
assert.equal(formatBlocks("````\n```steps\n1. ?\n```\n````").length, 0);

const pictured = "Look.\n\n```visual\nvisual({ title: `a`, draw: () => `1. ?` });\n```\n\nThen this.";
assert.deepEqual(formatBlocks(pictured).map((each) => [each.kind, each.closed]), [["visual", true]]);
assert.equal(answerLabel(pictured), null);

console.log("formats: ok");
