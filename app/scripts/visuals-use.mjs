import { existsSync, mkdirSync, readFileSync, realpathSync, writeFileSync } from "node:fs";
import { basename, join, resolve } from "node:path";

import { APP, openRun } from "./window.mjs";

for (const key of Object.keys(process.env)) if (/^(CLAUDE|ANTHROPIC)/.test(key)) delete process.env[key];
const SECTIONS = { teach: [], long: ["teach"], reopen: [] };
const given = process.argv.slice(2);
if (given.includes("--list")) {
  console.log(Object.keys(SECTIONS).join("\n"));
  process.exit(0);
}
const onlyAt = given.indexOf("--only");
const only = onlyAt >= 0 ? (given.splice(onlyAt, 2)[1] ?? "").split(",").filter(Boolean) : null;
const [binary, outArg, runtimeProgram] = given;
if (!binary || !outArg || !existsSync(binary) || (only && (only.length === 0 || only.some((name) => !(name in SECTIONS))))) {
  console.error(`usage: node scripts/visuals-use.mjs <app-binary> <out-dir> [magnesium-binary] [--only ${Object.keys(SECTIONS).join("|")}[,...]] [--list]`);
  process.exit(64);
}
const runs = new Set(only ? only.flatMap((name) => [name, ...SECTIONS[name]]) : Object.keys(SECTIONS));
const out = resolve(outArg);
mkdirSync(out, { recursive: true });
const { run, problem, scratch, agent, launch, step, shoot, quit, settle, lineLook } = openRun({ binary: resolve(binary), out, runtimeProgram: runtimeProgram && resolve(runtimeProgram), map: true });

const ROUNDS = 12;
const block = (name) => readFileSync(join(APP, "scripts/visuals", `${name}.js`), "utf8").trim();
const fenced = (code) => `\`\`\`visual\n${code}\n\`\`\``;
const talk = { message: "talk", reply: { explained: ["week6-intervals.3"] } };
const filler = "The interval is built from the sample, so it lands somewhere new each time, while the mean it is after stays where it is. ".repeat(3).trim();
const curve = (n) => `visual({
  title: "Round ${n}: the sampling distribution",
  controls: { n: ["Sample size $n$", 1, 100, ${n + 3}, 1] },
  draw({ n }) {
    const d = dist.normal(0, 4 / Math.sqrt(n));
    return [plot({ x: [-6, 6], xlabel: "$\\bar x$" }, curve(d.pdf, \`$n = \${n}$\`), area(d.pdf, -1, 1, \`\${fmt(d.cdf(1) - d.cdf(-1))} within 1\`))];
  },
});`;
const walk = (n) => `const word = "${"01".repeat((n % 4) + 2)}";
visual({
  title: "Round ${n}: reading the word",
  steps: word.length + 1,
  draw: ({ step }) => [tape(word, { head: Math.min(step, word.length - 1), state: "q" + (step % 2) }), step === 0 ? "Nothing is read yet." : \`Read \\\`\${word[step - 1]}\\\`.\`],
});`;
const turns = [
  { starts: "/magnesium", tutor: `Start with the curve.\n\n${fenced(curve(100))}\n\nSlide the sample size.`, turn: talk },
  { starts: "Slowly", slow: 0.02, tutor: `Here is the construction.\n\n${fenced(block("reduction"))}\n\nEach step enforces one thing.`, turn: talk },
  { starts: "In a task", slow: 0.03, tutor: `Here is one to work with.\n\n**Task.** Say what moves before you move it.\n\n${fenced(curve(200).replace("controls:", 'predict: "Which way does it go?",\n  controls:'))}\n\n${filler} ${filler}`, turn: talk },
  { starts: "Stop this", slow: 0.04, tutor: `Here is the evaluator.\n\n${fenced(block("evaluate"))}\n\nThe closure decides it.`, turn: talk },
  ...Array.from({ length: ROUNDS }, (_, n) => ({ starts: `Round ${n} `, tutor: `${filler}\n\n${fenced(curve(n))}\n\n${filler}\n\n${fenced(walk(n))}\n\n${filler}`, turn: talk })),
  { starts: "Check me", tutor: "**Check.** A sample of $25$ has $\\bar x = 8.2$ and $\\sigma = 2$. Give the $95\\%$ interval for $\\mu$.", turn: { message: "talk", reply: { explained: [], task: { ref: "c-int", items: ["week5-sampling.4"], posed: "new_setting" } } } },
];
const script = join(scratch, "script.json");
writeFileSync(script, JSON.stringify(turns));
const home = join(scratch, "window");
let w = null;
const state = () => w.op({ op: "visuals" });
const seen = async () => (await state()).visuals ?? [];
const expect = (held, words) => held || problem(words);
const pause = (ms) => new Promise((done) => setTimeout(done, ms));
const send = async (words) => {
  await step(w, "focus the line", { op: "focus", target: "composer", by: "drive" });
  await step(w, words, { op: "type", text: words, replace: true });
  await step(w, "send", { op: "key", key: "Enter" });
};
const taught = () => step(w, "taught", { op: "wait_idle", timeout_ms: 90_000, quiet_ms: 1200 });
const heldPlaces = async () => ((await w.op({ op: "boxes", selector: ".session.in-front .visual[data-partial]" })).boxes ?? []);
const until = async (test, ms) => {
  for (const began = Date.now(); Date.now() - began < ms; await pause(100)) if (await test()) return true;
  return false;
};
const fnv = (text) => {
  let hash = 0xcbf29ce484222325n;
  for (const byte of Buffer.from(text)) hash = ((hash ^ BigInt(byte)) * 0x100000001b3n) & 0xffffffffffffffffn;
  return hash.toString(16).padStart(16, "0");
};
const scrolling = async (label, by, ms = 9000) => {
  const ran = await step(w, label, { op: "smooth", ms, scroll_by: by });
  run.scrolls = { ...(run.scrolls ?? {}), [label]: { frames: ran.frames, median: ran.medianGapMs, longest: ran.longestGapMs, over50: ran.over50, shifts: ran.shifts } };
  expect((ran.shifts ?? []).length === 0, `${label}: the page jumped: ${JSON.stringify(ran.shifts)}`);
  expect(ran.over100 === 0, `${label}: ${ran.over100} frames took more than 100 ms, the longest ${ran.longestGapMs}`);
  return ran;
};
const RECORD = "reopen-record";
const keepRecord = () => {
  const folder = realpathSync(join(scratch, "Intro-Statistics"));
  const name = basename(folder).replace(/[^A-Za-z0-9_-]/g, "").slice(0, 32);
  const first = Date.now() - turns.length * 60_000;
  const lines = turns.slice(0, -1).map((turn, n) => JSON.stringify({ session: RECORD, ms: first + n * 60_000, learner: `${turn.starts}…`, tutor: turn.tutor, interrupted: false }));
  mkdirSync(join(home, "transcripts"), { recursive: true });
  writeFileSync(join(home, "transcripts", `${name}-${fnv(folder)}.jsonl`), `${lines.join("\n")}\n`);
};

