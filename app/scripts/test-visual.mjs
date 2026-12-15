import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";

const { wholeTex } = await import("../src/visual/tex.ts");
const { placeTags, readDrawing, ticksOf } = await import("../src/visual/shape.ts");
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
const near = (got, wanted, what) => assert.ok(Math.abs(got - wanted) <= 1e-9 * Math.max(1, Math.abs(wanted)), `${what}: ${got} is not ${wanted}`);
const known = JSON.parse(readFileSync(new URL("./visual-values.json", import.meta.url), "utf8"));
assert.ok(known.length > 100);
for (const { name, args, what, at, value } of known) near(dist[name](...args)[what](at), value, `dist.${name}(${args}).${what}(${at})`);
assert.ok(Number.isNaN(dist.normal(0, 1).inv(1.2)));
assert.throws(() => dist.normal(undefined, "a"));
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
for (const name of laws) for (const part of ["pdf", "cdf", "inv", "sample"]) assert.equal(vm.runInContext(`typeof dist.${name}(3, 4).${part}`, lawful), "function", `${name}.${part}`);

console.log("visual: the kit's values, shapes and refusals hold");
