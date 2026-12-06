import assert from "node:assert/strict";
const { answerAsk, casesOf, formatBlocks, stepsOf } = await import("../src/formats.ts");

const steps = "Here it is.\n\n**Task:** Fill in the missing step.\n\n```steps\nA sample of 36.\n1. The standard error is $2$.\n2. ?\n3. So it is plausible.\n```\n";
const [block] = formatBlocks(steps);
assert.equal(block.kind, "steps");
const parsed = stepsOf(block.body);
assert.equal(parsed.intro, "A sample of 36.");
assert.deepEqual(parsed.steps.map((step) => [step.n, step.blank]), [[1, false], [2, true], [3, false]]);
assert.deepEqual(answerAsk(steps), { label: "Step 2", prefix: "Step 2: " });

const twoBlanks = "```steps\n1. ?\n2. ?\n```";
assert.equal(answerAsk(twoBlanks), null);

const compare = "```compare\n## Case A\nOne sample.\n## Case B\nPaired.\n```\nWhich is which?";
const cases = casesOf(formatBlocks(compare)[0].body).cases;
assert.deepEqual(cases.map((c) => [c.title, c.body]), [["Case A", "One sample."], ["Case B", "Paired."]]);
assert.equal(answerAsk(compare), null);

assert.deepEqual(answerAsk("```predict\nWhat happens with n = 100?\n```"), { label: "Your prediction", prefix: "Prediction: " });

const streaming = "```steps\n1. First.\n2. ?";
assert.equal(formatBlocks(streaming)[0].kind, "steps");
assert.equal(formatBlocks("```python\nprint(1)\n```").length, 0);
assert.equal(formatBlocks("````\n```steps\n1. ?\n```\n````").length, 0);

console.log("formats: ok");
