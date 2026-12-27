import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { build } from "vite";

const { answerLabel, stepsOf } = await import("../src/formats.ts");
const { citedIn } = await import("../src/cite.ts");
const { pageSizes } = await import("../src/pdf.ts");
const { SHOWN, sourceRef } = await import("../src/sources.ts");
const read = (path) => readFileSync(new URL(path, import.meta.url), "utf8");

for (const { name, body, closed = true, intro, steps, blank } of JSON.parse(read("./steps-cases.json")).cases) {
  const found = stepsOf(body, closed);
  const blanks = Object.fromEntries(found.steps.filter((step) => step.blank).map((step) => [step.n, step.wanted]));
  assert.deepEqual([found.intro, found.steps.map((step) => step.text), blanks], [intro, steps, blank], name);
}
assert.equal(answerLabel("```steps\n1. First.\n2. ?"), "Step 2");
assert.equal(answerLabel("```predict\nWhat happens?\n```"), "Your prediction");
assert.equal(answerLabel("````\n```steps\n1. ?\n```\n````"), null);

const files = read("../crates/core/src/files.rs");
const listed = (name) => Array.from(new RegExp(`const ${name}: [^=]*=\\s*&?\\[([^\\]]*)\\]`).exec(files)[1].matchAll(/"([a-z0-9]+)"/g), (each) => each[1]);
assert.deepEqual([...SHOWN].sort(), ["pdf", "png", "jpg", "jpeg", "gif", "webp", ...listed("TEXT_SOURCES"), ...listed("CODE_SOURCES")].sort(), "a citation is a link exactly when the window can show its file");
assert.deepEqual(sourceRef("Study/week%204.pdf#page=12&q=standard+error"), { path: "Study/week 4.pdf", page: 12, find: "standard error" });
assert.equal(sourceRef("labs/run.command"), null);
const page = ["The covariance, then the vari", "ance of ", "X. A sec-", "ond line"];
assert.deepEqual(citedIn(page, "Variance of X"), { first: { piece: 0, from: 25, to: 26 }, last: { piece: 2, from: 0, to: 1 }, words: 3, whole: true });
assert.equal(citedIn(page, "the second line of it")?.words, 2);
const slide = { width: 960, height: 540 };
const damaged = { numPages: 3, getPage: async (n) => (n === 2 ? Promise.reject(new Error("damaged")) : { getViewport: () => slide }) };
assert.deepEqual(await pageSizes(damaged), [slide, slide, slide], "one damaged page does not stop the others");
assert.equal(citedIn(["the Poincare\u0301 map"], "Poincaré map")?.whole, true);
assert.deepEqual(["50%%20rule.png", "a%23b.png"].map((href) => sourceRef(href).path), ["50% rule.png", "a#b.png"]);
assert.equal(citedIn(page, "nothing like this"), null);

if (process.platform !== "darwin") {
  console.log("replies: ok, without the checks that draw in WebKit");
  process.exit(0);
}

