import { core } from "./bridge";
import { takeIpcLog } from "./ipcLog";
import { marks, onReady, shared, type Config } from "./boot";
import { boxOf } from "./lineBox";
import type { AgentEvent, Signals } from "./types";

type Op = { id: number; op: string; [key: string]: unknown };
type Result = { ok: boolean; error?: string; [key: string]: unknown };
type Latency = { samples: number; median_ms: number; p95_ms: number; max_ms: number; work_median_ms?: number; work_p95_ms?: number; work_max_ms?: number };

const QUIET_MS = 1500;
const KEYSTROKES = 60;

let config: Config | null = null;
let invokeFn: ((cmd: string, args?: Record<string, unknown>) => Promise<unknown>) | null = null;
const perfResult: { startup_ms?: number; ready_ms?: number; input?: Latency; input_error?: string; marks?: Record<string, number> } = {};

let measuring: Promise<unknown> | null = null;

async function invoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (!invokeFn) {
    const tauri = await import("@tauri-apps/api/core");
    invokeFn = tauri.invoke;
  }
  return invokeFn(cmd, args) as Promise<T>;
}

function nextPaint(): Promise<number> {
  return new Promise((done) => {
    requestAnimationFrame(() => {
      const channel = new MessageChannel();
      channel.port1.onmessage = () => done(performance.now());
      channel.port2.postMessage(0);
    });
  });
}

function afterTasks(): Promise<number> {
  return new Promise((done) => {
    const first = new MessageChannel();
    first.port1.onmessage = () => {
      const second = new MessageChannel();
      second.port1.onmessage = () => done(performance.now());
      second.port2.postMessage(0);
    };
    first.port2.postMessage(0);
  });
}

function frameWork(): Promise<{ painted: number; frame: number; done: number }> {
  return new Promise((resolve) => {
    requestAnimationFrame((frame) => {
      const channel = new MessageChannel();
      channel.port1.onmessage = () => {
        const painted = performance.now();
        void afterTasks().then((done) => resolve({ painted, frame, done }));
      };
      channel.port2.postMessage(0);
    });
  });
}

const sleep = (ms: number) => new Promise((done) => window.setTimeout(done, ms));

function measureStartup(found: Config): void {
  const calledAt = shared.readyAt ?? Date.now();
  void (async () => {
    await nextPaint();
    perfResult.startup_ms = Date.now() - found.started_ms;
    perfResult.ready_ms = calledAt - found.started_ms;
    perfResult.marks = Object.fromEntries(Object.entries({ ...marks, ...loadTimes() }).map(([name, at]) => [name, at - found.started_ms]));
    await writePerf();
    for (;;) {
      if (composer()) break;
      await sleep(250);
    }
    await measureInput();
  })();
}

function loadTimes(): Record<string, number> {
  const at = (ms: number) => Math.round(performance.timeOrigin + ms);
  const times: Record<string, number> = {};
  const nav = performance.getEntriesByType("navigation")[0] as PerformanceNavigationTiming | undefined;
  if (nav) {
    times["html asked"] = at(nav.requestStart || nav.startTime);
    times["html fetched"] = at(nav.responseEnd);
    times["html parsed"] = at(nav.domInteractive);
  }
  return times;
}

async function writePerf(): Promise<void> {
  await invoke("harness_write", { name: "perf", value: { ...perfResult, measured_at: new Date().toISOString() } }).catch(() => {});
}

type Field = HTMLInputElement | HTMLTextAreaElement;

const drawnNow = (element: HTMLElement): boolean => element.checkVisibility?.() !== false && element.getClientRects().length > 0;
const headDrawn = (element: HTMLElement): boolean => drawnNow(element) && element.getBoundingClientRect().height > 1;

function visible(element: Element): boolean {
  if (!(element instanceof HTMLElement) && !(element instanceof SVGElement)) return false;
  if (element.closest("[hidden], [aria-hidden='true'], [inert]")) return false;
  if (element.checkVisibility?.() === false) return false;
  const rects = element.getClientRects();
  if (rects.length === 0) return false;
  const style = getComputedStyle(element);
  if (style.visibility === "hidden" || style.display === "none" || Number(style.opacity) === 0) return false;
  return Array.from(rects).some((rect) => rect.width > 0 && rect.height > 0);
}

function composer(): HTMLElement | null {
  const found = ["answer", "composer"]
    .map((name) => Array.from(document.querySelectorAll<HTMLElement>(`[data-drive="${name}"]`)).find(visible) ?? null)
    .find((element) => element !== null);
  if (!found) return null;
  const field = editable(found);
  if (!field) return null;
  if ((field instanceof HTMLInputElement || field instanceof HTMLTextAreaElement) && (field.disabled || field.readOnly)) return null;
  if (field.getAttribute("aria-disabled") === "true") return null;
  return field;
}

function editable(element: Element | null): HTMLElement | null {
  if (!element) return null;
  if (element instanceof HTMLTextAreaElement) return element;
  if (element instanceof HTMLInputElement && !["button", "submit", "checkbox", "radio", "range", "file"].includes(element.type)) return element;
  if (element instanceof HTMLElement && element.isContentEditable) return element;
  return element.querySelector<HTMLElement>("textarea, input:not([type=button]):not([type=submit]):not([type=checkbox]):not([type=radio]), [contenteditable=''], [contenteditable='true']");
}

const collapse = (text: string) => text.replace(/\s+/g, " ").trim();
const CLICKABLE = "button, a[href], [role=button], [role=link], [role=tab], [role=menuitem], [role=option], label, summary, input, select, textarea, [tabindex], [data-drive]";

function find(target: string, driveOnly = false, last = false): HTMLElement | null {
  const all_ = Array.from(document.querySelectorAll<HTMLElement>(`[data-drive="${CSS.escape(target)}"]`));
  const named = all_.filter(visible);
  if (named.length === 0 && /^tab-\d+$/.test(target)) return all_.find((element) => element.closest(".tabs[hidden]")) ?? null;
  if (named.length > 0 || driveOnly) return named[last ? named.length - 1 : 0] ?? null;
  const wanted = collapse(target).toLowerCase();
  const all = Array.from(document.body.querySelectorAll<HTMLElement>("*")).filter(
    (element) => !["SCRIPT", "STYLE", "TEMPLATE"].includes(element.tagName) && visible(element),
  );
  const label = (element: HTMLElement) =>
    collapse(element.innerText || element.getAttribute("aria-label") || element.getAttribute("title") || (element as HTMLInputElement).value || "").toLowerCase();
  const innermost = (match: (element: HTMLElement) => boolean) => {
    const hits = all.filter(match);
    return hits.filter((hit) => !hits.some((other) => other !== hit && hit.contains(other)));
  };
  for (const match of [(element: HTMLElement) => label(element) === wanted, (element: HTMLElement) => label(element).includes(wanted)]) {
    const hits = innermost(match);
    if (hits.length === 0) continue;
    const clickable = hits.map((hit) => hit.closest<HTMLElement>(CLICKABLE) ?? hit);
    return clickable.find((element) => element.matches(CLICKABLE)) ?? clickable[0];
  }
  return null;
}

const seenAs = new WeakMap<Element, number>();
let seen = 0;
const named = (element: Element): number => {
  if (!seenAs.has(element)) seenAs.set(element, (seen += 1));
  return seenAs.get(element)!;
};
const pictures = () => Array.from(document.querySelectorAll<HTMLElement>('.session.in-front [data-role="visual"]'));

function wanted(op: Op, last = false): HTMLElement | null {
  if (typeof op.picture === "number") return pictures()[op.picture]?.querySelector<HTMLElement>(`[data-drive="${CSS.escape(String(op.target))}"]`) ?? null;
  return find(String(op.target ?? ""), op.by === "drive", last);
}

function focusName(): string | null {
  const held = document.activeElement as HTMLElement | null;
  return held && held !== document.body ? (held.dataset.drive ?? held.dataset.role ?? held.className) : null;
}

type CitedInView = { page: number; lines: number; over: string; in_view: boolean };

function citedInView(pdf: HTMLElement): CitedInView | null {
  const shades = Array.from(pdf.querySelectorAll<HTMLElement>(".textLayer > .doc-cited"));
  if (shades.length === 0) return null;
  const boxes = shades.map((shade) => shade.getBoundingClientRect());
  const layer = shades[0].parentElement!;
  const over = Array.from(layer.querySelectorAll<HTMLElement>("span"))
    .filter((span) => {
      const box = span.getBoundingClientRect();
      const x = (box.left + box.right) / 2;
      const y = (box.top + box.bottom) / 2;
      return box.width > 0 && boxes.some((shade) => x >= shade.left && x <= shade.right && y >= shade.top && y <= shade.bottom);
    })
    .map((span) => span.textContent ?? "")
    .join(" ");
  const frame = pdf.getBoundingClientRect();
  return {
    page: Number(shades[0].closest<HTMLElement>(".doc-page")?.dataset.page ?? 0),
    lines: shades.length,
    over,
    in_view: boxes[0].height > 0 && boxes[0].top >= frame.top && boxes[0].bottom <= frame.bottom,
  };
}

