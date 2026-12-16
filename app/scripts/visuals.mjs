import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";

import { APP, openRun, sleep } from "./window.mjs";

for (const key of Object.keys(process.env)) if (/^(CLAUDE|ANTHROPIC)/.test(key)) delete process.env[key];
const [binary, outArg, runtimeProgram] = process.argv.slice(2);
if (!binary || !outArg || !existsSync(binary)) {
  console.error("usage: node scripts/visuals.mjs <app-binary> <out-dir> [magnesium-binary]");
  process.exit(64);
}
const out = resolve(outArg);
mkdirSync(out, { recursive: true });
const { run, problem, scratch, agent, launch, step, shoot, quit, settle, lineLook } = openRun({ binary: resolve(binary), out, runtimeProgram: runtimeProgram && resolve(runtimeProgram), map: true });

const block = (name) => readFileSync(join(APP, "scripts/visuals", `${name}.js`), "utf8").trim();
const reply = (before, name, after) => `${before}\n\n\`\`\`visual\n${block(name)}\n\`\`\`\n\n${after}`;
const talk = (item) => ({ message: "talk", reply: { explained: [item], task: null } });
const script = join(scratch, "script.json");
const turns = [
  {
    starts: "/magnesium",
    tutor: reply(
      "Power is the chance that the test rejects $H_0$ when a particular alternative is true. Both curves below are sampling distributions of $\\bar X$, with $\\sigma = 2$.",
      "power",
      "The shaded tail under the first curve is always $\\alpha$. The one under the second is the power: it grows when the curves separate or narrow.",
    ),
  },
  {
    starts: "Next, reductions",
    tutor: reply("To show INDEPENDENT-SET is NP-hard, turn any formula into a graph whose large independent sets are its satisfying assignments.", "reduction", "Each step of the construction enforces one thing a satisfying assignment must do."),
  },
  {
    starts: "Now closures",
    tutor: reply("A closure carries the environment it was made in. Here is a program where that decides the answer.", "evaluate", "Under dynamic scope, the call would extend $\\rho_3$ instead, and the answer would be $15$."),
  },
  {
    starts: "Power again",
    tutor: reply("Here is the same picture as before. Predict once more before you move it.", "power", "Compare what you say now with what you said then."),
  },
  {
    starts: "Too tall",
    tutor: `A question that cannot fit.\n\n\`\`\`visual\nvisual({ title: "Tall question", predict: String.raw\`$\\def\\arraystretch{40}\\begin{matrix} ${Array(10).fill("a").join(" \\\\ ")} \\end{matrix}$\`, draw: () => "x" });\n\`\`\`\n\nAfter the tall one.`,
  },
].map((each) => ({ ...each, turn: talk("week6-intervals.3") }));
for (const each of turns) delete each.turn.reply.task;
writeFileSync(script, JSON.stringify(turns));

const w = await launch("visuals", join(scratch, "window"), agent, { STAND_IN_SCRIPT: script });
const seen = async () => (await w.op({ op: "visuals" })).visuals ?? [];
const until = async (what, test, ms) => {
  for (const began = Date.now(); Date.now() - began < ms; await sleep(100)) if (await test()) return true;
  problem(`${what}: not so within ${ms / 1000} s`);
  return false;
};
const say = async (words) => {
  await step(w, "focus the line", { op: "focus", target: "composer", by: "drive" });
  await step(w, words, { op: "type", text: words, replace: true });
  await step(w, "send", { op: "key", key: "Enter" });
  await step(w, "taught", { op: "wait_idle", timeout_ms: 60_000, quiet_ms: 2000 });
  await settle(w, 900);
};
const inView = async (n) => {
  await step(w, "scroll to the picture", { op: "scroll", picture: n });
  await settle(w, 500);
};

await step(w, "size", { op: "frame", width: 1180, height: 860 });
await lineLook(w, "Bare line");
await step(w, "open the workspace", { op: "click", target: "workspace-Intro Statistics", by: "drive" });
await settle(w, 800);
await step(w, "a new session", { op: "key", key: "n", meta: true });
await settle(w, 800);
await step(w, "focus", { op: "focus", target: "composer", by: "drive" });
await step(w, "start", { op: "key", key: "Enter" });
await step(w, "taught", { op: "wait_idle", timeout_ms: 60_000, quiet_ms: 2000 });
await until("the first picture drawn", async () => (await seen())[0]?.waiting === false, 10_000);

