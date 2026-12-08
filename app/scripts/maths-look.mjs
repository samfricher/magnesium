import { execFileSync } from "node:child_process";
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";

import { APP, openRun } from "./window.mjs";

const { lineFromTex, previewOf, typeOnto } = await import("../src/maths.ts");
const { answers } = JSON.parse(readFileSync(new URL("../../tests/fixtures/typed-maths-answers.json", import.meta.url), "utf8"));

const LOOKS = { soft: "Soft field", ruled: "Ruled line", bare: "Bare line" };
const WAYS = { built: "typed on the line", field: "in the maths field" };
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

async function pick(label) {
  await lineLook(w, label);
  const back = await w.op({ op: "focus", target: "composer", by: "drive" });
  if (!back.ok) await step(w, `back to the session after ${label}`, { op: "click", target: "tab-2", by: "drive" });
  await settle(w, 300);
}

async function openField() {
  await step(w, "open the symbol finder", { op: "key", key: "m", meta: true, shift: true });
  await settle(w, 250);
  await step(w, "from the finder to the maths field", { op: "key", key: "Tab" });
  await settle(w, 600);
}

async function clear(way) {
  if (way === "field") await step(w, "leave the field", { op: "key", key: "Escape" });
  await settle(w, 150);
  await step(w, "focus the line to clear it", { op: "focus", target: "composer", by: "drive" });
  await step(w, "clear the line", { op: "type", text: "", replace: true });
  await settle(w, 200);
}

async function write(way, answer) {
  await step(w, `${way}: focus the line`, { op: "focus", target: "composer", by: "drive" });
  if (way === "built") {
    await step(w, `typed: ${answer.name}`, { op: "type", text: `${answer.typed} ` });
    await settle(w, 300);
    return;
  }
  await openField();
  for (const part of answer.field.keys) {
    if (part === "<Tab>") await step(w, "tab", { op: "key", key: "Tab" });
    else await step(w, `field: type ${part}`, { op: "type", text: part === "<Space>" ? " " : part === "<Shift+Backslash>" ? "|" : part });
    await settle(w, 120);
  }
  await settle(w, 400);
}

async function check(way, look, answer) {
  const got = await step(w, `${WAYS[way]}, ${look} line: ${answer.name}`, { op: "maths" });
  seen.push({ way, look, answer: answer.name, line: got.line, echo_drawn: got.echo_drawn, field: got.field, words: got.words, focused: got.focused, field_focused: got.field_focused, window_focused: got.window_focused });
  const wrong = (what) => problem(`${WAYS[way]}, ${look} line, ${answer.name}: ${what}`);
  if (got.way !== "built") wrong(`the window is set to ${got.way}`);
  if (got.look !== look) wrong(`the line is drawn ${got.look}`);
  if (way === "field") {
    if (got.field !== answer.field.latex) wrong(`the field holds ${got.field}, the keys give ${answer.field.latex} in Chrome`);
    if (!got.field_focused) wrong(`the field does not hold the keyboard: ${got.focused}`);
  } else {
    const wanted = typeOnto("", `${answer.typed} `);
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
    await write(way, shown);
    await check(way, look, shown);
    photos.push(...(await shoot(w, `${way}-${look}`, `${WAYS[way]}, ${look} line`, ["light"])));
    await clear(way);
  }

  await step(w, "focus the line for the finder", { op: "focus", target: "composer", by: "drive" });
  await step(w, "words before the symbol", { op: "type", text: "as n -> " });
  await step(w, "open the symbol finder", { op: "key", key: "m", meta: true, shift: true });
  await settle(w, 300);
  const opened = await step(w, "the finder, nothing asked", { op: "maths" });
  if (!opened.finding || !opened.find_focused) problem(`${look} line: the finder did not open with the keyboard in it (${opened.focused})`);
  if (opened.found.length === 0) problem(`${look} line: the finder shows nothing before a name is typed`);
  if (look === "bare") photos.push(...(await shoot(w, "find-bare-open", "the symbol finder as it opens", ["light"])));
  await step(w, "name the symbol", { op: "type", text: "infin" });
  await settle(w, 300);
  const named = await step(w, "the finder, infinity asked", { op: "maths" });
  if (named.found.join("|") !== "inf") problem(`${look} line: asking for infinity found ${JSON.stringify(named.found)}`);
  photos.push(...(await shoot(w, `find-${look}`, `the symbol finder, ${look} line`, look === "bare" ? ["light", "dark"] : ["light"])));
  await step(w, "put it on the line", { op: "key", key: "Enter" });
  await settle(w, 300);
  const put = await step(w, "the line after the finder", { op: "maths" });
  seen.push({ way: "find", look, line: put.line, focused: put.focused, found: named.found });
  if (put.line !== typeOnto("", "as n -> inf ")) problem(`${look} line: after the finder the line holds ${JSON.stringify(put.line)}`);
  if (put.finding) problem(`${look} line: the finder stayed open after Enter`);
  if (look === "bare") photos.push(...(await shoot(w, "find-bare-put", "the symbol on the line", ["light"])));
  await clear("built");
}