function pdfInView(): { page: number; of: number; zoom: string | null; drawn: number; inkRead: string | null; cited: CitedInView | null } | null {
  const pdf = Array.from(document.querySelectorAll<HTMLElement>(".doc-pdf")).find(visible);
  if (!pdf) return null;
  const pages = Array.from(pdf.querySelectorAll<HTMLElement>(".doc-page"));
  const page = pages.filter((each) => each.offsetTop <= pdf.scrollTop + 24).length || 1;
  const zoom = pdf.closest(".panel.side")?.querySelector<HTMLElement>("[data-drive=zoom-fit]")?.innerText ?? null;
  return { page, of: pages.length, zoom, drawn: pdf.querySelectorAll(".doc-page canvas").length, inkRead: pdf.getAttribute("data-ink-read"), cited: citedInView(pdf) };
}

function focusable(element: HTMLElement): HTMLElement {
  if (element.matches("button, a[href], input, select, textarea, [tabindex], [contenteditable='true'], [contenteditable='']")) return element;
  return element.querySelector<HTMLElement>("button, a[href], input, select, textarea, [tabindex], [contenteditable='true'], [contenteditable='']") ?? element;
}

function tabbables(): HTMLElement[] {
  return Array.from(
    document.querySelectorAll<HTMLElement>("button, a[href], input, select, textarea, [tabindex], [contenteditable='true'], [contenteditable='']"),
  ).filter((element) => element.tabIndex >= 0 && !(element as HTMLButtonElement).disabled && visible(element));
}

function setValue(field: Field, value: string): void {
  const proto = field instanceof HTMLTextAreaElement ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
  const setter = Object.getOwnPropertyDescriptor(proto, "value")?.set;
  setter?.call(field, value);
  field.dispatchEvent(new Event("input", { bubbles: true }));
}

function insert(target: HTMLElement, text: string): void {
  target.focus();
  if (document.execCommand("insertText", false, text)) return;
  if (target instanceof HTMLInputElement || target instanceof HTMLTextAreaElement) {
    const start = target.selectionStart ?? target.value.length;
    const end = target.selectionEnd ?? target.value.length;
    setValue(target, target.value.slice(0, start) + text + target.value.slice(end));
    target.setSelectionRange(start + text.length, start + text.length);
  } else if (boxOf(target)) {
    const box = boxOf(target)!;
    const line = box.value();
    const at = box.from();
    box.put(line.slice(0, at) + text + line.slice(box.to()));
    box.select(at + text.length);
  } else {
    target.textContent = (target.textContent ?? "") + text;
    target.dispatchEvent(new InputEvent("input", { bubbles: true, inputType: "insertText", data: text }));
  }
}

type MathsField = HTMLElement & { executeCommand: (command: unknown) => boolean; hasFocus: () => boolean };

function mathsField(): MathsField | null {
  const active = document.activeElement;
  return active instanceof HTMLElement && active.tagName === "MATH-FIELD" ? (active as MathsField) : null;
}

async function pressTaken(): Promise<void> {
  await sleep(0);
  const arriving = () => Array.from(document.querySelectorAll<MathsField>("math-field")).some((field) => field !== document.activeElement && field.hasFocus?.());
  for (let i = 0; i < 40 && arriving(); i++) await sleep(5);
}

const SHIFTED: Record<string, string> = { "(": "Digit9", ")": "Digit0", _: "Minus", "^": "Digit6", "<": "Comma", ">": "Period", "|": "Backslash", "+": "Equal", "*": "Digit8", "!": "Digit1", "%": "Digit5", "{": "BracketLeft", "}": "BracketRight" };
const UNSHIFTED: Record<string, string> = { " ": "Space", "-": "Minus", "/": "Slash", "=": "Equal", ",": "Comma", ";": "Semicolon", ".": "Period", "[": "BracketLeft", "]": "BracketRight", "'": "Quote" };

function typeMaths(field: MathsField, text: string): void {
  const sink = field.shadowRoot?.querySelector<HTMLElement>("[part=keyboard-sink]");
  if (!sink) return;
  for (const c of text) {
    const code = /[a-z]/i.test(c) ? `Key${c.toUpperCase()}` : /\d/.test(c) ? `Digit${c}` : (SHIFTED[c] ?? UNSHIFTED[c] ?? "");
    const init = { key: c, code, shiftKey: /[A-Z]/.test(c) || SHIFTED[c] !== undefined, bubbles: true, composed: true, cancelable: true };
    if (sink.dispatchEvent(new KeyboardEvent("keydown", init))) {
      sink.textContent = c;
      sink.dispatchEvent(new InputEvent("input", { data: c, inputType: "insertText", bubbles: true, composed: true }));
    }
    sink.dispatchEvent(new KeyboardEvent("keyup", init));
  }
}

function keyEvent(type: string, key: string, mods: { meta?: boolean; shift?: boolean; alt?: boolean; ctrl?: boolean }): KeyboardEvent {
  const code = key.length === 1 ? (/[a-z]/i.test(key) ? `Key${key.toUpperCase()}` : /\d/.test(key) ? `Digit${key}` : "") : key;
  return new KeyboardEvent(type, {
    key,
    code,
    bubbles: true,
    cancelable: true,
    composed: true,
    metaKey: !!mods.meta,
    shiftKey: !!mods.shift,
    altKey: !!mods.alt,
    ctrlKey: !!mods.ctrl,
  });
}

function press(key: string, mods: { meta?: boolean; shift?: boolean; alt?: boolean; ctrl?: boolean }): void {
  const target = (document.activeElement as HTMLElement | null) ?? document.body;
  const down = keyEvent("keydown", key, mods);
  const handled = !target.dispatchEvent(down);
  if (!handled && key.length === 1 && !mods.meta && !mods.ctrl) {
    const field = editable(target);
    if (field === target) insert(target, key);
  }
  if (!handled) {
    if (key === "Enter") {
      if (target instanceof HTMLButtonElement || target.matches("a[href], [role=button], summary")) target.click();
      else if (target instanceof HTMLInputElement && target.form) target.form.requestSubmit();
      else if ((target instanceof HTMLTextAreaElement || target.isContentEditable) && !mods.meta && !mods.ctrl) insert(target, "\n");
    } else if (key === " " && (target instanceof HTMLButtonElement || target.matches("[role=button], summary"))) {
      target.click();
    } else if (key === "Tab") {
      const list = tabbables();
      const at = list.indexOf(target);
      const next = list[(at + (mods.shift ? -1 : 1) + list.length) % list.length];
      next?.focus();
    }
  }
  target.dispatchEvent(keyEvent("keyup", key, mods));
}

function click(element: HTMLElement): void {
  element.scrollIntoView({ block: "nearest" });
  const rect = element.getBoundingClientRect();
  const at = { bubbles: true, cancelable: true, composed: true, clientX: rect.left + rect.width / 2, clientY: rect.top + rect.height / 2, button: 0 };
  element.dispatchEvent(new PointerEvent("pointerdown", { ...at, pointerType: "mouse", isPrimary: true }));
  element.dispatchEvent(new MouseEvent("mousedown", at));
  if (element.matches("button, a[href], input, select, textarea, [tabindex]")) element.focus();
  element.dispatchEvent(new PointerEvent("pointerup", { ...at, pointerType: "mouse", isPrimary: true }));
  element.dispatchEvent(new MouseEvent("mouseup", at));
  element.click();
}

function percentile(sorted: number[], p: number): number {
  const at = Math.min(sorted.length - 1, Math.max(0, Math.ceil((p / 100) * sorted.length) - 1));
  return sorted[at];
}