const schemes = ["light", "dark"];
await inView(0);
let [power] = await seen();
if (!power || power.failed !== null || !power.asked) problem(`the first picture is not waiting for a prediction: ${JSON.stringify(power)}`);
await shoot(w, "power-asked", "the question before the sliders", schemes);
await step(w, "predict", { op: "focus", target: "visual-predict", picture: 0 });
await step(w, "predict", { op: "type", text: "it rises, but not four times", replace: true });
await step(w, "try it", { op: "click", target: "visual-try", picture: 0 });
await step(w, "four times the sample", { op: "slide", target: "visual-n", picture: 0, value: 36 });
await settle(w, 400);
[power] = await seen();
if (!/0\.775/.test(power?.text ?? "")) problem(`the power at n = 36 and a mean of 0.8 is not 0.775: ${power?.text}`);
await shoot(w, "power-moved", "after moving the sample size", schemes);
await step(w, "open beside", { op: "click", target: "visual-beside", picture: 0 });
await settle(w, 900);
await shoot(w, "power-beside", "in the side pane", schemes);
const both = await seen();
if (both.filter((each) => /0\.775/.test(each.text)).length !== 2) problem(`the side pane does not hold the same state: ${JSON.stringify(both.map((each) => [each.beside, each.text]))}`);
await step(w, "hold the pane's edge", { op: "focus", target: "panel-grip", by: "drive" });
for (const [way, presses] of [["ArrowRight", 30], ["ArrowLeft", 45], ["ArrowRight", 12]]) {
  for (let n = 0; n < presses; n++) await w.op({ op: "key", key: way });
  await settle(w, 700);
  const resized = await seen();
  if (resized.length !== 2 || resized.some((each) => each.failed !== null || !/0\.775/.test(each.text))) problem(`an ordinary picture was refused when the pane was made ${way === "ArrowRight" ? "narrower" : "wider"}: ${JSON.stringify(resized.map((each) => [each.beside, each.failed, each.height]))}`);
}
const closePane = () => step(w, "close the pane", { op: "click", target: "plan-toggle", by: "drive" });
await closePane();

await step(w, "the next send fails", { op: "refuse_sends", count: 1 });
await step(w, "focus the line", { op: "focus", target: "composer", by: "drive" });
await step(w, "Next, reductions", { op: "type", text: "Next, reductions", replace: true });
await step(w, "send, and fail", { op: "key", key: "Enter" });
await until("the refused send kept", async () => ((await w.op({ op: "transcript" })).transcript ?? []).some((each) => each.kind === "send" && each.text === "Next, reductions" && each.refused === true), 10_000);
await step(w, "the refusal handled", { op: "wait_idle", timeout_ms: 10_000, quiet_ms: 300 });
await say("Next, reductions");
const sends = ((await w.op({ op: "transcript" })).transcript ?? []).filter((each) => each.kind === "send" && each.text === "Next, reductions");
const carried = sends.map((each) => [each.refused === true, /predicted "it rises, but not four times"; now at n = 36/.test(each.signals?.picture ?? "")]);
if (JSON.stringify(carried) !== JSON.stringify([[true, true], [false, true]])) problem(`the prediction did not go again after a send that failed: ${JSON.stringify(sends)}`);
await inView(1);
for (let n = 0; n < 3; n++) await step(w, "next", { op: "click", target: "visual-next", picture: 1 });
await settle(w, 500);
await shoot(w, "reduction-conflicts", "the fourth step", schemes);
await step(w, "next", { op: "click", target: "visual-next", picture: 1 });
await settle(w, 400);
await shoot(w, "reduction-set", "the fifth step", schemes);
await step(w, "open beside", { op: "click", target: "visual-beside", picture: 1 });
await settle(w, 900);
await shoot(w, "reduction-beside", "in the side pane", schemes);

await closePane();
await say("Now closures");
await inView(2);
await step(w, "skip the question", { op: "click", target: "visual-skip", picture: 2 });
await step(w, "to the seventh step", { op: "slide", target: "visual-step", picture: 2, value: 6 });
await settle(w, 500);
await shoot(w, "evaluate-call", "the call", schemes);
await step(w, "open beside", { op: "click", target: "visual-beside", picture: 2 });
await settle(w, 900);
await shoot(w, "evaluate-beside", "in the side pane", schemes);

