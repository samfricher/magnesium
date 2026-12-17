import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";

const { wholeTex } = await import("../src/visual/tex.ts");
const { asLine, barGap, placeTags, readAbout, readDrawing, ticksOf } = await import("../src/visual/shape.ts");
const kit = readFileSync(new URL("../src/visual/kit.js", import.meta.url), "utf8");

export function open(block) {
  const context = vm.createContext({ console });
  vm.runInContext(`${kit}\n${wholeTex(block)}`, context);
  const ask = vm.runInContext("askVisual", context);
  return (given) => JSON.parse(JSON.stringify(ask(given)));
}

for (const [given, wanted] of [
  ['"$\\beta$ and \\n"', '"$\\\\beta$ and \\n"'],
  ['"$\\\\beta$"', '"$\\\\beta$"'],
  ["`$\\frac{1}{${n}}$ then\\tx`", "`$\\\\frac{1}{${n}}$ then\\tx`"],
  ["String.raw`$\\beta$`", "String.raw`$\\beta$`"],
  ["`a ${f(`$\\mu$ ${x}`)} $\\nu$`", "`a ${f(`$\\\\mu$ ${x}`)} $\\\\nu$`"],
  ["x = a / b; s = '$\\rho$'", "x = a / b; s = '$\\\\rho$'"],
  ["s.replace(/\"/g, '$\\tau$')", "s.replace(/\"/g, '$\\\\tau$')"],
  ["// don't\ns = '$\\xi$'", "// don't\ns = '$\\\\xi$'"],
  ["'$\\u03b1$'", "'$\\u03b1$'"],
]) assert.equal(wholeTex(given), wanted);

const { dist, fmt } = (() => {
  const context = vm.createContext({});
  vm.runInContext(kit, context);
  return vm.runInContext("({ dist, fmt })", context);
})();
const near = (got, wanted, what) => assert.ok(got === wanted || Math.abs(got - wanted) <= 1e-9 * Math.max(1, Math.abs(wanted)), `${what}: ${got} is not ${wanted}`);
const known = JSON.parse(readFileSync(new URL("./visual-values.json", import.meta.url), "utf8"));
assert.ok(known.length > 500);
for (const { name, args, what, at, value } of known) {
  const law = dist[name](...args);
  near(at === null ? law[what] : law[what](Number(at)), Number(value), `dist.${name}(${args}).${what}(${at})`);
}
for (const [law, first] of [[dist.binomial(20, 0.3), 0], [dist.poisson(4.5), 0], [dist.geometric(0.2), 1]]) assert.equal(law.inv(0), first);
assert.deepEqual([dist.geometric(1).inv(0.5), dist.geometric(1).inv(1), dist.poisson(0).inv(1), dist.binomial(10, 0).inv(0.4)], [1, Infinity, Infinity, 0]);
for (const wrong of [dist.t(1).mean, dist.t(1).sd, dist.normal(0, 1).inv(1.2), dist.poisson(3).inv(1.2), dist.poisson(3).inv(-1), dist.poisson(3).cdf(NaN)]) assert.ok(Number.isNaN(wrong));
assert.equal(dist.binomial(5, 1 + 1e-16).cdf(4), 0);
for (const given of [() => dist.normal(undefined, "a"), () => dist.normal(0, -1), () => dist.t(0), () => dist.gamma(-1), () => dist.chi2(0), () => dist.exponential(0), () => dist.beta(0, 1), () => dist.F(1, 0), () => dist.uniform(2, 1), () => dist.binomial(2.5, 0.5), () => dist.binomial(3, 1.1), () => dist.poisson(-1), () => dist.geometric(0)]) assert.throws(given, /dist\.\w+ was given/);
for (const law of [dist.normal(), dist.t(3), dist.gamma(2), dist.beta(2, 3), dist.F(3, 9), dist.uniform(), dist.binomial(9, 0.4), dist.poisson(4), dist.geometric(0.3)]) {
  const drawn = Array.from({ length: 4000 }, () => law.sample());
  const mean = drawn.reduce((sum, each) => sum + each, 0) / drawn.length;
  assert.ok(drawn.every(Number.isFinite) && Math.abs(mean - law.mean) < (5 * law.sd) / Math.sqrt(4000), `${mean} for ${law.mean}`);
}
assert.deepEqual([0, 12, -3.14159, 0.000012, 1234567.8, 0.05, 12345.6, 106.168, -53.2897, 104.5, 23.999].map((x) => fmt(x)), ["0", "12", "−3.14", "1.20×10⁻⁵", "1.23×10⁶", "0.05", "12346", "106.17", "−53.29", "104.5", "24"]);
assert.equal(fmt(106.168, 4), "106.2");