await step(w, "focus the line for the backslash", { op: "focus", target: "composer", by: "drive" });
await step(w, "words before the backslash", { op: "type", text: "as n -> " });
await step(w, "a backslash on the line", { op: "key", key: "\\" });
await settle(w, 300);
const slashed = await step(w, "the finder from a backslash", { op: "maths" });
if (!slashed.finding || !slashed.find_focused) problem(`a backslash did not open the finder (${slashed.focused})`);
await step(w, "name the symbol after the backslash", { op: "type", text: "infin" });
await settle(w, 300);
photos.push(...(await shoot(w, "find-slash-bare", "the finder opened by a backslash", ["light"])));
await step(w, "put it on the line", { op: "key", key: "Enter" });
await settle(w, 300);
const slashPut = await step(w, "the line after the backslash finder", { op: "maths" });
seen.push({ way: "backslash", line: slashPut.line, focused: slashPut.focused });
if (slashPut.line !== "as n → ∞ ") problem(`after the backslash finder the line holds ${JSON.stringify(slashPut.line)}`);
await clear("built");

await step(w, "focus the line for a bracket", { op: "focus", target: "composer", by: "drive" });
await step(w, "an opening bracket", { op: "key", key: "(" });
await settle(w, 150);
const paired = await step(w, "the line after a bracket", { op: "maths" });
if (paired.line !== "()") problem(`an opening bracket left ${JSON.stringify(paired.line)} on the line`);
await step(w, "backspace in the empty pair", { op: "key", key: "Backspace" });
await settle(w, 150);
const unpaired = await step(w, "the line after backspace", { op: "maths" });
if (unpaired.line !== "") problem(`backspace in an empty pair left ${JSON.stringify(unpaired.line)}`);
seen.push({ way: "brackets", paired: paired.line, unpaired: unpaired.line });

await step(w, "words and an unfinished fraction", { op: "type", text: "so z is (xbar-mu)/" });
await openField();
const movedIn = await step(w, "the fraction moved into the field", { op: "maths" });
if (movedIn.line !== "so z is " || !/^\\frac\{\\bar\{x\}\s*-\s*\\mu\}/.test(movedIn.field ?? "")) problem(`opening the field left the line ${JSON.stringify(movedIn.line)} and the field ${movedIn.field}`);
if (!movedIn.field_focused) problem(`the field with the moved fraction does not hold the keyboard: ${movedIn.focused}`);
await step(w, "finish the fraction in the field", { op: "type", text: "sigma" });
await settle(w, 400);
const finished = await step(w, "the finished fraction", { op: "maths" });
photos.push(...(await shoot(w, "field-carried-in", "the line's fraction, finished in the field", ["light"])));
await step(w, "back to words", { op: "key", key: "Escape" });
await settle(w, 400);
const movedOut = await step(w, "the fraction back on the line", { op: "maths" });
const backOnLine = typeOnto("so z is ", `${lineFromTex(finished.field ?? "")} `);
seen.push({ way: "field and back", in: movedIn.field, finished: finished.field, line: movedOut.line, focused: movedOut.focused });
if (movedOut.field !== null || movedOut.line !== backOnLine) problem(`leaving the field left the line ${JSON.stringify(movedOut.line)}, not ${JSON.stringify(backOnLine)} (field ${movedOut.field})`);
if (!movedOut.echo_drawn) problem("the fraction that came back from the field is not drawn above the line");
photos.push(...(await shoot(w, "field-back-on-line", "the same fraction back on the line", ["light"])));
await clear("built");

