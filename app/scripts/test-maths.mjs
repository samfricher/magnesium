import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import "./resolve-ts.mjs";

const { fieldFromLine, fieldMaths, findSymbols, lineFromTex, mathsAmongWords, sentMaths, typeOnto, wordsFor } = await import("../src/maths.ts");
const { sentWords } = await import("../src/lesson.ts");
const { wholeTex } = await import("../src/visual/tex.ts");
const { answers } = JSON.parse(readFileSync(new URL("../../tests/fixtures/typed-maths-answers.json", import.meta.url), "utf8"));

const typedOut = (keys) => typeOnto("", `${keys} `).trimEnd();

for (const { name, typed, expr, field, tex } of answers) {
  assert.equal(sentMaths(typed).expr, expr, `${name}: typed`);
  assert.deepEqual(sentMaths(typedOut(typed)), sentMaths(typed), `${name}: the line as it builds up says the same`);
  assert.equal(fieldMaths(field.latex).expr, expr, `${name}: in the field`);
  assert.equal(fieldMaths(tex).expr, expr, `${name}: pasted as TeX`);
}

for (const [typed, text, expr] of [
  ["s/sqrt(n)", "$\\frac{s}{\\sqrt{n}}$", "s/sqrt(n)"],
  ["x^2", "$x^{2}$", "x**2"],
  ["np = 5", "np = 5", "Eq(n*p, 5)"],
  ["1/2x", "$\\frac{1}{2} x$", "1/2*x"],
  ["e^-2x", "$e^{-2} x$", "E**(-2)*x"],
  ["e^(-2x)", "$e^{-2 x}$", "E**(-2*x)"],
  ["x1 + x2", "$x_{1} + x_{2}$", "x_1 + x_2"],
  ["V_max = 1/0.25", "$V_{\\mathrm{max}} = \\frac{1}{0.25}$", "Eq(V_max, 1/0.25)"],
  ["z = (xbar - mu)/(sigma/sqrt n).", "$z = \\frac{\\bar{x} - \\mu}{\\frac{\\sigma}{\\sqrt{n}}}$.", null],
  ["xbar +- 1.96 sigma/sqrt n", "$\\bar{x} \\pm \\frac{1.96 \\sigma}{\\sqrt{n}}$", null],
  ["chi^2_0.025", "$\\chi^{2}_{0.025}$", null],
  ["[1,2;3,4]", "$\\begin{bmatrix} 1 & 2 \\\\ 3 & 4 \\end{bmatrix}$", "Matrix([[1, 2], [3, 4]])"],
  ["n choose k", "$\\binom{n}{k}$", "binomial(n, k)"],
  ["sin^-1(x)", "$\\sin^{-1}\\left( x \\right)$", "asin(x)"],
  ["sin^2(x)", "$\\sin^{2}\\left( x \\right)$", "sin(x)**2"],
  ["log_2(8)", "$\\log_{2}\\left( 8 \\right)$", "log(8, 2)"],
  ["sqrt_3(x)", "$\\sqrt[3]{x}$", "root(x, 3)"],
  ["sum i=1 to n x_i", "$\\sum_{i = 1}^{n} x_{i}$", "Sum(x_i, (i, 1, n))"],
  ["sum_(i=1)^n x_i", "$\\sum_{i = 1}^{n} x_{i}$", "Sum(x_i, (i, 1, n))"],
  ["int 0 to 1 xy dx", "$\\int_{0}^{1} x y \\, dx$", "Integral(x*y, (x, 0, 1))"],
  ["lim x->0 xy", "$\\lim_{x \\to 0} x y$", "Limit(x*y, x, 0)"],
  ["0 < x < 1", "0 < x < 1", "(0 < x) & (x < 1)"],
  ["SE = s/sqrt(n) = 10/sqrt(25) = 2", "$\\mathrm{SE} = \\frac{s}{\\sqrt{n}} = \\frac{10}{\\sqrt{25}} = 2$", "2"],
  ["x = 1/2\ny = 3/4", "$x = \\frac{1}{2}$\n$y = \\frac{3}{4}$", "Eq(y, 3/4)"],
  ["∀x ∈ ℝ, x^2 >= 0", "$\\forall x \\in \\mathbb{R}, x^{2} \\ge 0$", null],
  ["(xbar - mu)/", "(xbar - mu)/", null],
  ["the mean is xbar = 5/2 so reject", "the mean is $\\bar{x} = \\frac{5}{2}$ so reject", null],
  ["In 3/4 of cases", "In $\\frac{3}{4}$ of cases", null],
  ["$\\frac{1}{2}$", "$\\frac{1}{2}$", "1/2"],
  ["$t^*$ is 2.1", "$t^*$ is 2.1", null],
]) assert.deepEqual(sentMaths(typed), { text, expr }, typed);

