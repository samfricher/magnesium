import assert from "node:assert/strict";
import { askInShort, askOf, locate, parkedAsk, taskPlain, texKey } from "../src/taskLine.ts";

{
  const problem = "## Problem 2: same shape, new numbers\n\n> Test $H_0: p = 1/2$ against $H_1: p = 3/4$.\n\nGive the region and the power.";
  const reply = `**(a) is right.** The rest follows.\n\n## Why\n\nBecause the errors cancel.\n\n---\n\n${problem}`;
  assert.equal(askOf(reply), problem, "the last section that is headed is the question");
  assert.equal(askOf(`${reply}\n\n---\n\nSend a photo when you are done.`), `${problem}\n\n---\n\nSend a photo when you are done.`, "a closing remark under a rule does not become the question");
  assert.equal(askOf("It holds.\n\n---\n\nEvaluate `f 3`."), "Evaluate `f 3`.", "with no heading, what stands under the rule");
  assert.equal(askOf(`## Problem\n\nFirst.\n\n**Your task:** sit the paper.`), "**Your task:** sit the paper.", "a label after the heading");
  const code = "Run this:\n\n```\n# not a heading\n---\n**Task.** nor this\n```\n\nWhat does it print?";
  assert.equal(askOf(code), code, "nothing inside code begins a question");
  assert.equal(askOf("**What broke:** the sign.\n\nTry the second line again."), "**What broke:** the sign.\n\nTry the second line again.", "a bold lead that is not a label");
  assert.equal(askOf("Right.\n\n## Next"), "## Next");
  assert.equal(askOf("It stays.\n\n- **The key:** 1.5.\n\n**Still open:** With 36 values, what is it now?"), "**Still open:** With 36 values, what is it now?");
  assert.equal(askOf("Yes.\n\n**The other way round:** if $n$ is 36, what is it now?"), "**The other way round:** if $n$ is 36, what is it now?", "a lead of its own that asks");
  const lettered = "Both parts, from the same sample.\n\n**(a)** What is the mean?\n\n**(b)** What is its error?";
  assert.equal(askOf(lettered), lettered, "a lettered part is never taken for the whole question");
  assert.equal(askInShort(reply), "Problem 2: same shape, new numbers", "a long question is named by its heading");
  assert.equal(askInShort("Good.\n\n## Finish it\n\nGive the variance of the mean."), "Give the variance of the mean.", "a short one by its own words");
  assert.equal(parkedAsk("Good.\n\n## Finish it\n\nGive the variance of the mean."), "Give the variance of the mean.");
  assert.equal(askInShort("## Next"), "Next");
  console.log("ask: ok");
}

{
  const earlier = Array.from({ length: 10 }, (_, n) => `Earlier paragraph ${n + 1} says something about the topic.`).join("\n\n");
  assert.equal(parkedAsk(`${earlier}\n\n**Task.** What is 7 + 7?`), "**Task.** What is 7 + 7?", "a labelled task parks only its own words");
  assert.equal(parkedAsk("**Quick check 2:** What is $b$ in $x^2 - 5x$?"), "**Quick check 2:** What is $b$ in $x^2 - 5x$?");
  assert.equal(parkedAsk("Right. **Your turn:** factorise $x^2+7x+12$."), "Right. **Your turn:** factorise $x^2+7x+12$.", "a label inside a sentence is not where the ask starts");
  assert.equal(parkedAsk("**Task.** First one.\n\nMore teaching.\n\n**Check:** Now expand $(x+1)^2$."), "**Check:** Now expand $(x+1)^2$.", "the last label wins");
  assert.equal(parkedAsk("Now expand $(x + 4)(x + 5)$ and simplify."), "Now expand $(x + 4)(x + 5)$ and simplify.", "a short reply is its own ask");
  assert.equal(parkedAsk("Factorise\n$x^2 + 7x + 12$\nand check it."), "Factorise\n$x^2 + 7x + 12$\nand check it.", "one paragraph over several lines");

  const plan = [
    "Your exam is **Monday, 2–4 pm**. It is cumulative.",
    "## Order for the content",
    "| # | Block | Min |\n|---|---|---|\n| 1 | Interpreters | 50 |\n| 2 | Folds | 35 |",
    "## Block 1, first task",
    "An expression is a tree:",
    "```haskell\ndata Expr = ENum Int | EVar String | ELet String Expr Expr\n```",
    "- **(a)** Write `eval :: Env -> Expr -> Int`, one equation per constructor.\n- **(b)** What does `eval []` return for `let x = 0 in ((let x = 100 in x + 1) + x)`?",
    "If you can't start, say so and I'll teach it.",
  ].join("\n\n");
  assert.equal(parkedAsk(plan), null, "a whole reply of headings, a table, code and a list is never parked");
  assert.equal(parkedAsk(`${earlier}\n\nWhat is 7 + 7?`), null, "an unlabelled reply of many paragraphs is not parked");
  assert.equal(parkedAsk("**Task.** Evaluate this:\n```\nlet x = 1 in x\n```"), null, "a task with a code block does not fit on the line");
  assert.equal(parkedAsk("**Task.** Prove it:\n$$\na^2 + b^2 = c^2\n$$"), null, "nor one with displayed maths");
  assert.equal(parkedAsk(`**Task.** ${"Explain why this holds. ".repeat(20)}`), null, "nor a task too long to be a reminder");
  assert.equal(parkedAsk("   "), null);
  console.log("parked ask: ok");
}