async function measureInput(): Promise<Latency | { error: string }> {
  if (measuring) await measuring;
  const run = (async () => {
    const field = composer();
    if (!field) {
      perfResult.input_error = "no composer to type into";
      await writePerf();
      return { error: perfResult.input_error };
    }
    const isField = field instanceof HTMLInputElement || field instanceof HTMLTextAreaElement;
    const box = isField ? null : boxOf(field);
    const before = isField ? (field as Field).value : box ? box.value() : field.innerHTML;
    const typed = isField ? (field as Field).value : field.textContent ?? "";
    const focusedBefore = document.activeElement as HTMLElement | null;
    field.focus();
    const samples: number[] = [];
    const work: number[] = [];
    let text = typed;
    for (let i = 0; i < KEYSTROKES; i++) {
      const key = "abcdefghijklmnopqrstuvwxyz"[i % 26];
      await nextPaint();
      const start = performance.now();
      field.dispatchEvent(keyEvent("keydown", key, {}));
      text += key;
      if (isField) setValue(field as Field, text);
      else if (box) insert(field, key);
      else {
        field.textContent = text;
        field.dispatchEvent(new InputEvent("input", { bubbles: true, inputType: "insertText", data: key }));
      }
      field.dispatchEvent(keyEvent("keyup", key, {}));
      await Promise.resolve();
      const handled = performance.now();
      const { painted, frame, done } = await frameWork();
      samples.push(painted - start);
      work.push(handled - start + (done - Math.max(frame, handled)));
    }
    if (isField) setValue(field as Field, before);
    else if (box) box.put(before);
    else {
      field.innerHTML = before;
      field.dispatchEvent(new InputEvent("input", { bubbles: true, inputType: "deleteContent" }));
    }
    focusedBefore?.focus();
    const sorted = [...samples].sort((a, b) => a - b);
    const round = (n: number) => Math.round(n * 100) / 100;
    const latency: Latency = {
      samples: samples.length,
      median_ms: round(percentile(sorted, 50)),
      p95_ms: round(percentile(sorted, 95)),
      max_ms: round(sorted[sorted.length - 1]),
    };
    const worked = [...work].sort((a, b) => a - b);
    latency.work_median_ms = round(percentile(worked, 50));
    latency.work_p95_ms = round(percentile(worked, 95));
    latency.work_max_ms = round(worked[worked.length - 1]);
    perfResult.input = latency;
    delete perfResult.input_error;
    await writePerf();
    return latency;
  })();
  measuring = run;
  try {
    return await run;
  } finally {
    measuring = null;
  }
}

let running = false;
let lastEventAt = 0;
let deltas = 0;
let turnsEnded = 0;
let stepsBegun = 0;
let marksSeen = 0;

type Entry =
  | { at: string; kind: "send" | "new_lesson" | "shown"; text: string; sent?: string; from?: string; signals?: Signals; refused?: true }
  | { at: string; kind: "reply"; text: string; ok: boolean; interrupted: boolean; error: string | null }
  | { at: string; kind: "marked"; mark: unknown }
  | { at: string; kind: "plan_changed"; what: string[] }
  | { at: string; kind: "notice"; text: string }
  | { at: string; kind: "closing"; lines: string[] }
  | { at: string; kind: "step"; n: number; of: number; name: string };
const transcript: Entry[] = [];
let refusing = 0;
let replyBlocks: string[] = [];
let replyStreaming = "";

const heard: { type: string; at: number; doing?: string | null }[] = [];

function note(event: AgentEvent): void {
  if (event.type !== "text_delta") heard.push({ type: event.type, at: performance.now(), ...(event.type === "working" ? { doing: event.doing } : {}) });
  if (heard.length > 400) heard.splice(0, heard.length - 400);
  const at = new Date().toISOString();
  switch (event.type) {
    case "turn_started":
      replyBlocks = [];
      replyStreaming = "";
      break;
    case "text_delta":
      replyStreaming += event.text;
      break;
    case "text_done":
      replyBlocks.push(event.text);
      replyStreaming = "";
      break;
    case "turn_ended": {
      const text = [...replyBlocks, replyStreaming].filter((block) => block.trim() !== "").join("\n\n");
      transcript.push({ at, kind: "reply", text, ok: event.ok, interrupted: event.interrupted, error: event.error });
      replyBlocks = [];
      replyStreaming = "";
      break;
    }
    case "marked":
      transcript.push({ at, kind: "marked", mark: event.mark });
      break;
    case "plan_changed":
      transcript.push({ at, kind: "plan_changed", what: event.what });
      break;
    case "notice":
      transcript.push({ at, kind: "notice", text: event.text });
      break;
    case "closing":
      transcript.push({ at, kind: "closing", lines: event.lines });
      break;
    case "step_begun":
      transcript.push({ at, kind: "step", n: event.n, of: event.of, name: event.name });
      break;
  }
}

async function listen(): Promise<void> {
  const c = await core();
  const send = c.send.bind(c);
  const sendNewLesson = c.sendNewLesson.bind(c);
  const sendShown = c.sendShown.bind(c);
  c.send = (text: string, signals?: Signals) => {
    const refused = refusing > 0;
    if (refused) refusing -= 1;
    transcript.push({ at: new Date().toISOString(), kind: "send", text, ...(signals ? { signals } : {}), ...(refused ? { refused } : {}) });
    return refused ? Promise.reject(new Error("The message could not be sent.")) : send(text, signals);
  };
  c.sendNewLesson = (goal: string) => {
    transcript.push({ at: new Date().toISOString(), kind: "new_lesson", text: goal, from: new Error().stack?.split("\n").slice(1, 9).join(" | ") });
    return sendNewLesson(goal);
  };
  c.sendShown = (shown: string, sent: string) => {
    transcript.push({ at: new Date().toISOString(), kind: "shown", text: shown, sent });
    return sendShown(shown, sent);
  };
  await c.onEvent((event) => {
    lastEventAt = Date.now();
    if (event.type === "turn_started") running = true;
    if (event.type === "text_delta" || event.type === "text_done") deltas += 1;
    if (event.type === "turn_ended" || event.type === "exited") {
      running = false;
      turnsEnded += 1;
    }
    if (event.type === "step_begun") stepsBegun += 1;
    if (event.type === "marked" && !event.quiet) marksSeen += 1;
    note(event);
  });
}

async function waitReply(timeoutMs: number): Promise<Result> {
  const start = Date.now();
  const from = deltas;
  const ended = turnsEnded;
  while (Date.now() - start < timeoutMs) {
    if (deltas - from >= 3 || turnsEnded > ended) {
      await nextPaint();
      return { ok: true, waited_ms: Date.now() - start, ended: turnsEnded > ended };
    }
    await sleep(20);
  }
  return { ok: false, error: `no reply within ${timeoutMs} ms`, waited_ms: Date.now() - start };
}

async function waitIdle(timeoutMs: number, quietMs = QUIET_MS): Promise<Result> {
  const start = Date.now();
  let quietSince = 0;
  while (Date.now() - start < timeoutMs) {
    const idle = !running && (await invoke<boolean>("harness_idle").catch(() => true));
    const now = Date.now();
    if (idle && now - Math.max(lastEventAt, start) >= quietMs) {
      quietSince ||= now;
      if (now - quietSince >= 200) return { ok: true, waited_ms: now - start };
    } else quietSince = 0;
    await sleep(100);
  }
  return { ok: false, error: `still busy after ${timeoutMs} ms`, waited_ms: Date.now() - start };
}

type Until = { text?: string; drive?: string; selector?: string; gone?: boolean; anywhere?: boolean };

const quoted = (words: string) =>
  !words.includes("'") ? `'${words}'` : !words.includes('"') ? `"${words}"` : `concat('${words.split("'").join(`', "'", '`)}')`;

function inView(element: Element): boolean {
  return Array.from(element.getClientRects()).some((rect) => rect.bottom > 0 && rect.right > 0 && rect.top < window.innerHeight && rect.left < window.innerWidth && rect.width > 0 && rect.height > 0);
}

function holds(until: Until): boolean {
  const seen = (element: Element | null | undefined) =>
    !!element && visible(element) && element.checkVisibility?.({ opacityProperty: true, visibilityProperty: true, contentVisibilityAuto: true }) !== false && (until.anywhere || inView(element));
  let found = false;
  if (until.drive !== undefined) found = Array.from(document.querySelectorAll(`[data-drive="${CSS.escape(until.drive)}"]`)).some(seen);
  else if (until.selector !== undefined) found = Array.from(document.querySelectorAll(until.selector)).some(seen);
  else if (until.text !== undefined) {
    const hits = document.evaluate(`//text()[contains(., ${quoted(until.text)})]`, document.body, null, XPathResult.ORDERED_NODE_SNAPSHOT_TYPE, null);
    for (let i = 0; i < hits.snapshotLength && !found; i++) found = seen(hits.snapshotItem(i)?.parentElement);
  }
  return until.gone ? !found : found;
}

const epochNow = () => performance.timeOrigin + performance.now();
const round1 = (n: number) => Math.round(n * 10) / 10;

type Boot = { frames: number; blank_frames: number; frames_before_drawn: number; drawn_at: number | null; quiet_at: number | null; watch_from: number; gaps: number[]; timed_out: boolean };
let booting: Promise<Boot> | null = null;

