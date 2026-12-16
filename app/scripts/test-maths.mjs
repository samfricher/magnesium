import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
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
const { buildUp, enclosed, fieldFromLine, fieldMaths, fieldShortcuts, findSymbols, fromTex, lineFromTex, mathsAmongWords, previewOf, putFor, readLine, sentMaths, symbolRows, typeOnto, wordsFor, texSpans } =
  await import("../src/maths.ts");
const { sentWords } = await import("../src/lesson.ts");
const { cleanPrefs } = await import("../src/prefs.ts");
const { closeScripts } = await import("../src/spacing.ts");
const { drawFormula } = await import("../src/render.ts");

const { default: temml } = await import("temml");
const draw = (tex, displayMode = false) => temml.renderToString(tex, { displayMode, wrap: displayMode ? "none" : "tex", throwOnError: true, trust: false });
const unspaced = (drawn) => drawn.replace(/ class="spaced-(?:rel|bin)"/g, "").replace(/spaced-(?:rel|bin) /g, "").replace(/ [lr]space="[^"]*"/g, "");
for (const [tex, sign, spaced] of [["A \\le_p B", "≤", "rel"], ["A \\le_{x^{y_1}} B", "≤", "rel"], ["a <_2 b", "&lt;", "rel"], ["M \\otimes_R N", "⊗", "bin"], ["a +_{\\to_n} b", "+", "bin"], ["N \\trianglelefteq_c G", "⊴", "rel"], ["a \\mathrel{R}_p b", "R", "rel"], ["a \\mid_p b", "|", "bin"]]) {
  const drawn = closeScripts(draw(tex));
  assert.match(drawn, new RegExp(`<msub class="spaced-${spaced}"><mo[^>]* lspace="0em" rspace="0em">${sign.replace(/[+|]/g, "\\$&")}</mo>`), tex);
}
for (const tex of ["\\sum_i x_i", "\\lim_{n} a_n", "\\max_x f", "(a)_2", "x_1^2", "\\|x\\|_2"]) assert.equal(closeScripts(draw(tex)), draw(tex), tex);
let spacings = 0;
for (const sign of ["\\le", "<", "=", "\\to", "\\vdash", "\\mid", "\\subseteq", "+", "\\times", "\\otimes", "\\nleq", "\\mathrel{R}", "\\sum", "\\lim", "\\overset{p}{\\to}", "|"])
  for (const script of ["_p", "^*", "_{m}^{p}", "'", "_{x^{y_1}}", "_{\\le_p}", "_{\\frac{1}{2}}"])
    for (const around of [(o) => o, (o) => `A ${o} B`, (o) => `${o} B`, (o) => `A ${o}`, (o) => `R_{${o}}`, (o) => `A_{${o}}^2`, (o) => `\\frac{${o}}{2}`, (o) => `\\sqrt[${o}]{${o}}`, (o) => `\\hat{${o}}`, (o) => `\\overset{${o}}{x}`, (o) => `\\begin{pmatrix} ${o} & a ${o} b \\end{pmatrix}`, (o) => `\\begin{aligned} A &${o} B \\\\ &${o} C \\end{aligned}`, (o) => `A \\mathrel{${o}} B`])
      for (const displayMode of [false, true]) {
        const drawn = draw(around(`${sign}${script}`), displayMode);
        const closed = closeScripts(drawn);
        assert.equal(unspaced(closed), unspaced(drawn), around(`${sign}${script}`));
        assert.equal(drawFormula(around(`${sign}${script}`), displayMode), closed, around(`${sign}${script}`));
        if (closed !== drawn) spacings += 1;
      }
assert.ok(spacings > 2000, `${spacings} formulas were spaced`);

