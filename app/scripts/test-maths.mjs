import assert from "node:assert/strict";
import "./resolve-ts.mjs";

const { fieldFromLine, fieldMaths, findSymbols, lineFromTex, mathsAmongWords, sentMaths, typeOnto, wordsFor } = await import("../src/maths.ts");
const { wholeTex } = await import("../src/visual/tex.ts");

const typedOut = (keys) => typeOnto("", `${keys} `).trimEnd();

for (const typed of [
  "1/(1+1/x)",
  "sum i=1 to n (x_i-xbar)^2",
  "int 0 to inf x e^(-2x) dx",
  "(xbar-mu)/(sigma/sqrt n)",
  "betahat_1=Sxy/Sxx",
  "P(|X-mu|>=k sigma)<=1/k^2",
  "[1,2;3,4]",
  "0.0228",
  "(5!=120)",
  "-5!=-120",
]) assert.equal(sentMaths(typedOut(typed)), sentMaths(typed), `the line as it builds up says the same: ${typed}`);

for (const [typed, text] of [
  ["s/sqrt(n)", "$\\frac{s}{\\sqrt{n}}$"],
  ["x^2", "$x^{2}$"],
  ["np = 5", "np = 5"],
  ["1/2x", "$\\frac{1}{2} x$"],
  ["e^-2x", "$e^{-2} x$"],
  ["e^(-2x)", "$e^{-2 x}$"],
  ["x1 + x2", "$x_{1} + x_{2}$"],
  ["V_max = 1/0.25", "$V_{\\mathrm{max}} = \\frac{1}{0.25}$"],
  ["z = (xbar - mu)/(sigma/sqrt n).", "$z = \\frac{\\bar{x} - \\mu}{\\frac{\\sigma}{\\sqrt{n}}}$."],
  ["xbar +- 1.96 sigma/sqrt n", "$\\bar{x} \\pm \\frac{1.96 \\sigma}{\\sqrt{n}}$"],
  ["chi^2_0.025", "$\\chi^{2}_{0.025}$"],
  ["[1,2;3,4]", "$\\begin{bmatrix} 1 & 2 \\\\ 3 & 4 \\end{bmatrix}$"],
  ["n choose k", "$\\binom{n}{k}$"],
  ["sin^-1(x)", "$\\sin^{-1}\\left( x \\right)$"],
  ["sin^2(x)", "$\\sin^{2}\\left( x \\right)$"],
  ["log_2(8)", "$\\log_{2}\\left( 8 \\right)$"],
  ["sqrt_3(x)", "$\\sqrt[3]{x}$"],
  ["sum i=1 to n x_i", "$\\sum_{i = 1}^{n} x_{i}$"],
  ["sum_(i=1)^n x_i", "$\\sum_{i = 1}^{n} x_{i}$"],
  ["int 0 to 1 xy dx", "$\\int_{0}^{1} x y \\, dx$"],
  ["lim x->0 xy", "$\\lim_{x \\to 0} x y$"],
  ["0 < x < 1", "0 < x < 1"],
  ["SE = s/sqrt(n) = 10/sqrt(25) = 2", "$\\mathrm{SE} = \\frac{s}{\\sqrt{n}} = \\frac{10}{\\sqrt{25}} = 2$"],
  ["x = 1/2\ny = 3/4", "$x = \\frac{1}{2}$\n$y = \\frac{3}{4}$"],
  ["∀x ∈ ℝ, x^2 >= 0", "$\\forall x \\in \\mathbb{R}, x^{2} \\ge 0$"],
  ["(xbar - mu)/", "(xbar - mu)/"],
  ["the mean is xbar = 5/2 so reject", "the mean is $\\bar{x} = \\frac{5}{2}$ so reject"],
  ["In 3/4 of cases", "In $\\frac{3}{4}$ of cases"],
  ["dy/dx = 3x^2", "$\\frac{d y}{d x} = 3 x^{2}$"],
  ["d/dx x^2", "$\\frac{d}{d x} x^{2}$"],
  ["d^2y/dx^2 = 0", "$\\frac{d^{2} y}{d x^{2}} = 0$"],
  ["dL/dw = dL/du * du/dw", "$\\frac{d L}{d w} = \\frac{d L}{d u} \\frac{d u}{d w}$"],
  ["int dy/dx dx", "$\\int \\frac{d y}{d x} \\, dx$"],
  ["2 1/2", "$\\left( 2 + \\frac{1}{2} \\right)$"],
  ["x = 1 3/4 + 1", "$x = \\left( 1 + \\frac{3}{4} \\right) + 1$"],
  ["5x10^3", "$5 \\cdot 10^{3}$"],
  ["6.02 x 10^-23", "$6.02 \\cdot 10^{-23}$"],
  ["x10^3", "$x_{10}^{3}$"],
  ["5!=120", "5!=120"],
  ["5!=120 so 6!=720", "5!=120 so 6!=720"],
  ["10!=3,628,800", "10!=3,628,800"],
  ["5!/3!=20", "$\\frac{5!}{3!} = 20$"],
  ["5!/3!=10", "$\\frac{5!}{3!} = 10$"],
  ["-5!=-120", "-5!=-120"],
  ["P(X=2)=e^-3*3^2/2!=0.224", "$P\\left( X = 2 \\right) = \\frac{e^{-3} \\cdot 3^{2}}{2!} = 0.224$"],
  ["x^2-4!=0", "$x^{2} - 4 \\ne 0$"],
  ["1/2!=2/3", "$\\frac{1}{2} \\ne \\frac{2}{3}$"],
  ["(x-2)!=x^2", "$\\left( x - 2 \\right) \\ne x^{2}$"],
  ["mu-5!=0", "$\\mu - 5 \\ne 0$"],
  ["1!=2", "$1 \\ne 2$"],
  ["5/2!=3", "$\\frac{5}{2} \\ne 3$"],
  ["2^3!=64", "$2^{3} \\ne 64$"],
  ["5≠120", "$5 \\ne 120$"],
  ["df/dx = 2x", "$\\frac{d f}{d x} = 2 x$"],
  ["P = F/dA", "$P = \\frac{F}{d} A$"],
  ["2 10/5", "$\\frac{2 \\cdot 10}{5}$"],
  ["3 x 10^2 + 2 x 10 + 1", "$3 \\cdot 10^{2} + 2 \\cdot 10 + 1$"],
  ["log_{2}{8}", "$\\log_{2}\\left( 8 \\right)$"],
  ["sum_{i=1}^{n}{x_i}", "$\\sum_{i = 1}^{n} x_{i}$"],
  ["sum_{i=1}^{n} {x_i}", "$\\sum_{i = 1}^{n} x_{i}$"],
  ["f(x)!=2^3", "$f\\left( x \\right) \\ne 2^{3}$"],
  ["x ∈ {1,2}", "$x \\in \\left\\{ 1, 2 \\right\\}$"],
  ["x ∈ {1,2}{3,4}", "$x \\in \\left\\{ 1, 2 \\right\\} \\left\\{ 3, 4 \\right\\}$"],
  ["A = {1,2}", "A = {1,2}"],
  ["x^{1,2}", "$x^{1, 2}$"],
  ["x = 3/4 I think", "$x = \\frac{3}{4}$ I think"],
  ["$\\frac{1}{2}$", "$\\frac{1}{2}$"],
  ["$t^*$ is 2.1", "$t^*$ is 2.1"],
]) assert.equal(sentMaths(typed), text);