function watchBoot(op: Op): Promise<Boot> {
  const until = (op.until ?? {}) as Until;
  const ms = Number(op.ms ?? 15_000);
  const quiet = Number(op.quiet_ms ?? 300);
  const from = performance.now();
  let changed = from;
  const watch = new MutationObserver(() => (changed = performance.now()));
  watch.observe(document.documentElement, { subtree: true, childList: true, attributes: true, characterData: true });
  return new Promise((done) => {
    const boot: Boot = { frames: 0, blank_frames: 0, frames_before_drawn: 0, drawn_at: null, quiet_at: null, watch_from: round1(performance.timeOrigin + from), gaps: [], timed_out: false };
    let last = from;
    let drawnAt: number | null = null;
    const finish = (timedOut: boolean) => {
      watch.disconnect();
      boot.timed_out = timedOut;
      done(boot);
    };
    const tick = (now: number) => {
      boot.frames += 1;
      boot.gaps.push(round1(now - last));
      last = now;
      if (drawnAt === null) {
        const root = document.getElementById("root");
        if (!root || root.childElementCount === 0 || (root.textContent ?? "").trim() === "") boot.blank_frames += 1;
        if (holds(until)) {
          drawnAt = now;
          const channel = new MessageChannel();
          channel.port1.onmessage = () => (boot.drawn_at = round1(epochNow()));
          channel.port2.postMessage(0);
        } else boot.frames_before_drawn += 1;
      } else if (now - Math.max(changed, drawnAt) >= quiet) {
        boot.quiet_at = round1(performance.timeOrigin + Math.max(changed, drawnAt));
        return finish(false);
      }
      if (now - from > ms) return finish(true);
      requestAnimationFrame(tick);
    };
    requestAnimationFrame(tick);
  });
}

async function act(spec: Record<string, unknown>): Promise<string | null> {
  if (spec.click !== undefined) {
    const element = find(String(spec.click), spec.by === "drive");
    if (!element) return `nothing visible is named ${JSON.stringify(spec.click)}`;
    click(element);
    return null;
  }
  if (spec.key !== undefined) {
    press(String(spec.key), spec as { meta?: boolean; shift?: boolean; alt?: boolean; ctrl?: boolean });
    return null;
  }
  if (Array.isArray(spec.menu)) {
    try {
      await invoke<string>("harness_menu_click", { path: spec.menu.map(String) });
      return null;
    } catch (error) {
      return String(error);
    }
  }
  return "name a click, a key or a menu";
}

async function transition(op: Op): Promise<Result> {
  const until = (op.until ?? null) as Until | null;
  const ms = Number(op.ms ?? 10_000);
  const quiet = Number(op.quiet_ms ?? 300);
  const action = (op.action ?? {}) as Record<string, unknown>;
  if (until && !op.allow_already && holds(until)) return { ok: false, error: `already holds before the action: ${JSON.stringify(until)}` };
  await nextPaint();
  let changed = 0;
  const watch = new MutationObserver(() => (changed = performance.now()));
  watch.observe(document.documentElement, { subtree: true, childList: true, attributes: true, characterData: true });
  const started = performance.now();
  changed = started;
  const failed = await act(action);
  if (failed) {
    watch.disconnect();
    return { ok: false, error: failed };
  }
  await Promise.resolve();
  const scripted = performance.now();
  document.documentElement.getBoundingClientRect();
  const worked = performance.now();
  let firstFrame = false;
  const painted = await new Promise<number>((done) => {
    requestAnimationFrame(() => {
      firstFrame = until ? holds(until) : true;
      const channel = new MessageChannel();
      channel.port1.onmessage = () => done(performance.now());
      channel.port2.postMessage(0);
    });
  });
  const gaps: { at: number; ms: number }[] = [{ at: painted, ms: painted - started }];
  let drawnFrame: number | null = until ? null : painted;
  let drawnPaint: number | null = until ? null : painted;
  let settled: number | null = null;
  await new Promise<void>((done) => {
    let last = painted;
    const tick = (now: number) => {
      gaps.push({ at: now, ms: now - last });
      last = now;
      if (drawnFrame === null && until && holds(until)) {
        drawnFrame = now;
        const channel = new MessageChannel();
        channel.port1.onmessage = () => (drawnPaint = performance.now());
        channel.port2.postMessage(0);
      }
      if (drawnFrame !== null && now - Math.max(changed, drawnFrame) >= quiet) {
        settled = Math.max(changed, drawnFrame);
        return done();
      }
      if (now - started > ms) return done();
      requestAnimationFrame(tick);
    };
    requestAnimationFrame(tick);
  });
  watch.disconnect();
  if (drawnFrame !== null && drawnPaint === null) await nextPaint();
  const end: number = settled ?? performance.now();
  const within = gaps.filter((gap) => gap.at <= end + 1).map((gap) => round1(gap.ms));
  return {
    ok: drawnFrame !== null,
    ...(drawnFrame === null ? { error: `not drawn within ${ms} ms: ${JSON.stringify(until)}` } : {}),
    paint_ms: round1(painted - started),
    work_ms: round1(worked - started),
    script_ms: round1(scripted - started),
    first_frame: firstFrame,
    drawn_ms: drawnPaint === null ? null : round1(drawnPaint - started),
    settled_ms: settled === null ? null : round1(settled - started),
    started_at: round1(performance.timeOrigin + started),
    gaps_until_settled: within,
    gaps: gaps.map((gap) => round1(gap.ms)),
  };
}

