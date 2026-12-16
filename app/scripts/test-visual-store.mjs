import assert from "node:assert/strict";
import { registerHooks } from "node:module";

const inline = (code) => ({ url: `data:text/javascript,${encodeURIComponent(code)}`, shortCircuit: true });
registerHooks({
  resolve(name, context, next) {
    if (name.endsWith("?raw")) return inline('export default "";');
    if (name === "../bridge") return inline("export const core = async () => ({});");
    return next(name.startsWith(".") && !name.endsWith(".ts") ? `${name}.ts` : name, context);
  },
});

const saved = new Map();
globalThis.window = {
  setTimeout: () => 0,
  clearTimeout: () => {},
  addEventListener: () => {},
  removeEventListener: () => {},
  localStorage: { getItem: (key) => saved.get(key) ?? null, setItem: (key, value) => saved.set(key, value) },
};

const { Visual, visualOf, pathOf } = await import("../src/visual/store.ts");
const { pictureAt, visualNews } = await import("../src/visual/known.ts");

const lesson = { contains: () => true };
const block = (title) => `visual({ title: "${title}", predict: "Which way?", draw: () => "x" });`;
const shown = (source, place) => {
  const visual = visualOf(source, place);
  visual.stand({});
  return visual;
};
const told = () => {
  const news = visualNews(lesson);
  news?.told();
  return news?.line ?? null;
};

const power = shown(block("Power"), "a\u00000#0");
power.predict("it rises");
const unsent = visualNews(lesson);
assert.match(unsent?.line ?? "", /Power: predicted "it rises"/);
assert.match(told() ?? "", /Power: predicted "it rises"/, "a message that never went took the prediction with it");
assert.equal(told(), null, "a prediction already delivered was told again");

for (const title of ["One", "Two", "Three", "Four"]) shown(block(title), "a\u00001#0").predict(`${title} goes up`);
const four = told();
assert.deepEqual(["One", "Two", "Three", "Four"].filter((title) => !(four ?? "").includes(`${title} goes up`)), [], `a picture was left out: ${four}`);

const wide = ["A", "B", "C", "D", "E"].map((title) => shown(block(title), "a\u00002#0"));
wide.forEach((each, n) => each.predict(`${n}${"€".repeat(290)}`));
const bytes = (line) => new TextEncoder().encode(line ?? "").length;
const firstGo = told();
const secondGo = told();
assert.ok(bytes(firstGo) <= 4000 && bytes(secondGo) <= 4000, `${bytes(firstGo)} and ${bytes(secondGo)} bytes`);
assert.deepEqual(wide.map((_, n) => [firstGo, secondGo].filter((line) => (line ?? "").includes(`predicted "${n}€`)).length), [1, 1, 1, 1, 1], "a picture that did not fit was dropped instead of going with the next message");
assert.equal(told(), null);

const again = visualOf(block("Power"), "a\u00000#0");
assert.equal(again, power, "the same block drawn again is a new picture");
const reloaded = new Visual(block("Power"), "a\u00000#0");
assert.equal(reloaded.get().said, "it rises", "the same block after a reload lost its prediction");
const beside = pictureAt(pathOf(power));
assert.equal(visualOf(beside.source, beside.place), power, "the copy beside the lesson is another picture");

const later = shown(block("Power"), "a\u00003#0");
assert.notEqual(later, power, "the same script in a later reply is the same picture");
assert.equal(later.get().said, null, "the same script in a later reply shows the old prediction");
const twice = visualOf(block("Power"), "a\u00003#1");
assert.notEqual(twice, later, "the same script twice in one reply is one picture");

const { emptySession, reduce } = await import("../src/lesson.ts");
const steps = [
  { type: "sent", shown: "a", now: 1 },
  { type: "event", event: { type: "text_done", text: "Here is the picture." } },
  { type: "event", event: { type: "turn_ended", ok: true, interrupted: false, error: null } },
  { type: "sent", shown: "b", now: 2 },
  { type: "failed", error: "The message could not be sent." },
  { type: "sent", shown: "c", now: 3 },
  { type: "event", event: { type: "turn_ended", ok: false, interrupted: false, error: "No answer came." } },
  { type: "sent", shown: "d", now: 4 },
  { type: "event", event: { type: "turn_ended", ok: false, interrupted: true, error: null } },
  { type: "sent", shown: "e", now: 5 },
];
const kept = steps.reduce(reduce, { ...emptySession, open: true }).earlier.map((turn) => [turn.learner, turn.lost === true]);
assert.deepEqual(kept, [["a", false], ["b", true], ["c", true], ["d", false]], "a turn the record never kept still counts toward the place of the pictures after it");

const { pictureGoing } = await import("../src/visual/going.ts");
const going = pictureGoing();
const message = () => {
  const news = visualNews(lesson);
  going.with(news);
  return news?.line ?? null;
};
shown(block("Tide"), "a\u00009#0").predict("it comes in");
assert.match(message() ?? "", /Tide: predicted "it comes in"/);
going.with(null);
assert.match(message() ?? "", /Tide: predicted "it comes in"/, "a message that came back unsent marked the picture's news told");
going.ended(false);
assert.match(message() ?? "", /Tide: predicted "it comes in"/, "a turn the tutor never answered marked the picture's news told");
going.ended(true);
assert.equal(message(), null, "the message queued behind an answered turn carried the picture's news again");
going.ended(true);

console.log("visual store: a picture's news goes once it has been delivered, and it belongs to its place; a queued message carries it once and one that comes back keeps it");
