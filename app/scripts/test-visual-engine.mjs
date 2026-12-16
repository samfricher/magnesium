import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { registerHooks } from "node:module";
import vm from "node:vm";

const inline = (code) => ({ url: `data:text/javascript,${encodeURIComponent(code)}`, shortCircuit: true });
registerHooks({
  resolve(name, context, next) {
    if (name.endsWith("?raw")) return inline('export default "";');
    if (name === "../bridge") return inline("export const core = async () => globalThis.shell;");
    return next(name.startsWith(".") && !name.endsWith(".ts") ? `${name}.ts` : name, context);
  },
});

let clock = 0;
let timers = [];
let last = 0;
const settle = async () => {
  for (let n = 0; n < 40; n++) await null;
};
const pass = async (ms) => {
  const end = clock + ms;
  await settle();
  for (;;) {
    const next = timers.filter((each) => each.at <= end).sort((a, b) => a.at - b.at || a.id - b.id)[0];
    if (!next) break;
    timers = timers.filter((each) => each !== next);
    clock = Math.max(clock, next.at);
    next.run();
    await settle();
  }
  clock = end;
};
const hearers = new Set();
const workers = new Map();
let made = 0;
const answerOf = (source, ask) => (source.startsWith("hang") || (source.startsWith("grow") && !ask.about) ? null : ask.about ? { about: { title: source } } : { pieces: [source] });
const frame = {
  postMessage({ id, source, ask, stop }) {
    if (typeof source === "string") workers.set(id, { source: source.trim(), made: (made += 1), took: 0 });
    if (stop) workers.delete(id);
    const worker = workers.get(id);
    if (!ask || !worker) return;
    worker.asked = clock;
    const given = answerOf(worker.source, ask);
    if (given) setTimeout(() => workers.get(id) === worker && tell({ id, answer: { n: ask.n, ...given } }), worker.source.startsWith("slow") && !ask.about ? 3000 : 5);
  },
};
const tell = (data) => hearers.forEach((hear) => hear({ source: frame, data }));
globalThis.setTimeout = (run, ms = 0) => {
  timers.push({ id: (last += 1), at: clock + ms, run });
  return last;
};
globalThis.clearTimeout = (id) => {
  timers = timers.filter((each) => each.id !== id);
};
globalThis.window = { setTimeout, clearTimeout, addEventListener: (_name, hear) => hearers.add(hear), removeEventListener: (_name, hear) => hearers.delete(hear) };
globalThis.document = { createElement: () => ({ contentWindow: frame, setAttribute() {}, style: {}, remove() {} }), body: { appendChild: () => setTimeout(() => tell({ ready: true })) } };
Object.defineProperty(globalThis, "performance", { value: { now: () => clock } });
const MB = 2 ** 20;
let page = 100;
let readings = 0;
const grown = () => [...workers.values()].reduce((sum, each) => sum + (each.source.startsWith("grow") && each.asked !== undefined ? (clock - each.asked) * 4 : 0) + (each.kept ?? 0), 0);
globalThis.shell = {
  visualMemory: async () => {
    readings += 1;
    return (page + grown()) * MB;
  },
};

const { ask, stop, workers: alive } = await import("../src/visual/engine.ts");
const asked = (key, source, what = {}) => {
  const given = { answer: undefined };
  ask(key, source, what).then((answer) => (given.answer = answer));
  return given;
};

const first = asked("a", "hang");
await pass(100);
stop("a");
await settle();
assert.equal(first.answer.error, "stopped");
const second = asked("a", "a draws");
await pass(11_000);
assert.deepEqual(second.answer.pieces, ["a draws"]);
const before = workers.get("a").made;
const third = asked("a", "a draws");
await pass(6000);
assert.deepEqual([third.answer.pieces, workers.get("a")?.made], [["a draws"], before], "a worker started again was stopped by the timer of the one before it");
await pass(12_000);
assert.deepEqual([alive(), workers.size], [0, 0], "an idle worker is not put away");