async function run(op: Op): Promise<Result> {
  switch (op.op) {
    case "type": {
      const maths = mathsField();
      if (maths) {
        typeMaths(maths, String(op.text ?? ""));
        return { ok: true };
      }
      const target = document.activeElement as HTMLElement | null;
      const field = target && target !== document.body ? (editable(target) ?? composer()) : composer();
      if (!target || !field) return { ok: false, error: "no text field has focus" };
      if (op.replace && (field instanceof HTMLInputElement || field instanceof HTMLTextAreaElement)) field.select();
      else if (op.replace) boxOf(field)?.select(0, boxOf(field)!.value().length);
      insert(field, String(op.text ?? ""));
      return { ok: true };
    }
    case "key": {
      const repeat = Math.max(1, Math.min(200, Math.floor(Number(op.repeat ?? 1)) || 1));
      if (op.native) {
        const { key, meta, shift, alt, ctrl } = op as { key?: string; meta?: boolean; shift?: boolean; alt?: boolean; ctrl?: boolean };
        for (let i = 0; i < repeat; i++) {
          try {
            await invoke("harness_press", { key: String(key ?? ""), held: { meta: !!meta, shift: !!shift, alt: !!alt, ctrl: !!ctrl } });
          } catch (error) {
            return { ok: false, error: String(error) };
          }
          await nextPaint();
        }
        return { ok: true, focused: describe(document.activeElement) };
      }
      for (let i = 0; i < repeat; i++) {
        if (i > 0) await pressTaken();
        const maths = mathsField();
        if (maths && op.key === "Tab" && !op.meta && !op.ctrl && !op.alt) {
          maths.executeCommand(op.shift ? "moveToPreviousGroup" : "moveToNextGroup");
        } else {
          press(String(op.key ?? ""), op as { meta?: boolean; shift?: boolean; alt?: boolean; ctrl?: boolean });
        }
      }
      return { ok: true, focused: describe(document.activeElement) };
    }
    case "batch": {
      const ops = Array.isArray(op.ops) ? (op.ops as Op[]) : [];
      const results: Result[] = [];
      for (const each of ops) {
        const res = await run(each);
        results.push(res);
        if (!res.ok && !op.continue_on_error) return { ok: false, error: res.error, results };
      }
      return { ok: true, results };
    }
    case "switch": {
      const element = find(String(op.target ?? ""), op.by === "drive");
      if (!element) return { ok: false, error: `nothing visible is named ${JSON.stringify(op.target)}` };
      const ms = Number(op.ms ?? 800);
      const look = () => {
        const view = Array.from(document.querySelectorAll<HTMLElement>(".session.in-front, .views > .view")).find(visible);
        if (!view) return { words: 0, text: "", lines: [] as string[] };
        const lines = Array.from(view.querySelectorAll<HTMLElement>("h1, h2, h3, p, button, li, textarea"))
          .filter(visible)
          .slice(0, 8)
          .map((line) => `${collapse(line.innerText || line.getAttribute("aria-label") || "").slice(0, 24)} @${Math.round(line.getBoundingClientRect().top)}`);
        const text = collapse(view.innerText);
        return { words: text.length, text, lines };
      };
      const standsAt = (line: string) => line.slice(line.lastIndexOf(" @"));
      const parted = (a: string, b: string) => {
        let at = 0;
        while (at < a.length && at < b.length && a[at] === b[at]) at++;
        const from = Math.max(0, at - 20);
        return { was: a.slice(from, at + 30), now: b.slice(from, at + 30) };
      };
      const before = look();
      const started = performance.now();
      click(element);
      const frames: { at: number; words: number; text: string; lines: string[]; focus: string }[] = [];
      await new Promise<void>((done) => {
        const tick = (now: number) => {
          const seen = { ...look(), focus: describe(document.activeElement) ?? "" };
          const last = frames[frames.length - 1];
          if (!last || last.text !== seen.text || last.lines.join("|") !== seen.lines.join("|") || last.focus !== seen.focus) frames.push({ at: Math.round(now - started), ...seen });
          if (now - started < ms) requestAnimationFrame(tick);
          else done();
        };
        requestAnimationFrame(tick);
      });
      const brief = (frame: (typeof frames)[number], previous?: (typeof frames)[number]) => ({
        at: frame.at,
        words: frame.words,
        lines: frame.lines,
        focus: frame.focus,
        moved: previous ? frame.lines.some((line, n) => previous.lines[n] !== undefined && standsAt(line) !== standsAt(previous.lines[n])) || frame.lines.length !== previous.lines.length : false,
        ...(previous && previous.text !== frame.text ? { text: parted(previous.text, frame.text) } : {}),
      });
      const unchanged = (frame: (typeof frames)[number]) => frame.lines.join("|") === before.lines.join("|");
      const answered = frames.findIndex((frame) => !unchanged(frame));
      const shown = answered === -1 ? frames : frames.slice(answered);
      return {
        ok: true,
        before: before.lines.slice(0, 3),
        answered_at: answered === -1 ? null : frames[answered].at,
        first: shown[0] ? brief(shown[0]) : null,
        changes_after_first: shown.slice(1).map((frame, n) => brief(frame, shown[n])),
        focused: describe(document.activeElement),
      };
    }
    case "click": {
      const element = wanted(op, op.last === true);
      if (!element) return { ok: false, error: `nothing visible is named ${JSON.stringify(op.target)}` };
      if (!op.timed) {
        click(element);
        return { ok: true, clicked: describe(element) };
      }
      await nextPaint();
      const started = performance.now();
      if (op.bare) element.click();
      else click(element);
      const painted = await nextPaint();
      const gaps: { at: number; ms: number }[] = [];
      await new Promise<void>((done) => {
        let last = painted;
        const tick = (now: number) => {
          gaps.push({ at: now, ms: now - last });
          last = now;
          if (now - started < Number(op.timed)) requestAnimationFrame(tick);
          else done();
        };
        requestAnimationFrame(tick);
      });
      const slow = gaps.filter((gap) => gap.ms > 50);
      return {
        ok: true,
        clicked: describe(element),
        paint_ms: Math.round(painted - started),
        longest_gap_ms: Math.round(Math.max(0, ...gaps.map((gap) => gap.ms))),
        slow_frames: slow.map((gap) => Math.round(gap.ms)),
        settled_ms: Math.round((slow.length > 0 ? slow[slow.length - 1].at : painted) - started),
      };
    }
    case "focus": {
      const element = wanted(op);
      if (!element) return { ok: false, error: `nothing visible is named ${JSON.stringify(op.target)}` };
      const target = editable(element) ?? focusable(element);
      target.focus();
      return { ok: document.activeElement === target, focused: describe(document.activeElement) };
    }
    case "slide": {
      const element = wanted(op);
      if (element?.getAttribute("role") === "slider") {
        const now = () => Number(element.getAttribute("aria-valuenow"));
        const wanted = Number(op.value);
        element.focus();
        for (let n = 0, was = NaN; n < 2000 && Math.abs(now() - wanted) > 1e-9 && now() !== was; n++) {
          was = now();
          press(was < wanted ? "ArrowRight" : "ArrowLeft", {});
          await sleep(0);
        }
        return { ok: Math.abs(now() - wanted) < 1e-9, value: now() };
      }
      if (!(element instanceof HTMLInputElement) || element.type !== "range") return { ok: false, error: `no slider is named ${JSON.stringify(op.target)}` };
      setValue(element, String(op.value ?? ""));
      return { ok: true, value: Number(element.value) };
    }
    case "wait_idle":
      return waitIdle(Number(op.timeout_ms ?? 120_000), op.quiet_ms === undefined ? QUIET_MS : Number(op.quiet_ms));
    case "wait_reply":
      return waitReply(Number(op.timeout_ms ?? 120_000));
    case "plan": {
      const c = await core();
      try {
        return { ok: true, plan: await c.plan() };
      } catch (error) {
        return { ok: false, error: String(error) };
      }
    }
    case "transcript":
      return { ok: true, transcript };
    case "refuse_sends":
      refusing = Number(op.count ?? 1);
      return { ok: true };
    case "wait":
      await sleep(Number(op.ms ?? 0));
      return { ok: true };
    case "text": {
      const root = document.documentElement;
      const was = root.hasAttribute("data-whole");
      root.setAttribute("data-whole", "");
      const text = document.body.innerText;
      if (!was) root.removeAttribute("data-whole");
      return { ok: true, text };
    }
    case "boxes": {
      const found = Array.from(document.querySelectorAll<HTMLElement>(String(op.selector ?? "")));
      const boxes = found.map((el) => {
        const box = el.getBoundingClientRect();
        return { top: Math.round(box.top), bottom: Math.round(box.bottom), left: Math.round(box.left), right: Math.round(box.right), scrolls: el.scrollHeight > el.clientHeight + 1, text: (el.textContent ?? "").trim().slice(0, 60) };
      });
      return { ok: true, boxes, view: { width: window.innerWidth, height: window.innerHeight } };
    }
    case "fit": {
      const cards = pictures().filter((each) => !each.classList.contains("tall") && !each.classList.contains("waiting") && each.checkVisibility());
      return {
        ok: true,
        cards: cards.map((card) => {
          const box = card.getBoundingClientRect();
          const title = card.querySelector<HTMLElement>(".vis-title");
          const rows = Array.from(card.querySelectorAll<HTMLElement>(".vis-top, .vis-steps, .vis-controls, .vis-predict"));
          return {
            picture: pictures().indexOf(card),
            title: collapse(title?.textContent ?? ""),
            width: Math.round(card.clientWidth),
            words: collapse(title?.textContent ?? "").split(" ").filter(Boolean).length,
            lines: title ? Math.round(title.getBoundingClientRect().height / parseFloat(getComputedStyle(title).lineHeight)) : 0,
            tracks: Array.from(card.querySelectorAll<HTMLElement>(".vis-slider")).map((slider) => ({ in: slider.closest(".vis-steps") ? "steps" : "controls", width: Math.round(slider.getBoundingClientRect().width) })),
            spills: card.scrollWidth > card.clientWidth + 1 || rows.some((row) => [row, ...Array.from(row.querySelectorAll<HTMLElement>("*"))].some((each) => each.getBoundingClientRect().right > box.right + 0.5)),
          };
        }),
      };
    }
    case "visuals": {
      const shown = pictures().map((each) => {
        const box = each.getBoundingClientRect();
        return {
          title: collapse(each.querySelector(".vis-title")?.textContent ?? ""),
          picture: each.dataset.picture ?? null,
          made: named(each),
          covered: ["vis-title", "vis-controls", "vis-predict"].filter((name) => {
            const box = each.querySelector(`.${name}`)?.getBoundingClientRect();
            return box && document.elementFromPoint(box.left + 4, box.top + 4)?.closest(".vis-body") !== null && document.elementFromPoint(box.left + 4, box.top + 4) !== null;
          }),
          typed: each.querySelector<HTMLInputElement>(".vis-field")?.value ?? null,
          beside: each.closest(".side-visual") !== null,
          waiting: each.classList.contains("waiting"),
          hidden: !each.checkVisibility({ visibilityProperty: true, opacityProperty: true }),
          failed: each.dataset.failed ?? null,
          step: collapse(each.querySelector(".vis-count")?.textContent ?? ""),
          asked: each.querySelector(".vis-predict") !== null,
          said: collapse(each.querySelector(".vis-said")?.textContent ?? "") || null,
          top: Math.round(box.top),
          height: Math.round(box.height),
          wider: each.scrollWidth > each.clientWidth + 1,
          text: collapse(each.querySelector<HTMLElement>(".vis-body")?.innerText ?? ""),
          words: collapse(each.innerText).slice(0, 300),
        };
      });
      const strays: string[] = [];
      for (let x = 5; x < window.innerWidth; x += 45)
        for (let y = 5; y < window.innerHeight; y += 45) {
          const at = document.elementFromPoint(x, y);
          const box = at?.closest('[data-role="visual"]')?.getBoundingClientRect();
          if (box && (x < box.left - 1 || x > box.right + 1 || y < box.top - 1 || y > box.bottom + 1)) strays.push(`${x},${y} ${describe(at)}`);
        }
      return { ok: true, visuals: shown, strays, broke: (window as unknown as { __broke?: unknown }).__broke ?? null, frames: document.querySelectorAll("iframe").length, running: (await import("./visual/engine")).workers(), memory: await (await core()).visualMemory(), channel: typeof (window as unknown as { webkit?: { messageHandlers?: { ipc?: unknown } } }).webkit?.messageHandlers?.ipc };
    }
    case "maths": {
      const line = Array.from(document.querySelectorAll<HTMLElement>(".line.lesson")).find(visible) ?? null;
      const field = line?.querySelector<HTMLElement & { getValue: (format: string) => string }>("math-field") ?? null;
      const said = Array.from(document.querySelectorAll<HTMLElement>(".session.in-front .you")).pop() ?? null;
      return {
        ok: line !== null,
        way: document.documentElement.dataset.maths ?? null,
        focused: describe(document.activeElement),
        field_focused: field !== null && document.activeElement === field,
        field_sink: field?.shadowRoot?.querySelector("[part=keyboard-sink]")?.tagName ?? null,
        window_focused: document.hasFocus(),
        field_load_ms: performance.getEntriesByName("maths-field-load")[0]?.duration ?? null,
        look: document.documentElement.dataset.field ?? null,
        line: boxOf(line?.querySelector("[data-drive=answer], [data-drive=composer]") ?? null)?.value() ?? null,
        drawn: Array.from(line?.querySelectorAll<HTMLElement>(".field .line-maths") ?? []).map((each) => each.dataset.src ?? ""),
        above: line?.querySelector(".maths-echo") != null,
        as_typed: line?.querySelector("[data-role=maths-as-typed]") != null,
        as_typed_offer: line?.querySelector("[data-drive=as-typed]") != null,
        field: field ? field.getValue("latex") : null,
        words: Array.from(line?.querySelectorAll(".maths-word:not(.found) kbd") ?? []).map((each) => each.textContent),
        finding: line?.querySelector(".maths-find") != null,
        find_focused: line?.querySelector(".maths-find") === document.activeElement && document.activeElement !== null,
        found: Array.from(line?.querySelectorAll(".maths-word.found") ?? []).map((each) => each.querySelector("kbd")?.textContent ?? each.querySelector("annotation")?.textContent ?? each.textContent),
        last_said: said?.textContent ?? null,
        last_said_drawn: (said?.querySelectorAll("math").length ?? 0) > 0,
      };
    }
    case "perf": {
      const measured = await measureInput();
      return "error" in measured ? { ok: false, error: measured.error } : { ok: true, ...measured, startup_ms: perfResult.startup_ms };
    }
    case "scheme": {
      const scheme = String(op.scheme ?? op.value ?? "");
      if (scheme === "system") delete document.documentElement.dataset.scheme;
      else if (scheme === "dark" || scheme === "light") document.documentElement.dataset.scheme = scheme;
      else return { ok: false, error: "scheme is dark, light or system" };
      await nextPaint();
      return { ok: true };
    }
    case "prefer":
      if (!shared.probe?.prefer((op.change ?? {}) as Record<string, unknown>)) return { ok: false, error: "the window takes no preferences here" };
      await nextPaint();
      return { ok: true };
    case "ready":
      return { ok: true, ready: shared.readyAt !== null, startup_ms: perfResult.startup_ms };
    case "errors":
      return { ok: true, errors: [...(window.__mgErrors ?? [])] };
    case "session": {
      const found = shared.probe?.session() ?? null;
      if (!found) return { ok: false, error: "no session is in front" };
      const files = Array.from(document.querySelectorAll(".session.in-front .attached .file")).map((file) => collapse((file as HTMLElement).innerText).replace(/\s*×$/, ""));
      const stepHeads = Array.from(document.querySelectorAll<HTMLElement>(".session.in-front .step-head"));
      const headText = (head: HTMLElement) => collapse(head.textContent ?? "").replace(/^\d+\s*/, "");
      const heads = stepHeads.filter(headDrawn).map(headText);
      const spokenHeads = stepHeads.filter(drawnNow).map(headText);
      const count = document.querySelector<HTMLElement>(".session.in-front .top-edge .top-count");
      const markSaid = document.querySelector<HTMLElement>('.session.in-front [data-role="mark-said"]')?.textContent ?? null;
      const passDays = Array.from(document.querySelectorAll<HTMLElement>('.session.in-front [data-role="pass-days"]')).map((days) => ({ day: Number(days.dataset.day), arriving: days.querySelector(".arriving") !== null, hung: !days.classList.contains("inline"), left: Math.round(days.getBoundingClientRect().left) }));
      return { ok: true, ...(found as object), files, heads, spoken_heads: spokenHeads, top_count: count ? collapse(count.textContent ?? "") : null, focus: focusName(), key_window: document.hasFocus(), document: pdfInView(), mark_said: markSaid, pass_days: passDays };
    }
    case "smooth": {
      const ms = Number(op.ms ?? 5000);
      const by = Number(op.scroll_by ?? 0);
      const every = Number(op.type_every ?? 0);
      let nudge = Number(op.nudge ?? 0);
      const surface = document.querySelector<HTMLElement>(".session.in-front .surface");
      const line = composer();
      const started = performance.now();
      let last = started;
      let typed = 0;
      let nextType = started + every;
      let direction = 1;
      const gaps: number[] = [];
      const work: number[] = [];
      const shifts: { by: number; at: number; changed: string[] }[] = [];
      type Painted = { block: HTMLElement; top: number; heights: Map<Element, number> };
      let painted: Painted | null = null;
      const standing = (): Painted | null => {
        const box = surface!.getBoundingClientRect();
        const block = Array.from(surface!.querySelectorAll<HTMLElement>(".prose > p")).find((each) => each.getBoundingClientRect().top > box.top + 80);
        return block ? { block, top: block.getBoundingClientRect().top, heights: new Map(Array.from(surface!.querySelectorAll("[data-role='visual'], .diagram, .foot"), (each) => [each, each.getBoundingClientRect().height])) } : null;
      };
      let went = 0;
      const beforePaint = new ResizeObserver(() => {
        if (!surface || by <= 0) return;
        if (painted?.block.isConnected) {
          const off = painted.block.getBoundingClientRect().top - (painted.top - went);
          if (Math.abs(off) > 1)
            shifts.push({
              by: Math.round(off * 10) / 10,
              at: Math.round(surface.scrollTop),
              changed: Array.from(painted.heights).flatMap(([each, tall]) => {
                const next = each.getBoundingClientRect().height;
                return Math.abs(next - tall) > 1 ? [`${describe(each)} ${Math.round(tall)} to ${Math.round(next)}`] : [];
              }),
            });
        }
        went = 0;
        painted = standing();
      });
      const stirred = document.createElement("div");
      stirred.style.cssText = "position:fixed;left:0;top:0;width:1px;height:1px;visibility:hidden;pointer-events:none";
      document.body.append(stirred);
      beforePaint.observe(stirred);
      await new Promise<void>((done) => {
        const tick = (now: number) => {
          gaps.push(now - last);
          last = now;
          void afterTasks().then((end) => work.push(end - now));
          if (surface && by > 0) {
            if (surface.scrollTop + surface.clientHeight >= surface.scrollHeight - 2) direction = -1;
            if (surface.scrollTop <= 0) direction = 1;
            const before = surface.scrollTop;
            surface.scrollTop += by * direction;
            went += surface.scrollTop - before;
            if (nudge !== 0 && now - started > ms / 2) {
              surface.scrollTop += nudge;
              nudge = 0;
            }
            stirred.style.width = stirred.style.width === "1px" ? "2px" : "1px";
          }
          if (line && every > 0 && now >= nextType) {
            insert(line, "a");
            typed += 1;
            nextType = now + every;
          }
          if (now - started < ms) requestAnimationFrame(tick);
          else done();
        };
        requestAnimationFrame(tick);
      });
      beforePaint.disconnect();
      stirred.remove();
      const sorted = [...gaps].sort((a, b) => a - b);
      return {
        ok: true,
        frames: gaps.length,
        longestGapMs: Math.round(sorted[sorted.length - 1] ?? 0),
        medianGapMs: Math.round(sorted[Math.floor(sorted.length / 2)] ?? 0),
        over50: gaps.filter((gap) => gap > 50).length,
        over100: gaps.filter((gap) => gap > 100).length,
        typed,
        shifts,
        gaps: gaps.map((gap) => Math.round(gap * 10) / 10),
        work: work.map((ms) => Math.round(ms * 10) / 10),
        startedAt: Math.round(started),
        pdf: pdfInView(),
      };
    }
    case "watch": {
      const ms = Number(op.ms ?? 5000);
      const shown: { text: string; ms: number }[] = [];
      const started = performance.now();
      let current: string | null = null;
      let since = started;
      await new Promise<void>((done) => {
        const tick = (now: number) => {
          const parked = document.querySelector<HTMLElement>(".session.in-front .foot .parked");
          const text = parked ? `${parked.classList.contains("spent") ? "(spent) " : ""}${collapse(parked.innerText)}` : null;
          if (text !== current) {
            if (current !== null) shown.push({ text: current, ms: Math.round(now - since) });
            current = text;
            since = now;
          }
          if (now - started < ms) requestAnimationFrame(tick);
          else {
            if (current !== null) shown.push({ text: current, ms: Math.round(now - since) });
            done();
          }
        };
        requestAnimationFrame(tick);
      });
      return { ok: true, parked: shown };
    }
    case "still": {
      if (op.send) press("Enter", { alt: Boolean(op.alt) });
      const ms = Number(op.ms ?? 5000);
      const started = performance.now();
      const ended = turnsEnded;
      const begun = stepsBegun;
      const marks = marksSeen;
      let markedAt: number | null = null;
      const at = (now: number) => Math.round(now - started);
      const replyTop = () => {
        const replies = document.querySelectorAll<HTMLElement>(".session.in-front .now > article.turn .tutor");
        const last = replies[replies.length - 1];
        return last ? Math.round(last.getBoundingClientRect().top * 10) / 10 : null;
      };
      const drawn = () => Array.from(document.querySelectorAll<HTMLElement>(".session.in-front .step-head")).filter(headDrawn).length;
      let endedAt: number | null = null;
      let stepAt: number | null = null;
      let headAt: number | null = null;
      const headsBefore = drawn();
      let lastTop: number | null = null;
      let topAtStep: { before: number | null; after: number | null } = { before: null, after: null };
      const moves: { at: number; from: number | null; to: number | null }[] = [];
      let frames = 0;
      let scrolledPast: boolean | null = null;
      await new Promise<void>((done) => {
        const tick = (now: number) => {
          if (endedAt === null && turnsEnded > ended) endedAt = at(now);
          if (op.past && scrolledPast === null && endedAt !== null && at(now) > endedAt && replyTop() === lastTop) {
            const surface = document.querySelector<HTMLElement>(".session.in-front .surface");
            const reply = replyTop();
            scrolledPast = false;
            if (surface && reply !== null) {
              surface.scrollTop += reply - surface.getBoundingClientRect().top + 40;
              lastTop = replyTop();
              scrolledPast = lastTop !== null && lastTop < surface.getBoundingClientRect().top && stepsBegun === begun;
            }
          }
          const top = replyTop();
          if (stepAt === null && stepsBegun > begun) {
            stepAt = at(now);
            topAtStep = { before: lastTop, after: top };
          }
          if (headAt === null && drawn() !== headsBefore) headAt = at(now);
          if (markedAt === null && marksSeen > marks) markedAt = at(now);
          if (endedAt !== null) {
            frames += 1;
            if (lastTop !== null && top !== lastTop) moves.push({ at: at(now), from: lastTop, to: top });
          }
          lastTop = top;
          if (now - started < ms) requestAnimationFrame(tick);
          else done();
        };
        requestAnimationFrame(tick);
      });
      const surface = document.querySelector<HTMLElement>(".session.in-front .surface");
      return {
        ok: true,
        ended_at: endedAt,
        step_at: stepAt,
        marked_at: markedAt,
        head_at: headAt,
        heads_before: headsBefore,
        heads_after: drawn(),
        reply_top_at_step: topAtStep,
        frames_after_end: frames,
        moves_after_end: moves,
        scrollable: surface ? surface.scrollHeight > surface.clientHeight : null,
        scrolled_past: scrolledPast,
      };
    }
    case "drift": {
      if (op.send) press("Enter", { alt: Boolean(op.alt) });
      const ms = Number(op.ms ?? 8000);
      const upAt = op.up_at === undefined ? null : Number(op.up_at);
      const upBy = Number(op.up_by ?? 300);
      const surface = document.querySelector<HTMLElement>(".session.in-front .surface");
      if (!surface) return { ok: false, error: "no lesson in front" };
      const started = performance.now();
      const at = (now: number) => Math.round(now - started);
      const pick = (): HTMLElement | null => {
        const box = surface.getBoundingClientRect();
        const column = surface.querySelector<HTMLElement>(".column")?.getBoundingClientRect();
        const x = column ? column.left + column.width / 2 : box.left + box.width / 2;
        for (const y of [0.35, 0.5, 0.25, 0.65]) {
          const hit = document.elementFromPoint(x, box.top + box.height * y);
          const block = hit?.closest<HTMLElement>(".prose > *, .you, .record, .working, .step-head, article.turn > *");
          if (block && surface.contains(block) && !block.closest(".foot")) return block;
        }
        return null;
      };
      const blocks = (turn: Element) => Array.from(turn.children).flatMap((child) => (child.classList.contains("tutor") ? Array.from(child.querySelector(".prose")?.children ?? []) : [child]));
      const pathOf = (el: HTMLElement | null) => {
        const turn = el?.closest("article.turn");
        return turn && el ? { ms: turn.getAttribute("data-ms"), at: blocks(turn).indexOf(el) } : null;
      };
      const byPath = (path: { ms: string | null; at: number } | null) => {
        const turn = path ? surface.querySelector(`article.turn[data-ms="${path.ms}"]`) : null;
        const found = turn && path && path.at >= 0 ? blocks(turn)[path.at] : null;
        return found instanceof HTMLElement ? found : null;
      };
      let anchor = pick();
      let path = pathOf(anchor);
      let lastTop = anchor ? anchor.getBoundingClientRect().top : null;
      let scrolledUp = false;
      const moves: { at: number; by: number; from_foot: number; working: string | null; replaced?: boolean }[] = [];
      const words = (el: HTMLElement | null) => (el ? collapse(el.innerText ?? "").slice(0, 50) : null);
      const anchors: { at: number; words: string | null }[] = [{ at: 0, words: words(anchor) }];
      await new Promise<void>((done) => {
        const tick = (now: number) => {
          if (upAt !== null && !scrolledUp && now - started >= upAt) {
            scrolledUp = true;
            surface.scrollTop -= upBy;
            requestAnimationFrame(() => {
              anchor = pick();
              path = pathOf(anchor);
              lastTop = anchor ? anchor.getBoundingClientRect().top : null;
              anchors.push({ at: at(performance.now()), words: words(anchor) });
              requestAnimationFrame(tick);
            });
            return;
          }
          const working = document.querySelector<HTMLElement>(".session.in-front .working");
          const fromFoot = Math.round(surface.scrollHeight - surface.clientHeight - surface.scrollTop);
          if (anchor && !anchor.isConnected) {
            const again = byPath(path);
            const by = again && lastTop !== null ? Math.round(again.getBoundingClientRect().top - lastTop) : 0;
            if (!again || by !== 0) moves.push({ at: at(now), by, from_foot: fromFoot, working: working ? collapse(working.innerText) || "(cursor)" : null, replaced: true });
            anchor = again ?? pick();
            path = pathOf(anchor);
            lastTop = anchor ? anchor.getBoundingClientRect().top : null;
            if (!again) anchors.push({ at: at(now), words: words(anchor) });
          } else if (anchor && lastTop !== null) {
            const top = anchor.getBoundingClientRect().top;
            if (Math.abs(top - lastTop) > 0.5) moves.push({ at: at(now), by: Math.round(top - lastTop), from_foot: fromFoot, working: working ? collapse(working.innerText) || "(cursor)" : null });
            lastTop = top;
          }
          if (now - started < ms) requestAnimationFrame(tick);
          else done();
        };
        requestAnimationFrame(tick);
      });
      return {
        ok: true,
        moves,
        anchors,
        events: heard.filter((each) => each.at >= started).map((each) => ({ type: each.type, at: Math.round(each.at - started), ...(each.doing !== undefined ? { doing: each.doing } : {}) })),
      };
    }
    case "blocks": {
      if (op.send) press("Enter", { alt: Boolean(op.alt) });
      const ms = Number(op.ms ?? 6000);
      const surface = document.querySelector<HTMLElement>(".session.in-front .surface");
      if (!surface) return { ok: false, error: "no lesson in front" };
      const started = performance.now();
      const caretOnly = (block: Element) => block.tagName === "P" && block.textContent === "" && block.querySelector(".cursor") !== null;
      let frames = 0;
      let checks = 0;
      let remade = 0;
      let moved = 0;
      let picked: string | null = null;
      let before: { node: Element; top: number; height: number }[] = [];
      await new Promise<void>((done) => {
        const tick = (now: number) => {
          const prose = Array.from(surface.querySelectorAll<HTMLElement>("article.turn .tutor .prose")).pop();
          if (prose?.querySelector(".cursor")) {
            frames += 1;
            const top = prose.getBoundingClientRect().top;
            const closed = Array.from(prose.children)
              .filter((block) => !caretOnly(block))
              .slice(0, -1)
              .map((node) => {
                const box = node.getBoundingClientRect();
                return { node, top: box.top - top, height: box.height };
              });
            closed.forEach((block, at) => {
              const was = before[at];
              if (!was) return;
              checks += 1;
              if (was.node !== block.node) remade += 1;
              moved = Math.max(moved, Math.abs(block.top - was.top), Math.abs(block.height - was.height));
            });
            before = closed;
            const words = closed[0]?.node.firstChild;
            if (op.select && picked === null && closed.length >= 2 && words?.nodeType === Node.TEXT_NODE && (words.textContent ?? "").length > 20) {
              const range = document.createRange();
              range.setStart(words, 2);
              range.setEnd(words, 18);
              const selection = window.getSelection()!;
              selection.removeAllRanges();
              selection.addRange(range);
              picked = selection.toString();
            }
          }
          if (now - started < ms) requestAnimationFrame(tick);
          else done();
        };
        requestAnimationFrame(tick);
      });
      return {
        ok: true,
        frames_while_writing: frames,
        closed_block_checks: checks,
        closed_blocks_remade: remade,
        largest_move_px: Number(moved.toFixed(2)),
        selected: picked,
        still_selected: window.getSelection()?.toString() ?? "",
      };
    }
    case "select": {
      const selection = window.getSelection()!;
      const read = () => {
        const text = collapse(selection.toString());
        const holds = op.holds === undefined ? undefined : String(op.holds).split("|").map((words) => text.includes(words));
        return { selected: text.slice(0, 80), chars: text.length, holds };
      };
      if (op.read) return { ok: true, ...read(), focused: describe(document.activeElement) };
      if (op.clear) {
        const started = performance.now();
        selection.removeAllRanges();
        return { ok: true, paint_ms: Math.round((await nextPaint()) - started) };
      }
      const blocks = Array.from(document.querySelectorAll<HTMLElement>(".session.in-front .prose > *, .session.in-front .prose li"));
      const holding = (words: string) => blocks.find((block) => collapse(block.textContent ?? "").includes(words)) ?? null;
      const first = holding(String(op.from ?? ""));
      const last = op.to === undefined ? first : holding(String(op.to));
      if (!first || !last) return { ok: false, error: `no passage holds ${JSON.stringify(first ? op.to : op.from)}` };
      if (!op.in_place) first.scrollIntoView({ block: "center" });
      const range = document.createRange();
      range.setStartBefore(first.firstChild ?? first);
      range.setEndAfter(last.lastChild ?? last);
      (document.activeElement as HTMLElement | null)?.blur();
      selection.removeAllRanges();
      await nextPaint();
      const started = performance.now();
      selection.addRange(range);
      const painted = await nextPaint();
      return { ok: true, ...read(), paint_ms: Math.round(painted - started) };
    }
    case "caret": {
      const line = boxOf(composer());
      if (!line) return { ok: false, error: "no lesson line in front" };
      if (op.at !== undefined) line.select(Number(op.at));
      return { ok: true, at: line.from(), length: line.value().length, text: line.value(), focused: line.focused() };
    }
    case "steady": {
      const text = Array.from(String(op.text ?? ""));
      const back = Number(op.back ?? 0);
      const every = Number(op.every ?? 40);
      const surface = document.querySelector<HTMLElement>(".session.in-front .surface");
      const line = composer();
      const lineBox = boxOf(line);
      if (!surface || !line || !lineBox) return { ok: false, error: "no lesson line in front" };
      lineBox.focus();
      lineBox.select(lineBox.value().length);
      const keys: string[] = [...text, ...Array<string>(back).fill("\b")];
      const place = () => Math.round(line.getBoundingClientRect().bottom - surface.getBoundingClientRect().bottom);
      const parked = () => document.querySelector(".session.in-front .foot .parked") !== null;
      const raised = () => document.querySelector(".session.in-front .foot.raised") !== null;
      const places: number[] = [];
      let parkedFlips = 0;
      let raisedFlips = 0;
      let wasParked = parked();
      let wasRaised = raised();
      let next = performance.now();
      await new Promise<void>((done) => {
        const tick = (now: number) => {
          places.push(place());
          if (parked() !== wasParked) (parkedFlips += 1), (wasParked = !wasParked);
          if (raised() !== wasRaised) (raisedFlips += 1), (wasRaised = !wasRaised);
          if (keys.length > 0 && now >= next) {
            const key = keys.shift()!;
            if (key === "\b") document.execCommand("delete");
            else insert(line, key);
            next = now + every;
          }
          if (keys.length > 0 || performance.now() - next < 300) requestAnimationFrame(tick);
          else done();
        };
        requestAnimationFrame(tick);
      });
      const moves = places.slice(1).map((at, i) => Math.abs(at - places[i]));
      return {
        ok: true,
        frames: places.length,
        moved: moves.filter((move) => move > 1).length,
        largestMove: Math.max(0, ...moves),
        lowest: Math.max(...places),
        highest: Math.min(...places),
        parkedFlips,
        raisedFlips,
        rows: Math.round(line.getBoundingClientRect().height),
        from_foot: Math.round(surface.scrollHeight - surface.clientHeight - surface.scrollTop),
      };
    }
    case "document": {
      const pdf = pdfInView();
      return pdf ? { ok: true, ...pdf, focus: focusName() } : { ok: false, error: "no PDF is in view" };
    }
    case "attach": {
      const paths = Array.isArray(op.paths) ? op.paths.map(String) : op.path ? [String(op.path)] : [];
      if (paths.length === 0) return { ok: false, error: "name a path or paths" };
      if (!shared.probe?.attach(paths)) return { ok: false, error: "no session is in front" };
      for (let i = 0; i < 50 && document.querySelectorAll(".session.in-front .attached .file").length === 0; i++) await sleep(100);
      await nextPaint();
      return { ok: true };
    }
    case "scroll": {
      if (typeof op.picture === "number") {
        pictures()[op.picture]?.scrollIntoView({ block: "center" });
        await nextPaint();
        return { ok: pictures()[op.picture] !== undefined };
      }
      if (op.target !== undefined) {
        const element = find(String(op.target), op.by === "drive");
        if (!element) return { ok: false, error: `nothing visible is named ${JSON.stringify(op.target)}` };
        element.scrollIntoView({ block: "start" });
      } else {
        const view = Array.from(document.querySelectorAll<HTMLElement>(".session.in-front .surface, .views > .view")).find(visible);
        if (!view) return { ok: false, error: "no view is in front" };
        if (op.to === "top") view.scrollTop = 0;
        else if (op.to === "bottom") view.scrollTop = view.scrollHeight;
        else view.scrollTop += Number(op.by ?? 0);
        await nextPaint();
        return { ok: true, from_foot: Math.round(view.scrollHeight - view.clientHeight - view.scrollTop) };
      }
      await nextPaint();
      return { ok: true };
    }
    case "menu":
      try {
        return {
          ok: true,
          menu: await invoke<unknown>("harness_menu"),
          replaced: await invoke<number>("harness_menu_replaced"),
          native: await invoke<unknown>("harness_menu_native"),
        };
      } catch (error) {
        return { ok: false, error: String(error) };
      }
    case "frame": {
      const num = (value: unknown) => (typeof value === "number" ? value : undefined);
      try {
        const onTop = typeof op.on_top === "boolean" ? op.on_top : undefined;
        const frame = await invoke<unknown>("harness_frame", { width: num(op.width), height: num(op.height), x: num(op.x), y: num(op.y), onTop });
        await sleep(300);
        return { ok: true, frame, inner: { width: window.innerWidth, height: window.innerHeight } };
      } catch (error) {
        return { ok: false, error: String(error) };
      }
    }
    case "menu_click": {
      const path = Array.isArray(op.path) ? op.path.map(String) : [];
      try {
        const id = await invoke<string>("harness_menu_click", { path });
        await nextPaint();
        return { ok: true, id };
      } catch (error) {
        return { ok: false, error: String(error) };
      }
    }
    case "ipc":
      return { ok: true, now: performance.timeOrigin + performance.now(), calls: takeIpcLog() };
    case "boot_watch":
      booting = watchBoot(op);
      return { ok: true };
    case "boot_take":
      return booting ? { ok: true, ...(await booting), started_ms: config?.started_ms ?? null } : { ok: false, error: "no boot_watch was asked for" };
    case "transition":
      return transition(op);
    default:
      return { ok: false, error: `no such op: ${op.op}` };
  }
}

