import { core } from "../bridge";
import kit from "./kit.js?raw";
import { wholeTex } from "./tex";

export type Answer = { error?: string; [name: string]: unknown };
type Running = { n: number; drawn: boolean; idle: number; least: number; looked: number; end: ((answer: Answer) => void) | null };

const FRAME = "visual://localhost/";
const OPEN_MS = 8000;
const FIRST_MS = 5000;
const EACH_MS = 2000;
const IDLE_MS = 12_000;
const LOOK_MS = 15;
const QUICK_MS = 250;
const SETTLE_MS = 700;
const GROWN_AT_MOST = 400 * 2 ** 20;
const ERROR_AT_MOST = 300;
const GREEDY: Answer = { error: "it took too much memory and was stopped" };

let frame: HTMLIFrameElement;
let opening: Promise<void> | null = null;
let alone: Promise<unknown> = Promise.resolve();
let asked = 0;
const running = new Map<string, Running>();

const say = (words: object) => frame.contentWindow?.postMessage(words, "*");
const pause = (ms: number) => new Promise((done) => window.setTimeout(done, ms));

function hear(one: Running, said: unknown): void {
  if (typeof said !== "object" || said === null) return;
  const { n, error, ...answer } = said as Answer;
  if (n !== undefined && n !== one.n) return;
  if (n !== undefined && error === undefined) return one.end?.(answer);
  one.end?.({ ...answer, error: String(error || "the block did not run").slice(0, ERROR_AT_MOST) });
}

function open(): Promise<void> {
  opening ??= new Promise((done, refuse) => {
    const made = document.createElement("iframe");
    made.setAttribute("sandbox", "allow-scripts");
    made.style.cssText = "position:fixed;width:0;height:0;border:0;visibility:hidden";
    const timer = window.setTimeout(() => {
      made.remove();
      opening = null;
      refuse(new Error("the place it runs in did not open"));
    }, OPEN_MS);
    window.addEventListener("message", ({ source, data }) => {
      if (source !== made.contentWindow) return;
      const one = running.get(data?.id);
      if (one) hear(one, data.said);
      if (!data?.ready) return;
      window.clearTimeout(timer);
      done();
    });
    made.src = FRAME;
    frame = document.body.appendChild(made);
  });
  return opening;
}

export function stop(key: string, why: Answer = { error: "stopped" }): void {
  const one = running.get(key);
  if (!one) return;
  running.delete(key);
  window.clearTimeout(one.idle);
  say({ id: key });
  one.end?.(why);
}

async function watch(key: string, one: Running): Promise<void> {
  const { visualMemory } = await core();
  if (performance.now() - one.looked < QUICK_MS) await pause(LOOK_MS);
  while (one.end) {
    const now = await visualMemory();
    if (now === null) return;
    one.looked = performance.now();
    one.least = Math.min(one.least, now);
    if (now - one.least > GROWN_AT_MOST) return stop(key, GREEDY);
    await pause(LOOK_MS);
  }
}

async function run(key: string, source: string, what: object): Promise<Answer> {
  await open();
  const one = running.get(key) ?? { n: 0, drawn: false, idle: 0, least: Infinity, looked: -Infinity, end: null };
  if (!running.has(key)) say({ id: key, code: `${kit}\n${wholeTex(source)}` });
  running.set(key, one);
  window.clearTimeout(one.idle);
  const timer = window.setTimeout(() => stop(key, { error: "it ran for too long and was stopped" }), one.drawn ? EACH_MS : FIRST_MS);
  const answer = await new Promise<Answer>((done) => {
    one.n = ++asked;
    one.end = done;
    say({ id: key, ask: { ...what, n: one.n } });
    void watch(key, one);
  });
  window.clearTimeout(timer);
  one.end = null;
  one.drawn = true;
  if (answer.error === undefined) one.idle = window.setTimeout(() => stop(key), IDLE_MS);
  else stop(key);
  return answer;
}

export async function ask(key: string, source: string, what: object, wanted: () => boolean): Promise<Answer> {
  const answer = await run(key, source, what);
  if (answer !== GREEDY || !wanted()) return answer;
  const again = alone.then(() => pause(SETTLE_MS)).then(() => run(key, source, what));
  alone = again.catch(() => undefined);
  return again;
}

export const workers = () => running.size;
