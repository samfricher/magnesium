import { execFileSync } from "node:child_process";
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";

import { APP, openRun } from "./window.mjs";

const { buildUp, previewOf } = await import("../src/maths.ts");
const { answers } = JSON.parse(readFileSync(new URL("../../tests/fixtures/typed-maths-answers.json", import.meta.url), "utf8"));

const LOOKS = { soft: "Soft field", ruled: "Ruled line", bare: "Bare line" };
const ALL_WAYS = { drawn: "Drawn above", built: "Built in the line", field: "Maths field" };
const only = (process.env.MATHS_LOOK_WAYS ?? "").split(",").filter((way) => ALL_WAYS[way]);
const WAYS = only.length > 0 ? Object.fromEntries(only.map((way) => [way, ALL_WAYS[way]])) : ALL_WAYS;
const TURN_MS = 60_000;
const out = resolve(process.argv[2] ?? join(APP, "shots", "typed-maths"));

function built(runtime) {
  const args = [join(APP, "scripts/window-build.sh"), ...(runtime ? ["--runtime"] : [])];
  return execFileSync("sh", args, { encoding: "utf8", stdio: ["ignore", "pipe", "inherit"] }).trim().split("\n").pop();
}

const binary = process.env.MATHS_LOOK_BIN ?? built(false);
const runtimeProgram = process.env.MAGNESIUM_TEST_BINARY ?? built(true);
if (!existsSync(binary)) throw new Error(`no window program at ${binary}`);

const { run, scratch, launch, step, shoot, quit, settle, lineLook, problem } = openRun({ binary, out, runtimeProgram });
const w = await launch("maths", join(scratch, "window"));
const seen = [];
const photos = [];

const typedInto = (keys) => {
  let line = "";
  for (const key of keys) {
    line += key;
    line = buildUp(line, key) ?? line;
  }
  return line;
};

async function pick(label) {
  await lineLook(w, label);
  const back = await w.op({ op: "focus", target: "composer", by: "drive" });
  if (!back.ok) await step(w, `back to the session after ${label}`, { op: "click", target: "tab-2", by: "drive" });
  await settle(w, 300);
}

async function clear(way) {
  if (way === "field") await step(w, "leave the field", { op: "key", key: "Escape" });
  else {
    await step(w, "focus the line to clear it", { op: "focus", target: "composer", by: "drive" });
    await step(w, "clear the line", { op: "type", text: "", replace: true });
  }
  await settle(w, 200);
}

async function write(way, answer) {
  await step(w, `${way}: focus the line`, { op: "focus", target: "composer", by: "drive" });
  if (way !== "field") {
    await step(w, `${way}: type ${answer.name}`, { op: "type", text: way === "built" ? `${answer.typed} ` : answer.typed });
    await settle(w, 300);
    return;
  }
  await step(w, "open the maths field", { op: "key", key: "m", meta: true, shift: true });
  await settle(w, 500);
  for (const part of answer.field.keys) {
    if (part === "<Tab>") await step(w, "tab", { op: "key", key: "Tab" });
    else await step(w, `field: type ${part}`, { op: "type", text: part === "<Space>" ? " " : part === "<Shift+Backslash>" ? "|" : part });
    await settle(w, 120);
  }
  await settle(w, 400);
}

async function check(way, look, answer) {
  const got = await step(w, `${way} on the ${look} line: ${answer.name}`, { op: "maths" });
  const row = { way, look, answer: answer.name, line: got.line, echo_drawn: got.echo_drawn, field: got.field, words: got.words, focused: got.focused, field_focused: got.field_focused, field_sink: got.field_sink, window_focused: got.window_focused };
  seen.push(row);
  const wrong = (what) => problem(`${way} on the ${look} line, ${answer.name}: ${what}`);
  if (got.way !== way) wrong(`the window is set to ${got.way}`);
  if (got.look !== look) wrong(`the line is drawn ${got.look}`);
  if (way === "field") {
    if (got.field !== answer.field.latex) wrong(`the field holds ${got.field}, the keys give ${answer.field.latex} in Chrome`);
    if (!got.field_focused) wrong(`the field does not hold the keyboard: ${got.focused}`);
  } else {
    const wanted = way === "built" ? typedInto(`${answer.typed} `) : answer.typed;
    if (got.line !== wanted) wrong(`the line holds ${JSON.stringify(got.line)}, not ${JSON.stringify(wanted)}`);
    if (got.echo_drawn !== (previewOf(answer.typed) !== null)) wrong(`the drawn line above is ${got.echo_drawn ? "there" : "missing"}`);
  }
}