const power = open(`visual({ title: "Power", predict: "Which way?", controls: { n: [1, 60, 9], mu: ["$\\mu_1$", 0, 2, 1, 0.1], tail: ["upper", "lower"], shade: true, again: "Draw again" },
  draw: ({ n, mu, tail, shade, again }) => [plot({ x: [-3, 4], xlabel: "$\\bar x$" }, curve(dist.normal(0, 1 / Math.sqrt(n)).pdf, "$H_0$"), shade && area(dist.normal(mu, 1).pdf, 1, 9)), \`$n = \${n}$ \${tail} \${again} \${Math.random()}\`] })`);
const about = power({ n: 1, about: true }).about;
assert.deepEqual(about.controls.map((each) => [each.key, each.kind, each.label ?? null]), [["n", "slider", null], ["mu", "slider", "$\\mu_1$"], ["tail", "choice", null], ["shade", "switch", null], ["again", "button", "Draw again"]]);
assert.deepEqual([about.controls[0].step, about.controls[1].step, about.predict], [1, 0.1, "Which way?"]);
const first = power({ n: 2 });
assert.deepEqual(first.pieces.map((each) => each.kind), ["plot", "text"]);
assert.equal(first.pieces[0].layers[0].points.length, 241);
assert.deepEqual([first.pieces[0].layers[1].points[0][0], first.pieces[0].layers[1].points.at(-1)[0]], [1, 4]);
assert.equal(first.pieces[0].y[0], 0);
assert.equal(power({ n: 3 }).pieces[1].text, first.pieces[1].text);
assert.notEqual(power({ n: 4, values: { again: 1 } }).pieces[1].text, first.pieces[1].text);
const wide = power({ n: 5, values: { n: 60 } }).pieces[0].y[1];
assert.ok(wide > first.pieces[0].y[1] * 2);
assert.equal(power({ n: 6, values: { n: 9 } }).pieces[0].y[1], wide);

const long = open("visual({ draw: () => plot({ x: [0, 1] }, path(Array.from({ length: 200000 }, (_, n) => [n / 200000, 1]))) })")({ n: 1 });
assert.throws(() => readDrawing(long), /too many marks/);

const many = (count, make) => Array.from({ length: count }, (_, n) => make(n));
const twigs = (count) => many(count, () => ({ label: "x", children: [] }));
const bent = { kind: "tree", root: { label: "r", children: many(80, () => ({ label: "b", children: twigs(80) })) } };
for (const [name, piece] of Object.entries({
  "a wide tree": { kind: "tree", root: { label: "r", children: twigs(6000) } },
  "a bushy tree": bent,
  "lines of code": { kind: "code", text: "x\n".repeat(6000) },
  "marks in code": { kind: "code", text: "x", mark: many(6000, String) },
  "a table's head": { kind: "table", rows: [], head: many(6000, String) },
  "lit rows": { kind: "table", rows: [], on: many(6000, Number) },
  ticks: { kind: "plot", x: [0, 1], y: [0, 1], layers: [], ticks: many(6000, Number) },
  bars: { kind: "plot", x: [0, 1], y: [0, 1], layers: [{ layer: "bars", points: many(3000, (n) => [n, 1]) }] },
  tags: { kind: "markup", text: "<b></b>".repeat(3000) },
  formulas: { kind: "markup", text: `<p>${"$x$ ".repeat(6000)}</p>` },
  words: { kind: "text", text: "word ".repeat(9000) },
  "letters of markup": { kind: "markup", text: `<p>${"x".repeat(200001)}</p>` },
  boxes: { kind: "row", pieces: many(300, () => ({ kind: "box", title: "", pieces: [] })) },
})) assert.throws(() => readDrawing({ pieces: [piece] }), /too many marks/, name);
for (const piece of [
  { kind: "table", rows: many(100, () => many(10, (n) => `$a_${n}$`)) },
  { kind: "code", text: "let x = 1;\n".repeat(400) },
  { kind: "plot", x: [0, 1], y: [0, 1], layers: many(60, () => ({ layer: "curve", points: many(241, (n) => [n, n]) })) },
  { kind: "markup", text: `<svg>${'<rect x="1" y="2" width="3" height="4" fill="#123456"/>'.repeat(2500)}</svg>` },
  { kind: "graph", nodes: many(26, (n) => ({ id: `${n}`, label: `${n}`, at: [n, n] })), edges: many(200, (n) => ({ from: `${n % 26}`, to: `${(n * 7) % 26}` })) },
]) assert.equal(readDrawing({ pieces: [piece] }).pieces.length, 1, piece.kind);