if (runs.has("teach")) {
  w = await launch("use", home, agent, { STAND_IN_SCRIPT: script });
  await step(w, "size", { op: "frame", width: 1180, height: 860 });
  await lineLook(w, "Bare line");
  await step(w, "open the workspace", { op: "click", target: "workspace-Intro Statistics", by: "drive" });
  await settle(w, 800);
  await step(w, "a new session", { op: "key", key: "n", meta: true });
  await settle(w, 800);
  await step(w, "focus", { op: "focus", target: "composer", by: "drive" });
  await step(w, "start", { op: "key", key: "Enter" });
  await taught();

  await step(w, "move with the arrow keys", { op: "slide", target: "visual-n", picture: 0, value: 64 });
  await settle(w, 500);
  expect(/0\.954/.test((await seen())[0]?.text ?? ""), `the arrow keys do not move the curve: ${(await seen())[0]?.text}`);
  await step(w, "the shortest", { op: "key", key: "Home" });
  await settle(w, 400);
  expect(/0\.197/.test((await seen())[0]?.text ?? ""), `Home does not go to the low end: ${(await seen())[0]?.text}`);
  await step(w, "type from a slider", { op: "key", key: "h" });
  await settle(w, 400);
  expect(/composer/.test((await w.op({ op: "key", key: "i" })).focused ?? ""), "a letter typed after moving a slider does not go to the line");

  await send("Slowly, the reduction");
  let waited = null;
  const heights = [];
  for (let n = 0; n < 60; n++) {
    const [place] = await heldPlaces();
    if (place) {
      waited ??= place;
      heights.push(place.bottom - place.top);
      expect(!/visual\(|const |=>/.test(place.text), `code shows while a reply streams: ${place.text}`);
      if (heights.length === 5) await shoot(w, "streaming", "a reply streaming its picture", ["light", "dark"]);
    } else if (waited) break;
    await pause(250);
  }
  expect(waited !== null, "no place was held for the picture while the reply streamed");
  expect(new Set(heights).size <= 1, `the place held for the picture changes height while it streams: ${[...new Set(heights)]}`);
  await taught();
  await settle(w, 800);
  expect((await seen()).length === 2 && (await seen())[1].failed === null, "the picture is not drawn once the reply is done");

  await send("In a task, with a picture");
  const inTask = { made: new Set(), looks: 0, words: new Set(), typed: null };
  for (let n = 0; n < 160; n++) {
    const now = await w.op({ op: "visuals" });
    const each = now.visuals?.find((one) => /Round 200/.test(one.title) && !one.waiting);
    if (each) {
      const tail = (await w.op({ op: "boxes", selector: ".session.in-front .task:last-of-type > :last-child" })).boxes?.at(-1)?.bottom ?? 0;
      inTask.made.add(each.made);
      inTask.looks += 1;
      inTask.words.add(tail);
      if (inTask.looks === 2) {
        await w.op({ op: "focus", target: "visual-predict", picture: now.visuals.indexOf(each) });
        await w.op({ op: "type", text: "it narrows" });
        await shoot(w, "in-a-task", "a picture in a task while the reply streams", ["light", "dark"]);
      }
      if (inTask.looks > 2) inTask.typed = each.typed;
    }
    if (inTask.looks > 2 && (await w.op({ op: "wait_idle", timeout_ms: 1, quiet_ms: 0 })).ok) break;
    await pause(80);
  }
  await taught();
  const keys = (await w.op({ op: "maths" })).focused ?? "";
  expect(/visual-predict/.test(keys), `a prediction being typed loses the keys when the reply around it ends: ${keys}`);
  const settled = (await seen()).find((one) => /Round 200/.test(one.title));
  inTask.made.add(settled?.made);
  run.inTask = { looks: inTask.looks, made: inTask.made.size, heights: inTask.words.size, typed: settled?.typed };
  expect(inTask.looks > 10 && inTask.made.size === 1 && settled?.typed === "it narrows", `a picture in a task is made again while the reply streams: ${JSON.stringify(run.inTask)}`);

  await send("Stop this one half way");
  for (let n = 0; n < 60 && (await heldPlaces()).length === 0; n++) await pause(150);
  await pause(700);
  await step(w, "stop the reply", { op: "click", target: "stop", by: "drive" });
  await taught();
  const cut = await heldPlaces();
  expect(cut.length === 1 && /cut off/.test(cut[0].text), `a picture cut off by Stop does not say so: ${JSON.stringify(cut)}`);
  await shoot(w, "cut", "a picture cut off", ["light"]);
}

if (runs.has("long")) {

  for (let n = 0; n < ROUNDS; n++) {
    await send(`Round ${n} please`);
    await taught();
  }
  await scrolling("a first pass over the long lesson", 60);
  await scrolling("a second pass", 60);
  const nudged = await step(w, "a pass with one jump made on purpose", { op: "smooth", ms: 2000, scroll_by: 10, nudge: 30 });
  run.nudged = nudged.shifts;
  expect(nudged.shifts?.length === 1 && Math.abs(nudged.shifts[0].by + 30) < 2, `a jump made on purpose was not seen: ${JSON.stringify(nudged.shifts)}`);
  const passing = await state();
  run.running = { passing: passing.running };
  await step(w, "to the top", { op: "scroll", to: "top" });
  const stopped = await until(async () => {
    const now = await state();
    return now.running === 0 && (now.visuals ?? []).some((each) => !each.waiting && each.top >= 0 && each.top < 860);
  }, 20_000);
  const resting = await state();
  if (!stopped) problem(`the pictures at the top were not drawn and stopped within 20 s: ${resting.running} still run`);
  run.running.resting = resting.running;
  expect(resting.running === 0, `${resting.running} pictures still run with nobody moving them`);
  const standing = new Set(resting.visuals.map((each) => each.picture)).size;
  expect(standing === 3 + 2 * ROUNDS, `${standing} pictures stand in the lesson, drawn in ${resting.visuals.length} places`);
  const drawn = (each) => !each.waiting;
  run.drawnAtRest = resting.visuals.filter(drawn).length;
  expect(run.drawnAtRest < 10, `${run.drawnAtRest} pictures are drawn at once`);

  await step(w, "a picture beside", { op: "click", target: "visual-beside", picture: 0 });
  await settle(w, 900);
  expect((await seen()).some((each) => each.beside), "the picture does not open beside");
  await step(w, "to the foot", { op: "scroll", to: "bottom" });
  await send("Check me now");
  await taught();
  await settle(w, 900);
  const asked = await w.op({ op: "session" });
  run.check = { task: asked.task ?? null };
  expect((await seen()).filter((each) => each.beside).every((each) => each.hidden), "a picture from earlier stays open beside a check");
  await shoot(w, "check", "a check, with a picture open beside before it", ["light", "dark"]);
}

if (runs.has("reopen")) {
  if (w === null) {
    keepRecord();
    w = await launch("record", home, agent, { STAND_IN_SCRIPT: script });
    await step(w, "size", { op: "frame", width: 1180, height: 860 });
    await step(w, "open the workspace", { op: "click", target: "workspace-Intro Statistics", by: "drive" });
    await step(w, "open the kept lesson", { op: "click", target: `session-${RECORD}`, by: "drive" });
    await step(w, "the kept lesson", { op: "wait_idle", timeout_ms: 30_000, quiet_ms: 300 });
    const first = async () => /Round 100/.test((await seen())[0]?.title ?? "");
    for (let had = (await seen()).length, n = 0; n < 20 && !(await first()); n++) {
      await step(w, "up, for the earlier replies", { op: "scroll", to: "top" });
      if (!(await until(async () => (await seen()).length > had, 5_000))) break;
      had = (await seen()).length;
    }
    await step(w, "to the first picture", { op: "scroll", picture: 0 });
    if (!(await until(async () => (await seen())[0]?.waiting === false && /Round 100/.test((await seen())[0]?.title ?? ""), 10_000))) problem(`the first picture of the kept lesson was not drawn within 10 s: ${JSON.stringify((await seen())[0])}`);
    await step(w, "move the first picture", { op: "slide", target: "visual-n", picture: 0, value: 64 });
    await step(w, "the shortest", { op: "key", key: "Home" });
    if (!(await until(async () => /0\.197/.test((await seen())[0]?.text ?? ""), 5_000))) problem(`Home does not go to the low end in the kept lesson: ${(await seen())[0]?.text}`);
    await step(w, "to the foot", { op: "scroll", to: "bottom" });
    await send("Check me now");
    await taught();
  }
  const before = (await seen()).length;
  await quit(w);
  w = await launch("again", home, agent, { STAND_IN_SCRIPT: script });
  await step(w, "size", { op: "frame", width: 1180, height: 860 });
  if (!(await until(async () => (await seen()).length > 0, 5_000))) {
    await step(w, "open the workspace", { op: "click", target: "workspace-Intro Statistics", by: "drive" });
    if (!(await until(async () => (await seen()).length > 0, 10_000))) problem("the lesson opened again shows no picture within 15 s");
  }
  const fromFoot = async () => (await w.op({ op: "scroll", by: 0 })).from_foot;
  run.reopened = { before, after: (await seen()).length, fromFoot: await fromFoot() };
  expect(run.reopened.fromFoot <= 1, `the lesson opened again stands ${run.reopened.fromFoot} px above its foot`);
  await scrolling("the lesson opened again, slowly", 10, 1500);
  await step(w, "to the foot", { op: "scroll", to: "bottom" });
  await settle(w, 900);
  await scrolling("the lesson opened again", 60);
  run.resized = [];
  for (const [width, height] of [[1040, 720], [1180, 860], [1400, 1000], [1180, 860]]) {
    await step(w, "to the foot", { op: "scroll", to: "bottom" });
    await settle(w, 400);
    await step(w, `resize to ${width} by ${height}`, { op: "frame", width, height });
    await settle(w, 900);
    run.resized.push({ width, height, fromFoot: await fromFoot() });
  }
  expect(run.resized.every((each) => each.fromFoot <= 1), `a lesson resized at its foot does not stay there: ${JSON.stringify(run.resized)}`);
  await step(w, "to the top", { op: "scroll", to: "top" });
  await settle(w, 900);
  const back = await seen();
  expect(back.some((each) => /0\.197/.test(each.text)), "the first picture does not come back where it was left");
  await shoot(w, "reopened", "the lesson opened again", ["light"]);
  const errors = await w.op({ op: "errors" });
  if (errors.errors?.length > 0) problem(`the page had errors: ${JSON.stringify(errors.errors).slice(0, 600)}`);
  await quit(w);
}
console.log(JSON.stringify({ inTask: run.inTask, scrolls: run.scrolls, running: run.running, drawnAtRest: run.drawnAtRest, check: run.check, reopened: run.reopened, resized: run.resized }, null, 1));
console.log(run.problems.length === 0 ? "pictures hold in use" : `${run.problems.length} problems`);
process.exit(run.problems.length === 0 ? 0 : 1);
