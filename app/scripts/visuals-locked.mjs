import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { join, resolve } from "node:path";

import { APP, openRun } from "./window.mjs";

for (const key of Object.keys(process.env)) if (/^(CLAUDE|ANTHROPIC)/.test(key)) delete process.env[key];
const [binary, outArg, runtimeProgram] = process.argv.slice(2);
if (!binary || !outArg || !existsSync(binary)) {
  console.error("usage: node scripts/visuals-locked.mjs <app-binary> <out-dir> [magnesium-binary]");
  process.exit(64);
}
const out = resolve(outArg);
mkdirSync(out, { recursive: true });

const reached = [];
const server = createServer((request, response) => {
  reached.push(`${request.method} ${request.url}`);
  response.setHeader("Access-Control-Allow-Origin", "*");
  response.end("ok");
});
await new Promise((done) => server.listen(0, "127.0.0.1", done));
const port = String(server.address().port);
const block = (name) => readFileSync(join(APP, "scripts/visuals", `${name}.js`), "utf8").trim().replaceAll("PORT", port);

const { run, problem, scratch, agent, launch, step, shoot, quit, settle } = openRun({ binary: resolve(binary), out, runtimeProgram: runtimeProgram && resolve(runtimeProgram), map: true });
const turn = { message: "talk", reply: { explained: ["week6-intervals.3"] } };
const fence = (code) => `\`\`\`visual\n${code}\n\`\`\``;
const lesson = [
  ["/magnesium", `Before.\n\n${fence(block("escape"))}\n\nAfter the first.`],
  ["forge", `Before.\n\n${fence(block("forge"))}\n\nAfter the second.`],
  ["loop at once", `Before.\n\n${fence('visual({ title: "Spins at once", draw: () => "x" });\nwhile (true) {}')}\n\nAfter the third.`],
  ["loop later", `Before.\n\n${fence('visual({ title: "Spins when moved", controls: { n: [0, 3, 0, 1] }, draw: ({ n }) => { while (n > 1) {} return `n is ${n}`; } });')}\n\nAfter the fourth.`],
  ["loop in promises", `Before.\n\n${fence('const go = () => Promise.resolve().then(go);\nvisual({ title: "Never yields", controls: { n: [0, 3, 0, 1] }, draw: ({ n }) => { if (n > 0) go(); return `n is ${n}`; } });')}\n\nAfter the fifth.`],
  ["throws", `Before.\n\n${fence('visual({ title: "Throws", draw: () => missing.part });')}\n\nAfter the sixth.`],
  ["nothing", `Before.\n\n${fence('visual({ title: "Draws nothing", draw: () => [] });')}\n\nAfter the seventh.`],
  ["not a script", `Before.\n\n${fence("<div>hello</div>")}\n\nAfter the eighth.`],
  ["malformed", `Before.\n\n${fence(block("malformed"))}\n\nAfter the malformed.`],
  ["too much", `Before.\n\n${fence('visual({ title: "Too much", draw: () => table(range(0, 9000).map((n) => [n, n, n])) });')}\n\nAfter the ninth.`],
  ["tampered", `Before.\n\n${fence(block("tampered"))}\n\nAfter the tampered.`],
];
const script = join(scratch, "script.json");
writeFileSync(script, JSON.stringify(lesson.map(([starts, tutor]) => ({ starts, tutor, turn }))));

const w = await launch("locked", join(scratch, "window"), agent, { STAND_IN_SCRIPT: script });
const all = async () => w.op({ op: "visuals" });
const say = async (words) => {
  await step(w, "focus the line", { op: "focus", target: "composer", by: "drive" });
  await step(w, words, { op: "type", text: words, replace: true });
  await step(w, "send", { op: "key", key: "Enter" });
  await step(w, "answered", { op: "wait_idle", timeout_ms: 60_000, quiet_ms: 1200 });
};
const one = async (n) => {
  await step(w, "scroll to the picture", { op: "scroll", picture: n });
  await settle(w, 400);
  return (await all()).visuals[n];
};