await step(w, "open the workspace", { op: "click", target: "workspace-Intro Statistics", by: "drive" });
await settle(w, 800);
await step(w, "a new session", { op: "key", key: "n", meta: true });
await settle(w, 800);
await step(w, "focus the line", { op: "focus", target: "composer", by: "drive" });
await step(w, "start", { op: "key", key: "Enter" });
await step(w, "the first task", { op: "wait_idle", timeout_ms: TURN_MS, quiet_ms: 2500 });

const shown = answers.find((each) => each.name === "square root inside a fraction");
const sum = answers.find((each) => each.name === "sum with limits");

const quick = process.env.MATHS_LOOK_QUICK === "1";
for (const look of quick ? ["bare"] : Object.keys(LOOKS)) {
  await pick(LOOKS[look]);
  for (const way of Object.keys(WAYS)) {
    await pick(WAYS[way]);
    await write(way, shown);
    await check(way, look, shown);
    photos.push(...(await shoot(w, `${way}-${look}`, `${WAYS[way]} on the ${look} line`, ["light"])));
    await clear(way);
  }
}

for (const way of quick ? [] : Object.keys(WAYS)) {
  await pick(WAYS[way]);
  if (way === "drawn") {
    await step(w, "focus the line for the list", { op: "focus", target: "composer", by: "drive" });
    await step(w, "show how to type maths", { op: "key", key: "m", meta: true, shift: true });
    await settle(w, 300);
    const listed = await step(w, "the list of words", { op: "maths" });
    if (listed.words.length === 0) problem("the list of what to type is not shown");
    photos.push(...(await shoot(w, "drawn-bare-words", "Drawn above: the list of what to type", ["light"])));
    await step(w, "hide the list", { op: "key", key: "m", meta: true, shift: true });
    await settle(w, 200);
  }
  for (const answer of answers) {
    if (answer === shown) continue;
    await write(way, answer);
    await check(way, "bare", answer);
    if (answer === sum) photos.push(...(await shoot(w, `${way}-bare-sum`, `${WAYS[way]} on the bare line, a sum`, ["light", "dark"])));
    await clear(way);
  }
}

for (const way of ["drawn", "field"].filter((each) => WAYS[each])) {
  await pick(WAYS[way]);
  await write(way, shown);
  await step(w, `${way}: send`, { op: "key", key: "Enter" });
  await step(w, `${way}: the reply`, { op: "wait_idle", timeout_ms: TURN_MS, quiet_ms: 2500 });
  const got = await step(w, `${way}: what was said`, { op: "maths" });
  seen.push({ way, sent: true, last_said: got.last_said, last_said_drawn: got.last_said_drawn, field_load_ms: got.field_load_ms });
  if (!got.last_said_drawn) problem(`${way}: the sent answer is not drawn in the lesson`);
  photos.push(...(await shoot(w, `${way}-sent`, `${WAYS[way]}: the answer as sent`, ["light"])));
}

const told = ["model.log", "agent.log"].map((name) => join(scratch, name)).filter(existsSync).map((file) => readFileSync(file, "utf8")).join("\n");
const carried = told.includes(`Expression: ${shown.expr}`);
if (!carried) problem(`the tutor was not told "Expression: ${shown.expr}"`);

await quit(w);
writeFileSync(join(out, "maths.json"), JSON.stringify({ seen, carried, problems: run.problems }, null, 2));
for (const file of photos) console.log(file);
console.log(`${seen.length} readings of the line, ${run.problems.length} problem(s); the tutor ${carried ? "was" : "was not"} told the expression`);
process.exit(run.problems.length > 0 ? 1 : 0);