const asksFirst = asked("s", "slow to draw", { about: true });
await pass(100);
assert.deepEqual(asksFirst.answer.about, { title: "slow to draw" });
const drawsFirst = asked("s", "slow to draw");
await pass(3100);
assert.deepEqual(drawsFirst.answer?.pieces, ["slow to draw"], `a first drawing of 3 s, after the question about the picture, was stopped: ${JSON.stringify(drawsFirst.answer)}`);
const drawsNext = asked("s", "slow to draw");
await pass(2100);
assert.match(drawsNext.answer?.error ?? "", /too long/, "a later drawing of 3 s was given the first drawing's time");
await pass(13_000);

const slow = asked("a", "hang");
await pass(4900);
assert.equal(slow.answer, undefined);
await pass(200);
assert.match(slow.answer.error, /too long/);
assert.equal(workers.size, 0);

readings = 0;
const quick = [];
for (let n = 0; n < 100; n++) {
  quick.push(asked("a", "a draws"));
  await pass(10);
}
assert.ok(quick.every((each) => each.answer.pieces));
assert.ok(readings > 2 && readings < 12, `${readings} readings of memory in a second of quick drawing`);

const greedy = asked("g", "grow");
await pass(60);
assert.equal(greedy.answer, undefined);
await pass(90);
assert.match(greedy.answer.error, /too much memory/);
assert.ok(!workers.has("g"));

await pass(13_000);
page = 100;
const beside = [asked("g", "grow"), asked("h", "hang")];
await pass(150);
assert.deepEqual([beside[0].answer, beside[1].answer, workers.size], [undefined, undefined, 0], "one of two was blamed before either was tried alone");
await pass(9000);
assert.match(beside[0].answer.error, /too much memory/);
assert.match(beside[1].answer.error, /too long/);

await pass(13_000);
const keeper = asked("k", "keeps");
await pass(400);
workers.get("k").kept = 900;
const again = asked("k", "keeps");
await pass(2000);
assert.deepEqual([keeper.answer.pieces, again.answer.pieces], [["keeps"], ["keeps"]], "a picture that kept memory between drawings is started afresh");
assert.equal(workers.get("k").kept, undefined);

await pass(13_000);
globalThis.shell.visualMemory = async () => null;
const unread = asked("a", "a draws");
const held = asked("g", "grow");
await pass(5100);
assert.deepEqual([unread.answer.pieces, held.answer.error], [["a draws"], "it ran for too long and was stopped"]);

tell({ id: "nobody", answer: { n: 1 } });
tell({ id: "__proto__", answer: { error: "x" } });
tell(null);
const long = asked("e", "hang");
await pass(10);
tell({ id: "e", answer: { error: "x".repeat(1e6) } });
await settle();
assert.equal(long.answer.error.length, 300);
const listed = asked("e", "hang");
await pass(10);
tell({ id: "e", answer: { error: Array.from({ length: 1e5 }, () => "x") } });
await settle();
assert.equal(listed.answer.error, "the block did not run", "an error that is not words was turned into words by the window");

const upward = [];
const framed = [];
let frameHears = null;
const up = { postMessage: (data) => upward.push(data) };
vm.runInNewContext(readFileSync(new URL("../src-tauri/visual/frame.js", import.meta.url), "utf8"), {
  window: { parent: up, addEventListener: (_name, hear) => (frameHears = hear) },
  Worker: class {
    constructor() {
      framed.push(this);
    }
    postMessage() {}
    terminate() {}
  },
  Blob: class {},
  URL: { createObjectURL: () => "blob:", revokeObjectURL() {} },
  setTimeout: () => 0,
});
frameHears({ source: up, data: { id: "f", source: "visual({})" } });
const huge = "y".repeat(33e6);
framed[0].onmessage({ data: { n: 1, error: huge } });
framed[0].onerror({ message: huge, preventDefault() {} });
const failures = upward.filter((each) => each.answer);
assert.deepEqual(failures.map((each) => [each.id, each.answer.n, each.answer.error.length]), [["f", 1, 300], ["f", undefined, 300]], "the frame passed a failure on at full length");

console.log("visual engine: what is started is stopped once, in time and within its memory");