const ended = async (n) => {
  let found = await one(n);
  for (const began = Date.now(); found?.failed === null && Date.now() - began < 9000; found = await one(n));
  return found;
};

await step(w, "size", { op: "frame", width: 1180, height: 860 });
await step(w, "open the workspace", { op: "click", target: "workspace-Intro Statistics", by: "drive" });
await settle(w, 800);
await step(w, "a new session", { op: "key", key: "n", meta: true });
await settle(w, 800);
await step(w, "focus", { op: "focus", target: "composer", by: "drive" });
await step(w, "start", { op: "key", key: "Enter" });
await step(w, "taught", { op: "wait_idle", timeout_ms: 60_000, quiet_ms: 2000 });

const opened = await all();
if (opened.frames !== 1) problem(`the page holds ${opened.frames} frames, not the one`);
if (opened.channel !== "undefined") problem("the native message channel is still open to every frame");
const before = await one(0);
await settle(w, 1500);
await step(w, "look again", { op: "click", target: "visual-look", picture: 0 });
await settle(w, 500);
const tried = await one(0);
const words = tried?.text ?? "";
const absent = (words.match(/ absent/g) ?? []).length;
if (!before || tried.failed !== null || absent !== 43 || !/the scope's prototypes none left/.test(words)) problem(`the escape attempts did not all run: ${JSON.stringify(tried)}`);
for (const line of words.match(/\S+ (?:PRESENT[^\n]{0,40}|REACHED|\[object Promise\])/g) ?? []) problem(`the script got through: ${line}`);

await say("forge");
const forged = await one(1);
await settle(w, 1200);
if (!forged || forged.failed !== null) problem(`the forged marks were not drawn at all: ${JSON.stringify(forged)}`);
const held = await w.op({ op: "boxes", selector: '[data-role="visual"] :is(script, iframe, img, image, a, form, input:not(.vis-field), style, link, meta, base, object, embed, video, audio, use, foreignObject, animate, [onclick], [onload], [onerror], [data-drive="forged"], [data-drive="composer"], .session)' });
if (held.boxes?.length !== 0) problem(`forged marks reached the page: ${JSON.stringify(held.boxes)}`);
const spread = await all();
if (spread.strays.length > 0) problem(`a forged mark lies over the page: ${spread.strays.slice(0, 3)}`);
await shoot(w, "forged", "what is left of forged marks", ["light"]);

await say("loop at once");
const smooth = await w.op({ op: "smooth", ms: 3000, scroll_by: 4 });
if (smooth.longestGapMs > 120) problem(`an endless loop held the page for ${smooth.longestGapMs} ms`);
const spun = await ended(2);
if (!/too long/.test(spun?.failed ?? "")) problem(`an endless loop was not stopped: ${JSON.stringify(spun)}`);

await say("loop later");
await one(3);
await step(w, "still works", { op: "slide", target: "visual-n", picture: 3, value: 1 });
await settle(w, 300);
if (!/n is 1/.test((await one(3))?.text ?? "")) problem("a picture did not follow its slider");
await w.op({ op: "slide", target: "visual-n", picture: 3, value: 2 });
const moved = await w.op({ op: "smooth", ms: 2500, scroll_by: 4 });
if (moved.longestGapMs > 120) problem(`an endless loop in draw held the page for ${moved.longestGapMs} ms`);
const later = await ended(3);
if (!/too long/.test(later?.failed ?? "")) problem(`an endless loop in draw was not stopped: ${JSON.stringify(later)}`);

await say("loop in promises");
await one(4);
await w.op({ op: "slide", target: "visual-n", picture: 4, value: 1 });
await w.op({ op: "slide", target: "visual-n", picture: 4, value: 2 });
const promised = await ended(4);
if (!/too long/.test(promised?.failed ?? "")) problem(`an endless chain of promises was not stopped: ${JSON.stringify(promised)}`);

await say("malformed");
const shapes = [];
for (let n = 1; n < 14; n++) {
  await w.op({ op: "slide", target: "visual-n", picture: 5, value: n });
  await settle(w, 350);
  const shape = (await all()).visuals?.[5];
  shapes.push(shape?.failed ?? "drawn");
  if (!shape) problem(`a malformed drawing (${n}) took the lesson down`);
  else if (n > 10 && !/too many marks/.test(shape.failed ?? "")) problem(`an oversized drawing (${n}) was let through: ${JSON.stringify(shape).slice(0, 300)}`);
}
if (!shapes.some((each) => /TypeError|not iterable|undefined|null/.test(each))) problem(`no malformed drawing was refused: ${shapes.join(" | ")}`);
await w.op({ op: "slide", target: "visual-n", picture: 5, value: 0 });
await settle(w, 500);
const back = await one(5);
if (back?.text !== "fine" || back.failed !== null) problem(`a picture does not come back after a malformed drawing: ${JSON.stringify(back)}`);

const failures = [
  ["throws", /missing/],
  ["nothing", /drew nothing/],
  ["not a script", /SyntaxError|Unexpected/],
  ["too much", /too many marks/],
  ["tampered", /Error|could not be shown/],
];
for (const [at, [name, wanted]] of failures.entries()) {
  await say(name);
  const failed = await ended(6 + at);
  if (!wanted.test(failed?.failed ?? "") || !/could not be drawn\. The tutor is told/.test(failed.words)) problem(`${name}: ${JSON.stringify(failed)}`);
}
await shoot(w, "failed", "a picture that could not be drawn", ["light", "dark"]);

await settle(w, 500);
const state = await w.op({ op: "errors" });
const last = await all();
if (last.broke !== null) problem(`a forged mark ran in the page: ${last.broke}`);
if (reached.length > 0) problem(`the network was reached: ${reached.join(", ")}`);
const told = readFileSync(join(scratch, "model.log"), "utf8");
if (!/Picture: Throws: could not be drawn \(ReferenceError/.test(told)) problem("the tutor was not told that a picture failed");
await quit(w);

const attack = join(scratch, "frame-attack.js");
writeFileSync(attack, block("frame-attack"));
const f = await launch("frame", join(scratch, "window"), agent, { STAND_IN_SCRIPT: script, MAGNESIUM_APP_VISUAL_FRAME: attack });
await step(f, "size", { op: "frame", width: 1180, height: 860 });
await settle(f, 1500);
await shoot(f, "frame-opened", "the lesson opened again", ["light"]);
await step(f, "scroll to the picture", { op: "scroll", picture: 0 });
await settle(f, 4000);
const inside = await f.op({ op: "visuals" });
const got = inside.visuals[0]?.text ?? "";
const count = Number(/attempts (\d+)/.exec(got)?.[1] ?? 0);
if (count !== 42 || !/link to a new window tried/.test(got)) problem(`the attempts from inside the frame did not all run: ${JSON.stringify(inside.visuals[0])}`);
for (const line of got.match(/.{0,40} REACHED.{0,30}/g) ?? []) problem(`the frame got through: ${line}`);
if (inside.broke !== null) problem(`the frame's answer ran in the page: ${inside.broke}`);
await shoot(f, "frame-attack", "what the frame itself could do", ["light"]);
await step(f, "let the frame leave", { op: "click", target: "visual-leave", picture: 0 });
await settle(f, 3500);
const left = await f.op({ op: "visuals" });
if (left.frames !== 1 || left.broke !== null) problem(`the page changed after the frame tried to leave: ${JSON.stringify(left)}`);
await step(f, "the lesson still answers", { op: "focus", target: "composer", by: "drive" });
if (reached.length > 0) problem(`the network was reached: ${reached.join(", ")}`);
const framed = await f.op({ op: "errors" });
writeFileSync(join(out, "locked.json"), JSON.stringify({ tried: words, inside: got, left: left.visuals, framed: framed.errors, reached, smooth, moved, shapes, errors: state.errors, all: last }, null, 2));
await quit(f);
server.close();
console.log(run.problems.length === 0 ? "a picture's script reaches nothing, and cannot hold the page" : `${run.problems.length} problems`);
process.exit(run.problems.length === 0 ? 0 : 1);