const t = (text) => ({ text, atomic: false });
const f = (tex) => ({ text: tex, atomic: true });
const block = t(" ");
const find = (pieces, task) => locate(pieces, taskPlain(task));
const at = (piece, offset) => ({ piece, at: offset });

assert.equal(taskPlain("Now expand $(x + 4)(x + 5)$ and simplify."), "Now expand (x+4)(x+5) and simplify.");
assert.equal(taskPlain("**Expand** \\((x+1)^2\\), then *check* it."), "Expand (x+1)^2, then check it.");
assert.equal(taskPlain("Read [the notes](notes.md) and find $V_{max}$."), "Read the notes and find V_max.");
assert.equal(taskPlain("Expand\n\n$$\n(x+1)(x+2)\n$$\n\nand simplify."), "Expand (x+1)(x+2) and simplify.");
assert.equal(taskPlain("Solve \\begin{cases} x+y=3 \\\\ x-y=1 \\end{cases} for both."), "Solve \\begincasesx+y=3\\\\x-y=1\\endcases for both.");
assert.equal(taskPlain("It costs $5 and $10 here, so 2\\*3 is `a_b`."), "It costs $5 and $10 here, so 2*3 is a_b.");
assert.equal(taskPlain("**Quick check 2:** What is $b$ in $x^2 - 5x$?"), "What is b in x^2-5x?");
assert.equal(taskPlain("factorise $x^2 + 7x + 12$.**"), "factorise x^2+7x+12.", "a bold mark left open at the end");
assert.equal(taskPlain("snake_case stays as it is"), "snake_case stays as it is");
assert.equal(texKey("V_{\\text{max}} = 2 \\cdot x"), "V_max=2\\cdotx", "the page's upright subscripts compare as written");

for (const written of ["$V_max$", "$V_{max}$", "$V_\\text{max}$", "$V_{\\text{max}}$"]) {
  const drawn = [t("Find "), f("V_{\\text{max}}"), t(" from the intercept.")];
  assert.deepEqual(find(drawn, `Find ${written} from the intercept.`), { start: at(0, 0), end: at(2, 20) }, written);
}
assert.deepEqual(find([t("So "), f("K_{\\text{m}}=2"), t(". Now find "), f("V_{\\text{max}}"), t(".")], "Now find $V_max$."), { start: at(2, 2), end: at(4, 1) });

const teaching = [
  t("To expand "), f("(x+2)(x+3)"), t(", multiply every term by every term to get "), f("x^2 + 5x + 6"),
  t(". Now expand "), f("(x + 4)(x + 5)"), t(" and simplify."),
];
assert.deepEqual(find(teaching, "Now expand $(x+4)(x+5)$ and simplify."), { start: at(4, 2), end: at(6, 14) });

assert.deepEqual(find(teaching, "Now expand $(x + 4)(x + 5)$"), { start: at(4, 2), end: at(5, -1) });
assert.deepEqual(find([t("So "), f("x^2+7x+12"), t(" is next: factorise it.")], "$x^2 + 7x + 12$ is next: factorise it."), { start: at(1, -1), end: at(2, 23) });

const bold = [t("Right. "), t("Now factorise"), t(" "), f("x^2+7x+12"), t(".")];
assert.deepEqual(find(bold, "**Now factorise** $x^2+7x+12$."), { start: at(1, 0), end: at(4, 1) });
assert.deepEqual(find([t("Your turn: factorise "), f("x^2+7x+12"), t(".")], "factorise $x^2+7x+12$.**"), { start: at(0, 11), end: at(2, 1) });

const linked = [t("Read "), t("the notes"), t(" and find "), f("V_{\\text{max}}"), t(" from "), f("\\frac{1}{2}"), t(".")];
assert.deepEqual(find(linked, "Read [the notes](notes.md) and find $V_{max}$ from \\(\\frac{1}{2}\\)."), { start: at(0, 0), end: at(6, 1) });

const blocks = [block, t("Teaching."), block, t("Expand"), block, f("(x+1)(x+2)"), block, t("and simplify.")];
assert.deepEqual(find(blocks, "Expand\n\n$$(x+1)(x+2)$$\n\nand simplify."), { start: at(3, 0), end: at(7, 13) });

assert.deepEqual(find([t(" What is "), f("b"), t(" in "), f("x^2 - 5x"), t("?")], "**Quick check 2:** What is $b$ in $x^2 - 5x$?"), { start: at(0, 1), end: at(4, 1) });

assert.deepEqual(find([t("Expand it. Then: expand it.")], "expand it."), { start: at(0, 17), end: at(0, 27) });

assert.deepEqual(find([t("Now expand"), t("\n"), f("x")], "Now expand $x$"), { start: at(0, 0), end: at(2, -1) });

assert.equal(find(teaching, "Now expand $(x+4)(x+6)$ and simplify."), null);
assert.equal(find(teaching, "Something else."), null);
assert.equal(locate([t("Take "), f("x^2+5x+6"), t(".")], "5x+6."), null, "starts inside a formula");
assert.equal(locate([t("Take "), f("x^2+5x+6"), t(".")], "Take x^2"), null, "stops inside a formula");
assert.equal(find(teaching, "   "), null);

console.log("taskLine: every case passed");

{
  const { ruleAction } = await import("../src/taskLine.ts");
  assert.equal(ruleAction(3, false), "draw");
  assert.equal(ruleAction(0, false), "clear", "words not on the page: no line");
  assert.equal(ruleAction(0, true), "keep", "a skipped reply keeps its line for when it is drawn again");
  console.log("task rule: ok");
}