for (const [keys, text] of [
  ["sin^2 a is", "$\\sin^{2} a$ is"],
  ["cos^2 A.", "$\\cos^{2} A$."],
  ["sin^(-1) a is", "$\\sin^{-1} a$ is"],
  ["log_{2} a is", "$\\log_{2} a$ is"],
  ["sin^2 A = 1 - cos^2 A so", "$\\sin^{2} A = 1 - \\cos^{2} A$ so"],
]) assert.equal(sentMaths(typedOut(keys)), text, `typed key by key: ${keys}`);

const WORDS = [
  "I choose 5", "N/A", "what is that", "What is the mean?", "the max is 4", "and/or both", "it is a line", "No", "YEP",
  "a 50% chance", "see page 3/4", "Question 2/5 is wrong", "95% CI", "sum of squares", "root cause", "12/08/2026", "10 cm", "t = 5 ms", "at 2 pm", "the sum I get is 5",
  "sum of my xy", "log in", "chat about it", "`x^2`",
];
for (const words of WORDS) {
  assert.equal(sentMaths(words), words, `words, not maths: ${words}`);
  assert.equal(typedOut(words), words, `words stay as they are typed: ${words}`);
  assert.equal(mathsAmongWords(words), false, words);
}
for (const words of ["see https://example.com/a_b^2", "/magnesium:plan x^2", "sqrt No"]) assert.equal(sentMaths(words), words);
assert.equal(mathsAmongWords("the odds are 3/4"), true);