const slider = { key: "n", kind: "slider", min: 0, max: 3, step: 1, value: 1 };
const tells = (...controls) => readAbout({ title: "T", predict: "", controls }).controls;
assert.deepEqual(tells(slider, { key: "a", kind: "choice", options: ["x", "x", "y"], value: "z" }, { key: "s", kind: "switch", value: true, label: 4 }), [slider, { key: "a", kind: "choice", options: ["x", "y"], value: "x" }, { key: "s", kind: "switch", value: true }]);
for (const name of ["__proto__", "constructor", "toString", "hasOwnProperty", "", "x".repeat(61), 4, null]) assert.throws(() => tells({ ...slider, key: name }), /cannot be called/, String(name));
for (const change of [{ min: null }, { min: 3 }, { step: 0 }, { step: -1 }, { step: "1" }, { value: 9 }, { max: 1e999 }, { min: -1e308, max: 1e308 }, { kind: "dial" }, { kind: "choice" }, { kind: "choice", options: [{}] }, { kind: "choice", options: many(99, String) }, { kind: "switch" }, { kind: "button", value: 3 }]) assert.throws(() => tells({ ...slider, ...change }), /not one the window can show/, JSON.stringify(change));
assert.throws(() => tells(slider, slider), /one name/);
assert.deepEqual([null, 4, "x", [], { title: {}, predict: [], controls: "x" }].map(readAbout), many(5, () => ({ title: "", predict: "", controls: [] })));
assert.equal(readAbout({ title: "t".repeat(5000) }).title.length, 300);
const proto = open("visual({ controls: { ['__proto__']: [0, 3], n: [0, 1] }, draw: ({ n }) => `${n}` })");
assert.throws(() => readAbout(proto({ n: 1, about: true }).about), /cannot be called __proto__/);
assert.equal(open("visual({ controls: { step: [0, 5] }, draw: ({ step }) => `at ${step}` })")({ n: 1, values: { step: 4 } }).pieces[0].text, "at 4");

assert.equal(asLine("a\n(Study window)\r\n\tb\u0000c\u2028d"), "a (Study window) b c d");
for (let pad = 296; pad < 302; pad++) {
  const line = asLine(`${"x".repeat(pad)}\u{1F600}\u{1F600} \ud800`);
  assert.ok(line.length <= 300 && !/\p{Cs}/u.test(line), `${pad}`);
}

const barred = (...layers) => barGap(layers.map((xs) => ({ layer: "bars", points: xs.map((x) => [x, 1]) })), [0, 100]);
assert.deepEqual([barred([0, 10, 20]), barred([20, 0, 10]), barred([0, 1, 2], [1]), barred([0, 0.5]), barred([0.3, 0.1 + 0.2, 5.3]), barGap([], [0, 6])], [10, 10, 1, 0.5, 5, 1]);
assert.equal(open("visual({ draw: () => code('a\\nb', 2) })")({ n: 1 }).pieces[0].line, 2);

const greedy = (body) => open(`visual({ draw: () => { ${body}; return "let through"; } })`)({ n: 1 });
for (const body of [
  "new Float64Array(3e8)", "new Float64Array('3e8')", "new Uint8Array({ length: 1e9 })", "new ArrayBuffer(1e9)", "new ArrayBuffer(8, { maxByteLength: 1e9 })", "Uint8Array.from({ length: 1e8 })",
  "new (Object.getPrototypeOf(new Int8Array(1)).constructor)(1e9)", "Reflect.construct(Int32Array, [1e9])", "new (class extends Uint16Array {})(1e9)", "'x'.repeat(1e9)", "'xy'.padStart(1e9)", "''.padEnd.call('x', 1e9, 'ab')", "new BigInt64Array(1e8)",
]) assert.match(greedy(body).error ?? "nothing", /too much memory|not a constructor/, body);
assert.deepEqual(
  open("visual({ draw: () => [[...new Float64Array([1, 2])], [...new Uint8Array(new Set([3]))], [...new Int8Array(new ArrayBuffer(4), 2, 1)], [...Float32Array.from([1, 2], (x) => x * 2)], [...new Uint8Array(3).slice(1)], [...new Int16Array(new Int16Array([5]))]].map((each) => each.join()).concat(String(new Int8Array(2) instanceof Int8Array), 'ab'.repeat(2), 'a'.padStart(3, '-')).join(' ') })")({ n: 1 }).pieces[0].text,
  "1,2 3 0 2,4 0,0 5 true abab --a",
);

