import { core } from "../bridge";
import kit from "./kit.js?raw";
import { wholeTex } from "./tex";

export type Ask = { about?: true; values?: Record<string, unknown>; step?: number };
export type Answer = { error: string } | Record<string, unknown>;

const FRAME = (globalThis as { __MG_VISUAL_FRAME__?: string }).__MG_VISUAL_FRAME__ ?? "visual://localhost/";
const FIRST_MS = 5000;
const EACH_MS = 2000;
const IDLE_MS = 12_000;
const OPEN_MS = 8000;
const LOOK_MS = 15;
const LOOKED_MS = 250;
const SETTLE_MS = 700;
const GROWN_AT_MOST = 400 * 2 ** 20;
const ERROR_AT_MOST = 300;
const UNSAID = "the block did not run";
const GREEDY = { error: "it took too much memory and was stopped" };
const CROWDED = { error: "stopped while another picture took too much memory" };

type Waiting = { n: number; since: number; drawing: boolean; done: (answer: Answer) => void; timer: number };
type Running = { waiting: Map<number, Waiting>; drawn: boolean; idle: number };

let frame: HTMLIFrameElement | null = null;
let ready: Promise<void> | null = null;
let asked = 0;
const running = new Map<string, Running>();

function hear(event: MessageEvent): void {
  if (!frame || event.source !== frame.contentWindow) return;
  const { id, answer } = (event.data ?? {}) as { id?: unknown; answer?: unknown };
  const one = typeof id === "string" ? running.get(id) : undefined;
  if (!one || typeof answer !== "object" || answer === null) return;
  const given = answer as Record<string, unknown>;
  const failed = "error" in given ? { error: typeof given.error === "string" ? given.error.slice(0, ERROR_AT_MOST) : UNSAID } : null;
  if (typeof given.n === "number") return finish(one, given.n, failed ?? given);
  for (const n of [...one.waiting.keys()]) finish(one, n, failed ?? { error: UNSAID });
}

function finish(one: Running, n: number, answer: Answer): void {
  const found = one.waiting.get(n);
  if (!found) return;
  one.waiting.delete(n);
  if (found.drawing && !("error" in answer)) one.drawn = true;
  window.clearTimeout(found.timer);
  found.done(answer);
}

function open(): Promise<void> {
  ready ??= new Promise<void>((done, refuse) => {
    window.addEventListener("message", hear);
    const made = document.createElement("iframe");
    made.setAttribute("sandbox", "allow-scripts");
    made.setAttribute("aria-hidden", "true");
    made.tabIndex = -1;
    made.style.cssText = "position:fixed;width:0;height:0;border:0;visibility:hidden";
    const opened = (event: MessageEvent) => {
      if (event.source !== made.contentWindow || (event.data as { ready?: unknown })?.ready !== true) return;
      window.clearTimeout(timer);
      window.removeEventListener("message", opened);
      done();
    };
    const timer = window.setTimeout(() => {
      window.removeEventListener("message", opened);
      window.removeEventListener("message", hear);
      made.remove();
      frame = null;
      ready = null;
      refuse(new Error("the place it runs in did not open"));
    }, OPEN_MS);
    window.addEventListener("message", opened);
    made.src = FRAME;
    frame = made;
    document.body.appendChild(made);
  });
  return ready;
}

const say = (words: object) => frame?.contentWindow?.postMessage(words, "*");

const pause = (ms: number) => new Promise<void>((done) => window.setTimeout(done, ms));

export function stop(key: string, why: Answer = { error: "stopped" }): void {
  const one = running.get(key);
  if (!one) return;
  running.delete(key);
  window.clearTimeout(one.idle);
  say({ id: key, stop: true });
  for (const each of one.waiting.values()) {
    window.clearTimeout(each.timer);
    each.done(why);
  }
  one.waiting.clear();
}

let least = Infinity;
let looked = -Infinity;
let looking = false;

async function look(): Promise<void> {
  if (looking) return;
  looking = true;
  try {
    const api = await core();
    let began = Infinity;
    for (;;) {
      const busy = [...running].filter(([, one]) => one.waiting.size > 0).map(([key]) => key);
      const waited = performance.now() - Math.min(...busy.flatMap((key) => [...running.get(key)!.waiting.values()].map((each) => each.since)));
      const due = performance.now() - looked > LOOKED_MS;
      if (busy.length === 0 && !due) return;
      if (waited < LOOK_MS && !due) {
        await pause(LOOK_MS - waited);
        continue;
      }
      const now = await api.visualMemory();
      if (now === null) return;
      looked = performance.now();
      least = Math.min(least, now);
      began = Math.min(began, now);
      if (now - least > GROWN_AT_MOST) {
        const why = busy.length === 1 && now - began > GROWN_AT_MOST / 2 ? GREEDY : CROWDED;
        for (const key of [...running.keys()]) stop(key, why);
        return;
      }
      await pause(LOOK_MS);
    }
  } catch {
    return;
  } finally {
    looking = false;
  }
}

let turn: Promise<unknown> = Promise.resolve();

export async function ask(key: string, source: string, what: Ask): Promise<Answer> {
  const first = await askOnce(key, source, what);
  if (first !== CROWDED) return first;
  const alone = turn.then(() => pause(SETTLE_MS)).then(() => askOnce(key, source, what));
  turn = alone.catch(() => undefined);
  const again = await alone;
  return again === CROWDED ? GREEDY : again;
}

async function askOnce(key: string, source: string, what: Ask): Promise<Answer> {
  await open();
  let one = running.get(key);
  if (!one) {
    if (running.size === 0) {
      least = Infinity;
      looked = -Infinity;
    }
    one = { waiting: new Map(), drawn: false, idle: 0 };
    running.set(key, one);
    say({ id: key, source: `${kit}\n${wholeTex(source)}` });
  }
  const held = one;
  const n = ++asked;
  window.clearTimeout(held.idle);
  return new Promise((done) => {
    const settled = (answer: Answer) => {
      if (running.get(key) === held && held.waiting.size === 0) {
        window.clearTimeout(held.idle);
        held.idle = window.setTimeout(() => stop(key), IDLE_MS);
      }
      done(answer);
    };
    const timer = window.setTimeout(() => stop(key, { error: "it ran for too long and was stopped" }), held.drawn ? EACH_MS : FIRST_MS);
    held.waiting.set(n, { n, since: performance.now(), drawing: !what.about, done: settled, timer });
    say({ id: key, ask: { ...what, n } });
    void look();
  });
}

export const workers = () => running.size;