await step(w, "a fraction in a sentence", { op: "type", text: "the odds are 3/4" });
await settle(w, 300);
const read = await step(w, "the sentence, read as maths", { op: "maths" });
if (!read.echo_drawn) problem("a fraction in a sentence is not drawn above the line");
photos.push(...(await shoot(w, "as-typed-offer-bare", "a fraction among words, with As typed beside the drawing", ["light"])));
await step(w, "send it as typed", { op: "click", target: "as-typed", by: "drive" });
await settle(w, 300);
const plain = await step(w, "the sentence, as typed", { op: "maths" });
if (plain.echo_drawn || !plain.as_typed) problem("As typed left the drawing above the line");
photos.push(...(await shoot(w, "as-typed-bare", "a line marked to go as typed", ["light"])));
await step(w, "focus the line to send as typed", { op: "focus", target: "composer", by: "drive" });
await step(w, "send as typed", { op: "key", key: "Enter" });
await step(w, "the reply to the line as typed", { op: "wait_idle", timeout_ms: TURN_MS, quiet_ms: 2500 });
const sentPlain = await step(w, "what was said as typed", { op: "maths" });
seen.push({ way: "as typed", last_said: sentPlain.last_said, drawn: sentPlain.last_said_drawn });
if (sentPlain.last_said_drawn || !String(sentPlain.last_said ?? "").includes("3/4")) problem(`the line sent as typed reads ${JSON.stringify(sentPlain.last_said)}`);

for (const way of quick ? [] : Object.keys(WAYS)) {
  for (const answer of answers) {
    if (answer === shown) continue;
    await write(way, answer);
    await check(way, "bare", answer);
    if (answer === sum) photos.push(...(await shoot(w, `${way}-bare-sum`, `${WAYS[way]}, bare line, a sum`, ["light", "dark"])));
    await clear(way);
  }
}

await step(w, "focus the line for words and a field", { op: "focus", target: "composer", by: "drive" });
await step(w, "words on the line", { op: "type", text: "so z is " });
await openField();
for (const part of shown.field.keys) {
  if (part === "<Tab>") await step(w, "tab", { op: "key", key: "Tab" });
  else await step(w, `field under the line: type ${part}`, { op: "type", text: part === "<Space>" ? " " : part });
  await settle(w, 120);
}
await settle(w, 400);
const under = await step(w, "words on the line, the field under it", { op: "maths" });
seen.push({ way: "field under the line", line: under.line, field: under.field, field_focused: under.field_focused });
if (under.line !== "so z is " || under.field !== shown.field.latex) problem(`words with a field: the line holds ${JSON.stringify(under.line)}, the field ${under.field}`);
photos.push(...(await shoot(w, "field-under-words", "words on the line, the maths field under it", ["light"])));
await clear("field");

for (const way of Object.keys(WAYS)) {
  await write(way, shown);
  await step(w, `${way}: send`, { op: "key", key: "Enter" });
  await step(w, `${way}: the reply`, { op: "wait_idle", timeout_ms: TURN_MS, quiet_ms: 2500 });
  const got = await step(w, `${way}: what was said`, { op: "maths" });
  seen.push({ way, sent: true, last_said: got.last_said, last_said_drawn: got.last_said_drawn, field_load_ms: got.field_load_ms, focused: got.focused });
  if (!got.last_said_drawn) problem(`${way}: the sent answer is not drawn in the lesson`);
  if (got.field !== null) problem(`${way}: the maths field stayed open after the answer was sent`);
  photos.push(...(await shoot(w, `${way}-sent`, `${WAYS[way]}: the answer as sent`, ["light"])));
}

const told = ["model.log", "agent.log"].map((name) => join(scratch, name)).filter(existsSync).map((file) => readFileSync(file, "utf8")).join("\n");
const carried = told.split(`Expression: ${shown.expr}`).length - 1;
if (carried < 2) problem(`the tutor was told "Expression: ${shown.expr}" ${carried} time(s), not for both answers`);

await quit(w);
writeFileSync(join(out, "maths.json"), JSON.stringify({ seen, carried, problems: run.problems }, null, 2));
for (const file of photos) console.log(file);
console.log(`${seen.length} readings of the line, ${run.problems.length} problem(s); the tutor was told the expression ${carried} time(s)`);
process.exit(run.problems.length > 0 ? 1 : 0);
