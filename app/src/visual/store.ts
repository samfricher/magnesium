import { renderInline } from "../render";
import { ask, stop } from "./engine";
import { pathFor, tellsNews } from "./known";
import { titleIn } from "./title";
import { asLine, blank, readAbout, readDrawing, type About, type Drawing, type Values } from "./shape";

export type Shown = {
  about: About | null;
  drawing: Drawing | null;
  error: string | null;
  stopped: boolean;
  values: Values;
  step: number;
  said: string | null;
  moved: boolean;
};

type Kept = { v?: Values; s?: number; p?: string; h?: number; at: number; running?: true; told?: true };

const STORE = "mg.visuals";
const KEPT_AT_MOST = 200;
const HELD_AT_MOST = 60;
const TOLD_BYTES_AT_MOST = 4000;

let kept: Record<string, Kept> | null = null;

function keepings(): Record<string, Kept> {
  if (kept) return kept;
  try {
    const raw = JSON.parse(window.localStorage.getItem(STORE) ?? "{}") as Record<string, Kept>;
    kept = raw && typeof raw === "object" ? raw : {};
  } catch {
    kept = {};
  }
  return kept;
}

function keep(key: string, change: Partial<Kept>): void {
  const all = keepings();
  all[key] = { ...all[key], ...change, at: Date.now() };
  const keys = Object.keys(all);
  if (keys.length > KEPT_AT_MOST) for (const old of keys.sort((a, b) => all[a].at - all[b].at).slice(0, keys.length - KEPT_AT_MOST)) delete all[old];
  try {
    window.localStorage.setItem(STORE, JSON.stringify(all));
  } catch {
  }
}

function hashOf(source: string): string {
  let a = 0xdeadbeef;
  let b = 0x41c6ce57;
  for (let n = 0; n < source.length; n++) {
    const c = source.charCodeAt(n);
    a = Math.imul(a ^ c, 2654435761);
    b = Math.imul(b ^ c, 1597334677);
  }
  a = Math.imul(a ^ (a >>> 16), 2246822507) ^ Math.imul(b ^ (b >>> 13), 3266489909);
  b = Math.imul(b ^ (b >>> 16), 2246822507) ^ Math.imul(a ^ (a >>> 13), 3266489909);
  return (b >>> 0).toString(36) + (a >>> 0).toString(36);
}

const keyOf = (source: string, place: string): string => hashOf(`${place}\u0000${source}`);

export class Visual {
  readonly key: string;
  private shown: Shown;
  private hearers = new Set<() => void>();
  private lookers = 0;
  private busy = false;
  private wanted = false;
  private told = "";
  private touched = false;
  private places = new Set<HTMLElement>();

  readonly source: string;
  readonly place: string;

  constructor(source: string, place: string) {
    this.source = source;
    this.place = place;
    this.key = keyOf(source, place);
    const was = keepings()[this.key];
    const stopped = was?.running === true;
    this.shown = { about: null, drawing: null, error: stopped ? "the window closed or stopped while it was first being drawn" : null, stopped, values: {}, step: was?.s ?? 0, said: was?.p ?? null, moved: false };
  }

  get = (): Shown => this.shown;
  hear = (hearer: () => void): (() => void) => {
    this.hearers.add(hearer);
    return () => this.hearers.delete(hearer);
  };
  get watched(): boolean {
    return this.hearers.size > 0;
  }

  private set(change: Partial<Shown>): void {
    this.shown = { ...this.shown, ...change };
    this.hearers.forEach((hearer) => hearer());
  }

  stand = (place: HTMLElement): (() => void) => {
    this.places.add(place);
    return () => this.places.delete(place);
  };
  within = (root: HTMLElement): boolean => [...this.places].some((place) => root.contains(place));

  look = (): (() => void) => {
    this.lookers += 1;
    if (this.wanted || (!this.shown.drawing && !this.shown.error)) void this.draw();
    return () => {
      this.lookers -= 1;
      if (this.lookers === 0) stop(this.key);
    };
  };

  again = (): void => {
    this.set({ error: null, stopped: false });
    void this.draw();
  };

  private async draw(): Promise<void> {
    this.wanted = true;
    if (this.busy || this.lookers === 0) return;
    this.busy = true;
    const first = this.shown.drawing === null;
    if (first) keep(this.key, { running: true });
    try {
      while (this.wanted) {
        this.wanted = false;
        const error = await this.drawOnce();
        if (error === null) continue;
        if (error === "stopped" && this.lookers === 0) {
          this.wanted = true;
          return;
        }
        stop(this.key);
        if (this.shown.drawing === null && this.isMoved()) this.putBack();
        else if (!this.wanted) this.set({ error });
      }
    } finally {
      this.busy = false;
      if (first) requestAnimationFrame(() => window.setTimeout(() => keep(this.key, { running: undefined })));
    }
  }

