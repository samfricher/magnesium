import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
const { buildUp, fieldMaths, fieldShortcuts, findSymbols, fromTex, previewOf, readLine, sentMaths, symbolRows, typeOnto, wordsFor } = await import("../src/maths.ts");
const { sentWords } = await import("../src/lesson.ts");
const { cleanPrefs } = await import("../src/prefs.ts");

const { answers } = JSON.parse(readFileSync(new URL("../../tests/fixtures/typed-maths-answers.json", import.meta.url), "utf8"));
assert.equal(answers.length, 8);

const typedInto = (keys) => {
  let line = "";
  for (const key of keys) {
    line += key;
    line = buildUp(line, key) ?? line;
  }
  return line;
};
const presses = (keys) => keys.reduce((sum, part) => sum + (/^<.+>$/.test(part) ? 1 : part.length), 0);

const counts = [];
for (const answer of answers) {
  const drawn = sentMaths(answer.typed);
  assert.equal(drawn.expr, answer.expr, `${answer.name}: typed`);
  const built = sentMaths(typedInto(`${answer.typed} `).trimEnd());
  assert.equal(built.expr, answer.expr, `${answer.name}: built in the line`);
  assert.equal(built.text, drawn.text, `${answer.name}: both draw the same`);
  const field = fieldMaths(answer.field.latex);
  assert.equal(field.expr, answer.expr, `${answer.name}: the field`);
  assert.equal(fieldMaths(answer.tex).expr, answer.expr, `${answer.name}: written in TeX`);
  counts.push([answer.name, answer.tex.length + 2, answer.typed.length, presses(answer.field.keys)]);
}
if (process.argv.includes("--counts")) {
  console.log(["answer", "TeX", "typed", "field"].join("\t"));
  for (const row of counts) console.log(row.join("\t"));
  console.log(["all", ...[1, 2, 3].map((at) => counts.reduce((sum, row) => sum + row[at], 0))].join("\t"));
}

const plain = (src) => assert.deepEqual(sentMaths(src), { text: src, expr: null }, src);
for (const src of ["I choose 5", "N/A", "what is that", "the max is 4", "and/or both", "it is a line", "see https://example.com/a_b^2", "/magnesium:plan x^2", "that", "a 50% chance", "I got it", "no idea"]) plain(src);
assert.equal(sentMaths("0.0228").text, "0.0228");
assert.equal(sentMaths("0.0228").expr, "0.0228");
assert.equal(sentMaths("12").expr, "12");
assert.equal(sentMaths("$\\bar{x}$ is 5").text, "$\\bar{x}$ is 5");
assert.equal(sentMaths("`x^2`").text, "`x^2`");

assert.equal(sentMaths("the mean is xbar = 5/2 so reject").text, "the mean is $\\bar{x} = \\frac{5}{2}$ so reject");
assert.equal(sentMaths("the mean is xbar = 5/2 so reject").expr, null);
assert.equal(sentMaths("z = (xbar - mu)/(sigma/sqrt n).").text, "$z = \\frac{\\bar{x} - \\mu}{\\frac{\\sigma}{\\sqrt{n}}}$.");

assert.equal(sentMaths("1/2x").expr, "1/2*x");
assert.equal(sentMaths("e^-2x").expr, "E**(-2)*x");
assert.equal(sentMaths("e^(-2x)").expr, "E**(-2*x)");
assert.equal(sentMaths("x1 + x2").expr, "x_1 + x_2");
assert.equal(sentMaths("chi^2_0.025").text, "$\\chi^{2}_{0.025}$");
assert.equal(sentMaths("V_max = 1/0.25").expr, "Eq(V_max, 1/0.25)");
assert.equal(sentMaths("t_crit = 2.05").text, "$t_{\\mathrm{crit}} = 2.05$");
assert.equal(sentMaths("[1;-2;3]").expr, "Matrix([[1], [-2], [3]])");
assert.equal(sentMaths("n choose k").expr, "binomial(n, k)");
assert.equal(sentMaths("xbar +- 1.96 sigma/sqrt n").expr, null);
assert.match(sentMaths("xbar +- 1.96 sigma/sqrt n").text, /\\pm/);

assert.equal(previewOf("(xbar - mu)/"), "$\\frac{\\bar{x} - \\mu}{\\square}$");
assert.equal(sentMaths("(xbar - mu)/").text, "(xbar - mu)/");
assert.equal(previewOf("hello there"), null);
assert.match(previewOf("1/(1+1/x)", true), /^\$\\displaystyle \\dfrac/);
assert.equal(readLine("x^2").any, true);