const DRAWN = [
  ["So $x_{max} = 5$, `$y$`, $5 and $6.", "<p>So [x_{\\text{max}} = 5], <code>$y$</code>, $5 and $6.</p>"],
  ["It is\n\n$$\nx^2\n$$\n\nand \\(a\\) \\[b\\]", '<p>It is</p>\n<span class="formula-display">[x^2]</span>\n<p>and [a] </p>\n<span class="formula-display">[b]</span>\n'],
  ["The set $\\{1, 2\\}$ and \\(x", "<p>The set [\\{1, 2\\}] and (x</p>"],
  [`Of $5, \\(${"\\,".repeat(30)}x\\)\n\nis`, `<p>Of $5, [${"\\,".repeat(30)}x]</p>\n<p>is</p>`],
  ["$\\badcommand{x}$", "<p>[undrawn \\badcommand{x}]</p>"],
  ["One.\n\n**Task:** Find $x$.\n\n- a", '<p>One.</p>\n<div class="task"><p class="task"><strong>Task</strong> Find [x].</p>\n<ul>\n<li>a</li>\n</ul>\n</div>'],
  ["```steps\nGiven $a$.\n1. One.\n2. $b = $ ?\n```", '<div class="fmt fmt-steps" data-format="steps"><p>Given [a].</p>\n<ol class="fmt-list"><li class="fmt-step" data-step="1"><p>One.</p>\n</li><li class="fmt-step fmt-blank" data-step="2">[b =] <span class="fmt-blank-words">Your step</span></li></ol></div>'],
  ["```compare\n## A\none\n## B\ntwo\n```", '<div class="fmt fmt-compare" data-format="compare"><div class="fmt-cases"><section class="fmt-case"><p class="fmt-case-title">A</p><p>one</p>\n</section><section class="fmt-case"><p class="fmt-case-title">B</p><p>two</p>\n</section></div></div>'],
  ["```visual\ndraw(`<b>`)\n```", '<div class="visual" data-source="draw(`&lt;b&gt;`)"></div>'],
  ["```mermaid\ngraph LR\n```", '<pre class="diagram-wait"><code class="language-mermaid">graph LR\n</code></pre>\n'],
  ["| a |\n|---|\n| $b$ |", '<div class="table"><table>\n<thead>\n<tr>\n<th>a</th>\n</tr>\n</thead>\n<tbody><tr>\n<td>[b]</td>\n</tr>\n</tbody></table></div>\n'],
  ["[Week 4](a.pdf#page=2) ![plot of $x$](https://e.com/p.png)", '<p><span class="source-shut" data-href="a.pdf#page=2">Week 4</span> <img alt="plot of x" data-src="https://e.com/p.png"></p>\n'],
  ["$\\rule{1cm}{17000cm}$", "<p>[\\rule{1cm}{17000cm}]</p>"],
];
const HOSTILE = [
  "<script>window.ran = 1</script><img src=x onerror='window.ran = 1'><svg onload='window.ran = 1'></svg><iframe src='https://e.com'></iframe>",
  "<a href='javascript:window.ran=1'>a</a> [b](javascript:window.ran=1) <math><mi onclick='window.ran = 1'>x</mi></math>",
  "$\\href{javascript:window.ran=1}{x}$ $\\includegraphics{https://e.com/x.png}$ $\\text{<img src=x onerror='window.ran = 1'>}$ $\\bad{<img src=x onerror='window.ran = 1'>}$",
  "![a](https://e.com/a.png) <style>@import 'https://e.com/a.css'</style> <p style='background: url(https://e.com/b.png)'>b</p> <video src='https://e.com/v'></video>",
  "```visual\n\"><img src=x onerror='window.ran = 1'>\n```\n\n```steps\n1. <img src=x onerror='window.ran = 1'>\n2. ?\n```",
];

const modules = ["render", "blocks", "taskRule"].map((name) => `export * from "${new URL(`../src/${name}.ts`, import.meta.url).pathname}";`);
const asEntry = { name: "entry", resolveId: (id) => (id.endsWith("/replies") ? id : null), load: (id) => (id.endsWith("/replies") ? modules.join("\n") : null) };
const built = { write: false, lib: { entry: "replies", formats: ["iife"], name: "replies" } };
const [{ output }] = await build({ configFile: false, logLevel: "error", build: built, plugins: [asEntry] });

const { webkit } = await import("playwright-core");
const browser = await webkit.launch();
const view = await browser.newPage();
const asked = [];
view.on("request", (request) => asked.push(request.url()));
await view.setContent("<main></main>");
await view.addScriptTag({ content: output[0].code });

const drawn = await view.evaluate((sources) => sources.map((source) => {
  const root = document.querySelector("main");
  root.innerHTML = replies.setSourcesApart(replies.renderMarkdown(source), false);
  if (root.scrollHeight > 5000) return `${root.scrollHeight}px high`;
  root.querySelectorAll(".formula").forEach((each) => each.replaceWith(`[${each.dataset.tex ?? `undrawn ${each.textContent}`}]`));
  return root.innerHTML;
}), DRAWN.map(([source]) => source));
DRAWN.forEach(([source, wanted], n) => assert.equal(drawn[n].trim(), wanted.trim(), source));