const EM = { em: 1, rem: 1, ex: 0.5, ch: 0.5, mu: 1 / 18, px: 1 / 16, pt: 1 / 12, bp: 1 / 12, pc: 1, in: 6, cm: 6 / 2.54, mm: 0.6 / 2.54 };
const lengths = (drawn) => [...drawn.matchAll(/<[^>]+>/g)].flatMap(([tag]) => [...tag.matchAll(/="([^"]*)"/g)]).flatMap(([, value]) => [...value.matchAll(/([+-]?)(\d+\.?\d*(?:e[+-]?\d+)?|\.\d+)(em|rem|ex|ch|mu|px|pt|bp|pc|in|cm|mm)(?![a-z])/g)].map(([, , size, unit]) => Number(size) * EM[unit]));
for (const tex of ["\\rule{1cm}{17000cm}", "\\rule{1in}{43000in}", "\\rule{1mm}{1699mm}", "\\rule[-9000em]{1em}{1em}", "\\raisebox{-9000em}{x}", "\\raisebox{20cm}{x}", "\\hspace{17000cm}", "\\kern-9000em x", "\\lower 900cm x", "\\raise 900cm x", "a \\above 900cm b", "\\genfrac{(}{)}{900cm}{0}{a}{b}", "\\rule{1cm}{1000000000000000000000000cm}", "\\def\\arraystretch{900}\\begin{matrix} a \\\\ b \\end{matrix}", "\\mkern9000mu x", "\\rule{9000pt}{1pc}"])
  for (const display of [false, true]) {
    const most = Math.max(...lengths(drawFormula(tex, display)));
    assert.ok(most <= 50.0001, `${tex} draws a length of ${most} em`);
  }
for (const [tex, kept] of [["\\rule{1px}{451px}", 'height="451px"'], ["\\rule{1px}{-451px}", 'height="-451px"'], ["\\rule{2em}{3pt}", 'width="2em" height="2.9888pt"'], ["\\rule{20cm}{1mm}", 'width="20cm"'], ["\\text{900cm}", "<mtext>900cm</mtext>"]]) assert.ok(drawFormula(tex, false).includes(kept), `${tex}: ${drawFormula(tex, false)}`);
const row = Array.from({ length: 16 }, (_, n) => `a_{${n}}`).join(" & ");
for (const tex of [`\\begin{pmatrix} ${Array(16).fill(row).join(" \\\\ ")} \\end{pmatrix}`, `\\begin{aligned} ${Array.from({ length: 40 }, (_, n) => `f_{${n}}(x) &= \\int_0^x g(t)\\,dt + ${n} \\\\`).join(" ")} \\end{aligned}`, "\\def\\arraystretch{3}\\begin{array}{c|c|c} 1 & 2 & 3 \\\\ \\hline 4 & 5 & 6 \\end{array}", "\\mathrm{CH_3COOH} \\xrightarrow[\\text{a long condition written under the arrow}]{\\mathrm{H_2SO_4},\\ \\Delta} \\mathrm{CH_3COOC_2H_5}", "V_{out} = V_{in}\\,\\frac{R_2}{R_1 + R_2} \\qquad\\qquad\\qquad I = \\frac{V}{R}", "\\hspace{10cm} x \\rule{20cm}{0.4pt} \\rule[-2cm]{1pt}{6cm} \\raisebox{3cm}{x} \\kern-2em y"])
  for (const display of [false, true]) assert.equal(drawFormula(tex, display), closeScripts(draw(tex, display)), tex.slice(0, 60));
for (const tex of ["\\frac{a}{b} \\le_p \\sum_i x_i", "\\begin{aligned} A &= B \\\\ &\\le C \\end{aligned}", "\\Big( x \\Big)", "x\\;y\\!z\\quad w", "\\boxed{x}", "\\colorbox{red}{x}", "\\begin{array}{c} a \\\\ b \\end{array}"]) assert.equal(drawFormula(tex, true), closeScripts(draw(tex, true)), tex);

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
for (const prose of ["the sum of squares ", "sum of ", "root cause ", "what is that ", "What is That ", "chat about it ", "the sum is 10 "]) assert.equal(typedInto(prose), prose, prose);
assert.equal(typedInto("as n -> inf "), "as n → ∞ ");
assert.equal(typedInto("the mean is mu "), "the mean is μ ");
assert.equal(typedInto("x ~~ 2 "), "x ≈ 2 ");
assert.equal(typedInto("sum i=1 to n x_i "), "∑i=1 to n xᵢ ");
assert.equal(typedInto("the total is sum x_i "), "the total is ∑xᵢ ");
assert.equal(typedInto("first line\nthe mean is mu "), "first line\nthe mean is μ ");
assert.equal(buildUp("mu", "u"), null);
assert.equal(buildUp("mu ", " "), "μ ");

assert.equal(fromTex("\\frac{a}{b}"), "(a/b)");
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
assert.equal(fromTex("K_m = 0.5 V_{\\max}"), "K_m = 0.5 V_(max)");
assert.equal(wordsFor(["\\sum_{i=1}^n x_i"], true)[0].type, "sum");
assert.equal(wordsFor(["plain words"]).length, 0);

const keys = fieldShortcuts({ xx: "\\times", pi: "\\pi" });
assert.equal(keys.xx, undefined);
assert.equal(keys.xbar, "\\bar{x}");
assert.equal(keys.betahat, "\\hat{\\beta}");
assert.equal(keys.inf, "\\infty");
assert.equal(keys.pi, "\\pi");

assert.deepEqual(
  texSpans("The half is $\\frac{1}{2}$, so\n\n$$\\begin{aligned}\na &= b\\\\\nc &= d\n\\end{aligned}$$ and \\$5").map(({ tex, display }) => [tex, display]),
  [["\\frac{1}{2}", false], ["\\begin{aligned}\na &= b\\\\\nc &= d\n\\end{aligned}", true]],
  "formulas in TeX are found inline and across lines",
);
assert.deepEqual(texSpans("a ticket is $5 and $6, or $ 7 $"), [], "money is not a formula");
assert.equal(sentMaths("$\\frac{1}{2}$").expr, sentMaths("1/2").expr, "a pasted formula alone is checked as the typed one is");
assert.deepEqual(sentMaths("$$\nx = 2\n$$"), { text: "$$\nx = 2\n$$", expr: sentMaths("x = 2").expr }, "maths inside a pasted formula is left as it is");
assert.equal(sentMaths("$t^*$ is 2.1 so x = 1/2").text.startsWith("$t^*$ is 2.1 so "), true);

const line = { text: "$\\frac{1}{2}$", files: [], quote: null, confidence: null, source: null, expr: "1/2", role: "answer", taskOpen: true };
assert.equal(sentWords(line).signals?.expr, "1/2");
assert.equal(sentWords({ ...line, role: "line" }).signals?.expr, "1/2");
assert.equal(sentWords({ ...line, role: "chat" }).signals?.expr, undefined);
assert.equal(sentWords({ ...line, role: "line", taskOpen: false }).signals?.expr, undefined);
assert.equal(sentWords({ ...line, files: ["a.png"] }).signals?.expr, undefined);
assert.equal(sentWords({ ...line, expr: null }).signals?.expr, undefined);

assert.equal(cleanPrefs({ maths: "field" }).maths, "built");
assert.equal(cleanPrefs({ maths: "drawn" }).maths, "built");
assert.equal(cleanPrefs({ maths: "grid" }).maths, "built");
assert.equal(cleanPrefs({}).maths, "built");
assert.equal(cleanPrefs({ maths: "plain" }).maths, "plain");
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

const untouched = ["see page 3/4", "Question 2/5 is wrong", "on p. 3/4.", "What is the mean?", "That is wrong", "No", "YEP", "LOW", "95% CI", "sum of squares", "root cause", "12/08/2026", "12/08", "10 cm", "the sum I get is 5"];
for (const line of untouched) assert.deepEqual(sentMaths(line), { text: line, expr: null }, line);
assert.deepEqual(sentMaths("Is x^2 = 4?"), { text: "Is $x^{2} = 4$?", expr: null });
assert.deepEqual(sentMaths("So 1/2"), { text: "So $\\frac{1}{2}$", expr: null });
assert.deepEqual(sentMaths("If x >= 0"), { text: "If $x \\ge 0$", expr: null });
assert.deepEqual(sentMaths("In 3/4 of cases"), { text: "In $\\frac{3}{4}$ of cases", expr: null });
assert.deepEqual(sentMaths("I'm 3/4 done"), { text: "I'm $\\frac{3}{4}$ done", expr: null });
assert.deepEqual(sentMaths("the odds are 3/4"), { text: "the odds are $\\frac{3}{4}$", expr: null });
assert.equal(sentMaths("np = 5").expr, "Eq(n*p, 5)");

for (const [typed, expr] of [
  ["sin^-1(x)", "asin(x)"],
  ["sin^(-1)(x)", "asin(x)"],
  ["cos^(-1)(x)", "acos(x)"],
  ["tan^(-1) x", "atan(x)"],
  ["sin^(2)(x)", "sin(x)**2"],
  ["sqrt xy", "sqrt(x*y)"],
  ["sin xy", "sin(x*y)"],
  ["cos wt", "cos(w*t)"],
  ["sum i=1 to n xy", "Sum(x*y, (i, 1, n))"],
  ["int 0 to 1 xy dx", "Integral(x*y, (x, 0, 1))"],
  ["int xy dx", "Integral(x*y, x)"],
  ["lim x->0 xy", "Limit(x*y, x, 0)"],
  ["2 xy + 1", "2*x*y + 1"],
  ["sum_i=1^n x_i", "Sum(x_i, (i, 1, n))"],
  ["sum_(i=1)^n x_i", "Sum(x_i, (i, 1, n))"],
  ["sum_i=0^inf x^i", "Sum(x**i, (i, 0, oo))"],
  ["int_0^1 x dx", "Integral(x, (x, 0, 1))"],
]) assert.equal(sentMaths(typed).expr, expr, typed);
for (const line of ["2 xy", "5 ms", "t = 5 ms", "Km = 2 mM", "at 2 pm", "sin OK", "sqrt No", "log in", "the sum is 5 ok", "the sum is 5 xy", "sum of my xy"]) {
  assert.deepEqual(sentMaths(line), { text: line, expr: null }, line);
  assert.equal(previewOf(line, true), null, line);
}
for (const [latex, expr, line] of [
  ["\\sin^{2}(x)", "sin(x)**2", "sin^(2)(x)"],
  ["\\sin^{-1}(x)", "asin(x)", "sin^(-1)(x)"],
  ["\\log_{2}(8)", "log(8, 2)", "log_(2)(8)"],
  ["\\ln^{2} x", "log(x)**2", "ln^2 x"],
  ["\\sigma^{2}", "sigma**2", "sigma^2"],
  ["\\mu_{0}", "mu_0", "mu_0"],
]) {
  assert.equal(fieldMaths(latex).expr, expr, latex);
  assert.equal(lineFromTex(latex), line, latex);
  assert.equal(sentMaths(lineFromTex(latex)).expr, expr, `${latex} back on the line`);
}
for (const kept of ["`a != b` ", "`x_1 + 1` ", "$a <= b$ ", "$x^2 + 1$ ", "$$x^2$$ ", "$mu$ ", "see `mu` ok "]) assert.equal(typedInto(kept), kept, kept);
assert.equal(typedInto("$a$ and b != c "), "$a$ and b ≠ c ");
assert.equal(typedInto("`code` then x^2 "), "`code` then x² ");
assert.equal(typedInto("line one `x\ny != z "), "line one `x\ny ≠ z ");
assert.equal(enclosed("(a + b)"), true);
assert.equal(enclosed("(a + b) + (c + d)"), false);
assert.equal(enclosed("((a + b) + (c + d))"), true);
assert.equal(sentMaths("F = ma").expr, "Eq(F, m*a)");

assert.deepEqual(sentMaths("equal to x^2"), { text: "equal to $x^{2}$", expr: null });
assert.deepEqual(sentMaths("tends to inf"), { text: "tends to $\\infty$", expr: null });
assert.deepEqual(sentMaths("from 0 to 1/2"), { text: "from 0 to $\\frac{1}{2}$", expr: null });
assert.equal(sentMaths("sum i=1 to n x_i").expr, "Sum(x_i, (i, 1, n))");
assert.equal(sentMaths("int from 0 to 1 x dx").expr, "Integral(x, (x, 0, 1))");

assert.deepEqual(sentMaths("x = 1/2\ny = 3/4"), { text: "$x = \\frac{1}{2}$\n$y = \\frac{3}{4}$", expr: "Eq(y, 3/4)" });
assert.deepEqual(sentMaths("1/2\n3/4"), { text: "$\\frac{1}{2}$\n$\\frac{3}{4}$", expr: "3/4" });
assert.deepEqual(sentMaths("I think\n\n2"), { text: "I think\n\n2", expr: "2" });
assert.equal(sentMaths("s/sqrt(n) = 10/5 = 2").expr, "2");
assert.equal(sentMaths("SE = s/sqrt(n) = 10/sqrt(25) = 2").expr, "2");
assert.equal(sentMaths("0 < x < 1").expr, "(0 < x) & (x < 1)");

assert.equal(sentMaths("sin^-1(x)").expr, "asin(x)");
assert.equal(sentMaths("cos^-1 x").expr, "acos(x)");
assert.equal(sentMaths("sin^2(x)").expr, "sin(x)**2");
assert.deepEqual(sentMaths("sqrt_3(x)"), { text: "$\\sqrt[3]{x}$", expr: "root(x, 3)" });
assert.equal(sentMaths("log_2(8)").expr, "log(8, 2)");
assert.equal(sentMaths("ln_2(8)").expr, null);

assert.deepEqual(sentMaths("∀x ∈ ℝ, x^2 >= 0"), { text: "$\\forall x \\in \\mathbb{R}, x^{2} \\ge 0$", expr: null });
assert.deepEqual(sentMaths("∂f/∂x"), { text: "$\\frac{\\partial f}{\\partial x}$", expr: null });
assert.deepEqual(sentMaths("A ∪ B"), { text: "$A \\cup B$", expr: null });
assert.deepEqual(sentMaths("90°"), { text: "$90^{\\circ}$", expr: null });
for (const row of symbolRows()) if (row.type === null && !"×·÷".includes(row.put)) assert.notEqual(previewOf(`x ${row.put} y`) ?? previewOf(`${row.put} x`) ?? previewOf(`x${row.put}`), null, `${row.put} is not drawn`);

assert.equal(lineFromTex("\\frac{\\bar{x}-\\mu}{\\frac{\\sigma}{\\sqrt{n}}}"), "(xbar - mu)/(sigma/(sqrt(n)))");
assert.equal(lineFromTex("\\frac{1}{2}"), "1/2");
assert.equal(lineFromTex("\\weird{a}"), "$\\weird{a}$");
assert.equal(lineFromTex("x\\in\\mathbb{R}"), "x ∈ ℝ");
for (const answer of answers) {
  const back = lineFromTex(answer.field.latex);
  if (!back.startsWith("$")) assert.equal(sentMaths(back).expr, fieldMaths(answer.field.latex).expr, `${answer.name}: field to line`);
}
assert.deepEqual(fieldFromLine("(xbar - mu)/"), { before: "", tex: "\\frac{\\bar{x} - \\mu}{\\placeholder{}}" });
assert.deepEqual(fieldFromLine("so z is (xbar-mu)/sigma"), { before: "so z is ", tex: "\\frac{\\bar{x} - \\mu}{\\sigma}" });
assert.equal(fieldFromLine("hello there"), null);

for (const [asked, type] of [["std", "sigma"], ["stddev", "sigma"], ["x-bar", "xbar"], ["p-hat", "phat"], ["y-hat", "yhat"], ["Y bar", "Ybar"], ["chi2", "chi^2"], ["chisq", "chi^2"]]) {
  assert.equal(findSymbols(asked)[0]?.type, type, asked);
}
for (const [asked, put] of [["deg", "°"], ["reals", "ℝ"], ["naturals", "ℕ"], ["integers", "ℤ"], ["empty", "∅"]]) assert.equal(findSymbols(asked)[0]?.put, put, asked);
assert.equal(findSymbols("what").length, 0);
assert.deepEqual(putFor("a/b"), { put: "/", tight: true });
assert.deepEqual(putFor("K_m"), { put: "K_m ", tight: false });

const shortcuts = fieldShortcuts({});
for (const word of ["what", "that", "chat", "What", "That", "Chat"]) assert.equal(shortcuts[word], undefined, word);
assert.equal(shortcuts.xdot, "\\dot{x}");
assert.equal(shortcuts.xvec, "\\vec{x}");
assert.deepEqual(
  wordsFor(["\\dot{x} \\ne \\vec{v} \\approx 2 \\to 0"]).map((each) => each.type),
  ["xdot", "vvec", "!=", "~~", "->"],
);

const long = Array.from({ length: 90 }, (_, n) => `x^${n + 2}`).join(" + ");
const sentLong = sentMaths(long);
assert.ok(new TextEncoder().encode(sentLong.expr).length > 400);
assert.equal(sentWords({ ...line, text: sentLong.text, expr: sentLong.expr }).signals?.expr, undefined);
assert.match(sentWords({ ...line, text: sentLong.text, expr: sentLong.expr }).text, /^\$x\^\{2\}/);
assert.equal(sentWords({ ...line, expr: "μ".repeat(201) }).signals?.expr, undefined);
assert.equal(sentWords({ ...line, expr: "x".repeat(400) }).signals?.expr, "x".repeat(400));

for (const alone of ["(xbar-mu)/(sigma/sqrt n)", "xbar +- 1.96 sigma/sqrt n", "sum_i=1^n x_i", "1/(1+(1/x))", "x in R"]) {
  let typed = "";
  for (const key of alone) {
    typed += key;
    typed = buildUp(typed, key) ?? typed;
    assert.equal(mathsAmongWords(typed), false, `maths alone is not among words while typed: ${JSON.stringify(typed)}`);
  }
}
for (const mixed of ["the odds are 3/4", "so z is (m-μ)/(σ/√n) which is 2.5", "first line\n3/4", "3/4 tot", "3/4 of the to"]) assert.equal(mathsAmongWords(mixed), true, `maths among words: ${JSON.stringify(mixed)}`);
for (const words of ["No", "see page 3/4", "the mean"]) assert.equal(mathsAmongWords(words), false, `nothing drawn: ${JSON.stringify(words)}`);

console.log("maths: ok");