await closePane();
await say("Power again");
await inView(3);
const second = (await seen())[3];
await inView(0);
const first = (await seen())[0];
if (!second?.asked || second.typed !== "" || /0\.775/.test(second.text)) problem(`the same picture in a later reply did not ask again: ${JSON.stringify(second)}`);
if (first?.asked || first?.said !== "You predicted it rises, but not four times" || !/0\.775/.test(first?.text ?? "")) problem(`the earlier picture lost its prediction: ${JSON.stringify(first)}`);
await inView(3);
await shoot(w, "power-again", "the same picture asked again in a later reply", schemes);
await step(w, "predict again", { op: "focus", target: "visual-predict", picture: 3 });
await step(w, "predict again", { op: "type", text: "it rises again", replace: true });
await step(w, "try it again", { op: "click", target: "visual-try", picture: 3 });
await settle(w, 400);

const all = await seen();
writeFileSync(join(out, "visuals.json"), JSON.stringify(all, null, 2));
for (const each of all) {
  if (each.failed !== null) problem(`${each.title || "a picture"} failed: ${each.failed}`);
  if (each.wider) problem(`${each.title} is wider than its place`);
}
const errors = await w.op({ op: "errors" });
if (errors.errors?.length > 0) problem(`the page had errors: ${JSON.stringify(errors.errors).slice(0, 600)}`);
const told = readFileSync(join(scratch, "model.log"), "utf8");
if (!told.includes('Picture: How likely is this test to notice the difference?: predicted \\"it rises, but not four times\\"; now at n = 36')) problem("the tutor was not told the prediction and where the picture stood");
await say("Too tall");
await inView(4);
await settle(w, 800);
const tall = (await seen())[4];
if (!/too tall/.test(tall?.failed ?? "") || !(tall.height <= 5002)) problem(`a card taller than 5,000 px was not refused: ${JSON.stringify(tall)}`);
await shoot(w, "tall-refused", "a card too tall to show", ["light"]);

await step(w, "the smallest window", { op: "frame", width: 720, height: 860 });
await settle(w, 600);
await step(w, "open the closures beside", { op: "click", target: "visual-beside", picture: 2 });
await settle(w, 900);
await step(w, "hold the pane's edge", { op: "focus", target: "panel-grip", by: "drive" });
for (let n = 0; n < 40; n++) await w.op({ op: "key", key: "ArrowLeft" });
await settle(w, 900);
const room = ((await w.op({ op: "boxes", selector: ".session.in-front > .surface" })).boxes ?? [])[0];
console.log(`the lesson's room at the widest pane: ${JSON.stringify(room)}`);
const narrow = [];
for (const n of [0, 1, 2, 3]) {
  await inView(n);
  const fit = ((await w.op({ op: "fit" })).cards ?? []).find((each) => each.picture === n);
  if (fit) narrow.push(fit);
}
run.narrow = narrow;
console.log(`at the narrowest lesson column: ${JSON.stringify(narrow)}`);
if (narrow.length !== 4) problem(`only ${narrow.length} of 4 cards were measured at the narrowest lesson column`);
for (const fit of narrow) {
  if (fit.spills) problem(`${fit.title} spills out of its card at ${fit.width} px`);
  for (const track of fit.tracks) if (track.width < 80) problem(`${fit.title}: a slider in its ${track.in} is ${track.width} px long at a ${fit.width} px card`);
  if (fit.lines > 1 && fit.words / fit.lines < 3) problem(`${fit.title}: the title takes ${fit.lines} lines for ${fit.words} words at a ${fit.width} px card`);
}
await inView(2);
await shoot(w, "narrow-steps", "a card with steps at the narrowest lesson column", schemes);
await inView(0);
await shoot(w, "narrow-controls", "a card with sliders at the narrowest lesson column", schemes);
await quit(w);

const r = await launch("visuals-again", join(scratch, "window"), agent, { STAND_IN_SCRIPT: script });
await step(r, "size", { op: "frame", width: 1180, height: 860 });
await settle(r, 1500);
await step(r, "scroll to the first picture", { op: "scroll", picture: 0 });
await settle(r, 1500);
const kept = ((await r.op({ op: "visuals" })).visuals ?? [])[0];
if (kept?.asked || kept?.said !== "You predicted it rises, but not four times" || !/0\.775/.test(kept?.text ?? "")) problem(`the picture did not keep its prediction and place when the lesson opened again: ${JSON.stringify(kept)}`);
await step(r, "scroll to the later copy", { op: "scroll", picture: 3 });
await settle(r, 1500);
const later = ((await r.op({ op: "visuals" })).visuals ?? [])[3];
if (later?.asked || later?.said !== "You predicted it rises again") problem(`the later copy, after a send that failed, did not keep its own prediction when the lesson opened again: ${JSON.stringify(later)}`);
await quit(r);
console.log(run.problems.length === 0 ? `the pictures are in ${out}` : `${run.problems.length} problems`);
process.exit(run.problems.length === 0 ? 0 : 1);