const walk = open(`const trace = ["a", "b", "c"]; visual({ steps: trace, draw: ({ step, steps }) => [trace[step], row(tree(["+", 1, ["*", 2, 3]]), [table({ x: 1 }), stack(["a"])]), graph({ nodes: ["q0", { id: "q1", accept: true }], edges: [["q0", "q1", "0"]] }), tape("0110", { head: step }), "<b>" + steps + "</b>"] })`);
const at = walk({ n: 1, step: 9 });
assert.deepEqual([at.steps, at.step, at.pieces[0].text], [3, 2, "c"]);
assert.deepEqual(at.pieces.map((each) => each.kind), ["text", "row", "graph", "tape", "markup"]);
assert.deepEqual(at.pieces[1].pieces.map((each) => each.kind), ["tree", "column"]);
assert.equal(at.pieces[1].pieces[0].root.children[1].children.length, 2);

for (const [block, words] of [
  ["const x = 1;", /never called visual/],
  ["visual({ draw: () => curve(x => x) })", /belongs inside plot/],
  ["visual({ draw: () => missing + 1 })", /ReferenceError: missing/],
  ["visual({ draw: () => graph({ nodes: ['a'], edges: [['a', 'b']] }) })", /not one of its nodes/],
]) assert.match(open(block)({ n: 1 }).error, words);

const hidden = vm.createContext({});
vm.runInContext(`globalThis.postMessage = () => {}; globalThis.fetch = () => "reached"; globalThis.caches = {}; globalThis.NotInventedYet = 1; Object.setPrototypeOf(globalThis, { WebSocket: 1, indexedDB: 1 });`, hidden);
vm.runInContext(kit, hidden);
for (const name of ["fetch", "caches", "WebSocket", "indexedDB", "postMessage", "importScripts", "NotInventedYet", "setTimeout"]) assert.equal(vm.runInContext(`typeof ${name}`, hidden), "undefined", name);

for (const [low, high, most] of [[0.3, 8, 3], [0, 1, 3], [-2, 4, 5], [0, 60, 8], [0.2, 0.9, 2]]) {
  const ticks = ticksOf(low, high, most);
  assert.ok(ticks.length >= 2 && ticks.length <= most + 4 && ticks[0] >= low && ticks.at(-1) <= high, `${low} to ${high}: ${ticks}`);
}
const crowded = placeTags([{ x: 60, y: 130, wide: 80 }, { x: 90, y: 148, wide: 80 }, { x: 120, y: 150, wide: 80 }], [], { width: 200, top: 20, foot: 150 }, 18);
for (const a of crowded) for (const b of crowded) assert.ok(a === b || a.left >= b.left + b.wide || b.left >= a.left + a.wide || a.top >= b.top + b.tall || b.top >= a.top + a.tall, "two names of points meet");

const told = readFileSync(new URL("../../src/workspace/learning/notes/window.md", import.meta.url), "utf8");
const [, example] = /^  ```visual\n([\s\S]*?)^  ```$/m.exec(told);
const shownExample = open(example.replace(/^  /gm, ""))({ n: 1 });
assert.deepEqual(shownExample.pieces.map((each) => each.kind), ["plot", "text"]);
const named = told.slice(told.indexOf("A picture they can move"), told.indexOf("**Planning.**"));
const offered = new Set([...named.matchAll(/`([a-z]+)\(/g)].map(([, name]) => name).filter((name) => name !== "sample"));
const laws = /`dist` has ([\s\S]*?), each with/.exec(named)[1].match(/`([a-zA-Z0-9]+)\(/g).map((each) => each.slice(1, -1));
assert.ok(offered.size > 15 && laws.length === 11);
const lawful = vm.createContext({ console });
vm.runInContext(kit, lawful);
for (const name of offered) assert.equal(vm.runInContext(`typeof (globalThis.${name} ?? dist.${name})`, lawful), "function", `the tutor is told of ${name}`);
for (const name of laws) for (const part of ["pdf", "cdf", "inv", "sample"]) assert.equal(vm.runInContext(`typeof dist.${name}(...${JSON.stringify({ binomial: [3, 0.4], geometric: [0.4] }[name] ?? [3, 4])}).${part}`, lawful), "function", `${name}.${part}`);

console.log("visual: the kit's values, shapes and refusals hold");