  private async drawOnce(): Promise<string | null> {
    try {
      if (!this.shown.about) {
        const first = await ask(this.key, this.source, { about: true });
        if ("error" in first) return String(first.error);
        const about = readAbout(first.about);
        const was = keepings()[this.key]?.v ?? {};
        const values: Values = {};
        for (const control of about.controls) values[control.key] = typeof was[control.key] === typeof control.value ? was[control.key] : control.value;
        this.shown = { ...this.shown, about, values };
      }
      const { values, step } = this.shown;
      const answer = await ask(this.key, this.source, { values, step });
      if ("error" in answer) return String(answer.error);
      const drawing = readDrawing(answer);
      if (blank(drawing)) return "it drew nothing";
      this.set({ drawing, error: null, ...(this.wanted ? {} : { step: drawing.step }), moved: this.isMoved() });
      return null;
    } catch (problem) {
      return String(problem);
    }
  }

  refuse = (error: string): void => {
    stop(this.key);
    this.set({ error, ...(this.shown.moved ? {} : { drawing: null }) });
  };

  private putBack(): void {
    const values = Object.fromEntries((this.shown.about?.controls ?? []).map((control) => [control.key, control.value]));
    this.set({ values, step: 0 });
    keep(this.key, { v: values, s: 0 });
    this.wanted = true;
  }

  private isMoved(): boolean {
    const { about, values, step } = this.shown;
    return step > 0 || (about?.controls ?? []).some((control) => values[control.key] !== control.value);
  }

  change = (key: string, value: number | string | boolean): void => {
    this.touched = true;
    const values = { ...this.shown.values, [key]: value };
    this.set({ values });
    keep(this.key, { v: values });
    void this.draw();
  };

  go = (step: number): void => {
    const last = Math.max(0, (this.shown.drawing?.steps ?? 0) - 1);
    const next = Math.min(last, Math.max(0, step));
    if (next === this.shown.step) return;
    this.touched = true;
    this.set({ step: next });
    keep(this.key, { s: next });
    void this.draw();
  };

  predict = (said: string): void => {
    this.touched = true;
    this.set({ said });
    keep(this.key, { p: said });
  };

  reset = (): void => {
    this.putBack();
    void this.draw();
  };

  height = (): number | undefined => keepings()[this.key]?.h;
  sized = (height: number): void => {
    if (Math.abs((this.height() ?? 0) - height) > 1) keep(this.key, { h: Math.round(height * 64) / 64 });
  };

  news = (): Told | null => {
    const { about, error, stopped, said, values, step, drawing, moved } = this.shown;
    if (stopped || (error ? keepings()[this.key]?.told : !this.touched)) return null;
    const name = about?.title || titleIn(this.source) || "a visual";
    const words: string[] = [];
    const at = (about?.controls ?? []).filter((control) => control.kind !== "button" && values[control.key] !== control.value).map((control) => `${control.key} = ${values[control.key]}`);
    if (drawing && drawing.steps > 1 && step > 0) at.push(`step ${step + 1} of ${drawing.steps}`);
    if (said) words.push(`predicted "${said}"`);
    if (error) words.push(`could not be drawn${at.length > 0 ? ` at ${at.join(", ")}` : ""} (${error})`);
    else if (moved && at.length > 0) words.push(`now at ${at.join(", ")}`);
    const line = words.length > 0 ? `${name}: ${words.join("; ")}` : "";
    if (line === "" || line === this.told) return null;
    return {
      line: asLine(line),
      told: () => {
        this.told = line;
        if (error) keep(this.key, { told: true });
      },
    };
  };
}

type Told = { line: string; told: () => void };

const held = new Map<string, Visual>();

export function visualOf(source: string, place: string): Visual {
  const key = keyOf(source, place);
  let found = held.get(key);
  if (!found) {
    found = new Visual(source, place);
    if (held.size >= HELD_AT_MOST) for (const [old, each] of held) {
      if (each.watched) continue;
      held.delete(old);
      if (held.size < HELD_AT_MOST) break;
    }
  } else held.delete(key);
  held.set(key, found);
  return found;
}

function read(words: string): string {
  const holder = document.createElement("template");
  holder.innerHTML = renderInline(words);
  return (holder.content.textContent ?? "").replace(/\s+/g, " ").trim();
}

export const pathOf = (visual: Visual): string => pathFor(visual.key, { source: visual.source, place: visual.place, title: () => read(visual.get().about?.title || titleIn(visual.source)) });

const JOIN = " | ";
const bytesOf = (words: string): number => new TextEncoder().encode(words).length;

tellsNews((root) => {
  const going: Told[] = [];
  let room = TOLD_BYTES_AT_MOST + bytesOf(JOIN);
  for (const each of held.values()) {
    const news = each.within(root) ? each.news() : null;
    const size = news ? bytesOf(news.line) + bytesOf(JOIN) : 0;
    if (!news || size > room) continue;
    going.push(news);
    room -= size;
  }
  if (going.length === 0) return null;
  return { line: going.map((each) => each.line).join(JOIN), told: () => going.forEach((each) => each.told()) };
});