function describe(element: Element | null): string | null {
  if (!element) return null;
  const drive = element.getAttribute("data-drive");
  const text = collapse((element as HTMLElement).innerText ?? "").slice(0, 60);
  const field = element instanceof HTMLTextAreaElement || element instanceof HTMLInputElement ? ` value=${JSON.stringify(element.value.slice(0, 60))}` : "";
  return `${element.tagName.toLowerCase()}${drive ? `[data-drive=${drive}]` : ""}${text ? ` "${text}"` : ""}${field}`;
}

async function driveLoop(): Promise<void> {
  let idle = 0;
  for (;;) {
    const op = await invoke<Op | null>("harness_next").catch(() => null);
    if (!op) {
      idle = Math.min(idle + 1, 20);
      await sleep(idle < 8 ? 10 : 40);
      continue;
    }
    idle = 0;
    if (op.op === "quit") {
      await invoke("harness_done", { id: op.id, result: { ok: true } }).catch(() => {});
      await invoke("harness_quit");
      return;
    }
    if (measuring) await measuring;
    let result: Result;
    try {
      result = await run(op);
    } catch (error) {
      result = { ok: false, error: String(error) };
    }
    await invoke("harness_done", { id: op.id, result }).catch(() => {});
  }
}

export function start(found: Config): void {
  config = found;
  void listen();
  if (found.drive) void driveLoop();
  if (found.perf) onReady(() => measureStartup(found));
}