const WORDS = [
  "I choose 5", "N/A", "what is that", "What is the mean?", "the max is 4", "and/or both", "it is a line", "No", "YEP",
  "a 50% chance", "see page 3/4", "Question 2/5 is wrong", "95% CI", "sum of squares", "root cause", "12/08/2026", "10 cm", "t = 5 ms", "at 2 pm", "the sum I get is 5",
  "sum of my xy", "log in", "chat about it", "`x^2`",
];
for (const words of WORDS) {
  assert.equal(sentMaths(words).text, words, `words, not maths: ${words}`);
  assert.equal(typedOut(words), words, `words stay as they are typed: ${words}`);
  assert.equal(mathsAmongWords(words), false, words);
}
for (const words of ["see https://example.com/a_b^2", "/magnesium:plan x^2", "sqrt No"]) assert.equal(sentMaths(words).text, words);
assert.equal(mathsAmongWords("the odds are 3/4"), true);

for (const [keys, line] of [
  ["(xbar - mu)/(sigma/sqrt n)", "(x̄ - μ)/(σ/√n)"],
  ["x^2 + y_1", "x² + y₁"],
  ["betahat_1 <= 2", "β̂₁ ≤ 2"],
  ["the total is sum i=1 to n x_i", "the total is ∑i=1 to n xᵢ"],
  ["$a <= b$ and b != c", "$a <= b$ and b ≠ c"],
]) assert.equal(typedOut(keys), line, keys);

for (const [latex, expr, line] of [
  ["\\frac{\\bar{x}-\\mu}{2}", "(xbar - mu)/2", "(xbar - mu)/2"],
  ["\\sin^{-1}(x)", "asin(x)", "sin^(-1)(x)"],
  ["V_{max}=4", "Eq(V_max, 4)", "V_(max)=4"],
  ["\\frac{\\placeholder{}}{2}", null, "/2"],
  ["\\weird{a}", null, "$\\weird{a}$"],
]) assert.deepEqual([fieldMaths(latex).expr, lineFromTex(latex)], [expr, line], latex);
assert.deepEqual(fieldFromLine("so z is (xbar-mu)/"), { before: "so z is ", tex: "\\frac{\\bar{x} - \\mu}{\\placeholder{}}" });

for (const [asked, type] of [["mean", "xbar"], ["std", "sigma"], ["not equal", "!="], ["sq", "sqrt n"], ["y-hat", "yhat"], ["infinity", "inf"], ["what", undefined]]) assert.equal(findSymbols(asked)[0]?.type, type, asked);
assert.deepEqual(wordsFor(["\\frac{K_m}{V_{max}}", "\\mu_0 \\le \\bar{x}"]).map((each) => each.type), ["xbar", "mu", "<=", "K_m", "V_max", "a/b"]);

const answer = { text: "$\\frac{1}{2}$", files: [], quote: null, confidence: null, source: null, expr: "1/2", role: "answer", taskOpen: true };
const checked = (over) => sentWords({ ...answer, ...over }).signals?.expr;
assert.equal(checked({}), "1/2");
for (const over of [{ role: "chat" }, { role: "line", taskOpen: false }, { files: ["a.png"] }, { expr: "μ".repeat(201) }]) assert.equal(checked(over), undefined, JSON.stringify(over).slice(0, 60));

for (const before of ["", "const x = 1 /* can't */ + ", "f(x) // can't\n + ", "a / b + ", "s.replace(/'/g, b) + "]) assert.equal(wholeTex(`${before}'$\\beta$'`), `${before}'$\\\\beta$'`, before);

console.log("maths: ok");
