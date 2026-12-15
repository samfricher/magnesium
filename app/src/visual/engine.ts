import kit from "./kit.js?raw";
import { wholeTex } from "./tex";

export type Ask = { about?: true; values?: Record<string, unknown>; step?: number };
export type Answer = { error: string } | Record<string, unknown>;

const FRAME = "visual://localhost/";
const FIRST_MS = 5000;
const EACH_MS = 2000;
const IDLE_MS = 12_000;
const OPEN_MS = 8000;

type Waiting = { n: number; done: (answer: Answer) => void; timer: number };
type Running = { waiting: Map<number, Waiting>; answered: boolean; idle: number };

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
  if (typeof given.n === "number") return finish(one, given.n, given);
  for (const n of [...one.waiting.keys()]) finish(one, n, { error: String(given.error ?? "the block did not run") });
}

function finish(one: Running, n: number, answer: Answer): void {
  const found = one.waiting.get(n);
  if (!found) return;
  one.waiting.delete(n);
  one.answered = true;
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

export function stop(key: string): void {
  const one = running.get(key);
  if (!one) return;
  running.delete(key);
  window.clearTimeout(one.idle);
  say({ id: key, stop: true });
  for (const each of one.waiting.values()) {
    window.clearTimeout(each.timer);
    each.done({ error: "stopped" });
  }
}

export async function ask(key: string, source: string, what: Ask): Promise<Answer> {
  await open();
  let one = running.get(key);
  if (!one) {
    one = { waiting: new Map(), answered: false, idle: 0 };
    running.set(key, one);
    say({ id: key, source: `${kit}\n${wholeTex(source)}` });
  }
  const held = one;
  const n = ++asked;
  window.clearTimeout(held.idle);
  return new Promise((done) => {
    const settled = (answer: Answer) => {
      window.clearTimeout(held.idle);
      held.idle = window.setTimeout(() => stop(key), IDLE_MS);
      done(answer);
    };
    const timer = window.setTimeout(
      () => {
        held.waiting.delete(n);
        stop(key);
        done({ error: "it ran for too long and was stopped" });
      },
      held.answered ? EACH_MS : FIRST_MS,
    );
    held.waiting.set(n, { n, done: settled, timer });
    say({ id: key, ask: { ...what, n } });
  });
}

export const workers = () => running.size;