for (const [keys, line] of [
  ["(xbar - mu)/(sigma/sqrt n)", "(x̄ - μ)/(σ/√n)"],
  ["x^2 + y_1", "x² + y₁"],
  ["betahat_1 <= 2", "β̂₁ ≤ 2"],
  ["the total is sum i=1 to n x_i", "the total is ∑i=1 to n xᵢ"],
  ["5!=120", "5!=120"],
  ["1/2 != 2/3", "1/2 ≠ 2/3"],
  ["0!=1", "0≠1"],
  ["x1!=120", "x1≠120"],
  ["x^2-4!=0", "x²-4≠0"],
  ["5!=120 so 6!=720", "5!=120 so 6!=720"],
  ["$a <= b$ and b != c", "$a <= b$ and b ≠ c"],
  ["$$\nx <= 2", "$$\nx <= 2"],
]) assert.equal(typedOut(keys), line, keys);

for (const [latex, line] of [
  ["\\frac{\\bar{x}-\\mu}{2}", "(xbar - mu)/2"],
  ["\\sin^{-1}(x)", "sin^(-1)(x)"],
  ["V_{max}=4", "V_(max)=4"],
  ["x = 5", "x = 5"],
  ["\\frac{\\placeholder{}}{2}", "/2"],
  ["x\\in\\left\\{1,2\\right\\}", "x ∈ {1,2}"],
  ["\\weird{a}", "$\\weird{a}$"],
]) assert.equal(lineFromTex(latex), line);
assert.equal(sentMaths(lineFromTex("5\\ne120")), "$5 \\ne 120$");
assert.equal(fieldMaths("2\\cdot\\exponentialE^{-x}"), "2\\cdot e^{-x}");
assert.deepEqual(fieldFromLine("so z is (xbar-mu)/"), { before: "so z is ", tex: "\\frac{\\bar{x} - \\mu}{\\placeholder{}}" });

for (const [asked, type] of [["mean", "xbar"], ["std", "sigma"], ["not equal", "!="], ["sq", "sqrt n"], ["y-hat", "yhat"], ["infinity", "inf"], ["what", undefined]]) assert.equal(findSymbols(asked)[0]?.type, type, asked);
assert.deepEqual(wordsFor(["\\frac{K_m}{V_{max}}", "\\mu_0 \\le \\bar{x}"]).map((each) => each.type), ["xbar", "mu", "<=", "K_m", "V_max", "a/b"]);

for (const before of ["", "const x = 1 /* can't */ + ", "f(x) // can't\n + ", "a / b + ", "s.replace(/'/g, b) + "]) assert.equal(wholeTex(`${before}'$\\beta$'`), `${before}'$\\\\beta$'`, before);

assert.equal(wholeTex("'echo $HOME\\nls'"), "'echo $HOME\\nls'");
assert.equal(wholeTex("'$\\nu \\le \\frac{1}{2}$'"), "'$\\\\nu \\\\le \\\\frac{1}{2}$'");

console.log("maths: ok");