const unsafe = await view.evaluate((sources) => sources.flatMap((source) => {
  const root = document.querySelector("main");
  root.innerHTML = [replies.renderMarkdown(source), replies.renderInline(source), replies.renderPlain(source)].join("");
  root.querySelectorAll("*").forEach((each) => each.click?.());
  return Array.from(root.querySelectorAll("*")).flatMap((each) => Array.from(each.attributes, ({ name, value }) => `${name}=${value}`).filter((each) => /^on|^style=.*url|^(?:href|src)=javascript/i.test(each)));
}), HOSTILE);
await view.waitForTimeout(200);
assert.deepEqual({ unsafe, ran: await view.evaluate(() => window.ran ?? null), asked }, { unsafe: [], ran: null, asked: [] }, "a reply ran script or reached the network");

const STREAMED = "First $x^2$ and **bold** words.\n\n$$\\begin{aligned} a &= b \\end{aligned}$$\n\nSee [the slides](a.pdf) here:\n| $n$ | mean |\n|---|:--|\n| 1 | $x$ |\n\n**Task.** Find \\(y\\).\n\n```steps\n1. One.\n2. ?\n```\n\nThen say why.";
const streaming = await view.evaluate((whole) => {
  const root = document.createElement("div");
  const problems = [];
  let first = null;
  for (let end = 1; end <= whole.length; end++) {
    if (/[$*\\]/.test(whole[end - 1])) continue;
    const { text } = replies.holdBack(whole.slice(0, end));
    replies.drawBlocks(root, replies.renderMarkdown(text));
    const words = root.cloneNode(true);
    words.querySelectorAll(".formula[data-tex]").forEach((each) => each.remove());
    if (/\$|\*\*|\\|\]\(|\|/.test(words.textContent)) problems.push(`${end}: ${words.textContent.slice(-40)}`);
    if (end > 40) first ??= root.firstElementChild;
    if (first && root.firstElementChild !== first) problems.push(`the first paragraph was made again at ${end}`);
  }
  return problems.slice(0, 5);
}, STREAMED);
assert.deepEqual(streaming, [], "a reply shows half-written marks, or moves, while it streams");

const FOUND = [
  ["Good.\n\nIt cancels.\n\n**Task.** Expand $(x+4)(x+5)$.", "Expand $(x + 4)(x + 5)$.", ["Good.", "It cancels."], [2]],
  ["First.\n\nFind $V_{max}$ from the slope.\n\n## Why it helps\n\nIt reads off.", "Find $V_\\text{max}$ from the slope.", null, [1]],
  ["Take $x^2+5x+6$ apart.\n\n## Next\n\nRead on.", "5x+6", null, []],
];
const found = await view.evaluate((cases) => cases.map(([reply, task]) => {
  const root = document.createElement("div");
  root.innerHTML = replies.renderMarkdown(reply);
  document.body.append(root);
  const blocks = [...root.querySelectorAll("p, h2")];
  replies.drawTaskRule(root, task);
  const [top, height] = ["--task-top", "--task-height"].map((name) => parseFloat(root.style.getPropertyValue(name)));
  const middles = blocks.map((block) => block.getBoundingClientRect().top + block.offsetHeight / 2 - root.getBoundingClientRect().top);
  const ruled = middles.flatMap((middle, at) => (middle > top && middle < top + height ? [at] : []));
  const left = replies.liftTask(root, task) ? blocks.filter((block) => !block.closest("[data-lifted]")).map((block) => block.textContent) : null;
  return [left, ruled];
}), FOUND);
assert.deepEqual(found, FOUND.map(([, , left, ruled]) => [left, ruled]), "only the question goes to the card, and the rule stands beside it");
await browser.close();
console.log("replies: ok");