assert.equal(typedInto("(xbar - mu)/(sigma/sqrt n) "), "(x̄ - μ)/(σ/√n) ");
assert.equal(typedInto("x^2 + y_1 "), "x² + y₁ ");
assert.equal(typedInto("a <= b"), "a ≤ b");
assert.equal(typedInto("betahat_1 = Sxy/Sxx "), "β̂₁ = Sxy/Sxx ");
for (const prose of ["the sum of squares ", "summary pi ", "it's mu ", "what is that ", "chat about it "]) assert.equal(typedInto(prose), prose, prose);
assert.equal(buildUp("mu", "u"), null);
assert.equal(buildUp("mu ", " "), "μ ");

assert.equal(fromTex("\\frac{a}{b}"), "((a)/(b))");
assert.equal(fromTex("\\weird{a}"), null);
assert.equal(fieldMaths("\\frac{\\placeholder{}}{2}").expr, null);
assert.match(fieldMaths("\\frac{\\placeholder{}}{2}").tex, /\\square/);
assert.equal(fieldMaths("x^10+1").expr, "x**1*0 + 1");
assert.equal(fieldMaths("V_{max}=4").expr, "Eq(V_max, 4)");

assert.deepEqual(wordsFor(["\\mu_0 = 5"]), [{ tex: "\\mu", type: "mu" }]);
assert.deepEqual(
  wordsFor(["\\frac{K_m}{V_{max}}", "\\mu_0 \\le \\bar{x}"]).map((each) => each.type),
  ["xbar", "mu", "<=", "K_m", "V_max", "a/b"],
);
assert.deepEqual(
  wordsFor(["V_{\\max}", "t_{\\text{crit}}"]).map((each) => each.type),
  ["V_max", "t_crit"],
);
assert.equal(fromTex("K_m = 0.5 V_{\\max}"), "K_(m) = 0.5 V_(max)");
assert.equal(wordsFor(["\\sum_{i=1}^n x_i"], true)[0].type, "sum");
assert.equal(wordsFor(["plain words"]).length, 0);

const keys = fieldShortcuts({ xx: "\\times", pi: "\\pi" });
assert.equal(keys.xx, undefined);
assert.equal(keys.xbar, "\\bar{x}");
assert.equal(keys.betahat, "\\hat{\\beta}");
assert.equal(keys.inf, "\\infty");
assert.equal(keys.pi, "\\pi");

const line = { text: "$\\frac{1}{2}$", files: [], quote: null, confidence: null, source: null, ask: null, expr: "1/2", place: "lesson", taskOpen: true, talk: false };
assert.equal(sentWords(line).signals?.expr, "1/2");
assert.equal(sentWords({ ...line, talk: true }).signals?.expr, undefined);
assert.equal(sentWords({ ...line, taskOpen: false }).signals?.expr, undefined);
assert.equal(sentWords({ ...line, files: ["a.png"] }).signals?.expr, undefined);
assert.equal(sentWords({ ...line, expr: null }).signals?.expr, undefined);

assert.equal(cleanPrefs({ maths: "field" }).maths, "built");
assert.equal(cleanPrefs({ maths: "drawn" }).maths, "built");
assert.equal(cleanPrefs({ maths: "grid" }).maths, "built");
assert.equal(cleanPrefs({}).maths, "built");
assert.equal(cleanPrefs({ maths: "plain" }).maths, "plain");
assert.equal(sentMaths("s/sqrt(n) = 10/5 = 2").expr, null);
assert.equal(sentMaths("x = 2").expr, "Eq(x, 2)");
assert.equal(sentMaths("0 < x < 1").expr, "(0 < x) & (x < 1)");

assert.deepEqual(findSymbols("infinity").map((each) => each.type), ["inf"]);
assert.equal(findSymbols("not equal")[0].type, "!=");
assert.deepEqual(findSymbols("mean").map((each) => each.type), ["xbar", "mu"]);
assert.equal(findSymbols("stand")[0].type, "sigma");
assert.equal(findSymbols("sq")[0].type, "sqrt n");
assert.equal(findSymbols("element")[0].put, "\u2208");
assert.equal(findSymbols("element")[0].type, null);
assert.equal(findSymbols("zzz").length, 0);
assert.deepEqual(findSymbols("", ["\\frac{K_m}{V_{max}}"]).slice(0, 3).map((each) => each.type), ["K_m", "V_max", "a/b"]);
assert.equal(findSymbols("").length, 8);
assert.equal(typeOnto("2 ", "xbar "), "2 x\u0304 ");
assert.equal(typeOnto("a ", "<= "), "a \u2264 ");
for (const row of symbolRows()) {
  if (row.type !== null && !row.tight) assert.notEqual(previewOf(row.type), null, `the finder teaches ${row.type}, which the reader does not draw`);
  assert.equal(symbolRows().filter((each) => each.put === row.put).length, 1, `${row.put} is listed twice`);
}

console.log("maths: ok");
