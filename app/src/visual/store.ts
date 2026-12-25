import { isVisual } from "../docs";
import { readJson, writeJson } from "../kept";
import type { Answer } from "./engine";
import { readAbout, weigh, type About, type Drawing, type Piece, type Value } from "./read";

type Values = Record<string, Value>;
export type Shown = About & { values: Values; step: number; said: string | null; drawing: Drawing | null; error: string | null };
export type News = { line: string; told: () => void };
type Kept = { values?: Values; step?: number; said?: string; height?: number; told?: string; starting?: boolean };

const STORE = "mg.visuals";
const KEPT_AT_MOST = 200;
const TOLD_BYTES_AT_MOST = 4000;
const LINE_AT_MOST = 300;
export const LEFT = "the window closed or stopped while it was first being drawn";

const engine = () => import("./engine");
let kept: Record<string, Kept> | null = null;
const keepings = () => (kept ??= readJson<Record<string, Kept>>(STORE) ?? {});

function hashOf(words: string): string {
  let hash = 0;
  for (let n = 0; n < words.length; n++) hash = (Math.imul(hash, 31) + words.charCodeAt(n)) | 0;
  return (hash >>> 0).toString(36);
}

export function titleIn(source: string): string {
  const found = /\btitle\s*:\s*(["'`])((?:\\.|(?!\1)[^\\\n])*)\1/.exec(source);
  return found ? found[2].replace(/\\(["'`\\])/g, "$1") : "";
}

const movedIn = ({ controls, values }: Shown) => controls.filter(({ key, value }) => (values[key] ?? value) !== value);
export const isMoved = (shown: Shown): boolean => shown.step > 0 || movedIn(shown).length > 0;

export class Visual {
  readonly key: string;
  readonly source: string;
  readonly place: string;
  private shown: Shown;
  private hearers = new Set<() => void>();
  private lookers = 0;
  private busy = false;
  private wanted = false;
  private touched = false;
  private told = "";

  constructor(key: string, source: string, place: string) {
    this.key = key;
    this.source = source;
    this.place = place;
    const { values = {}, step = 0, said = null, starting } = this.kept;
    this.shown = { title: titleIn(source), predict: "", controls: [], values, step, said, drawing: null, error: starting ? LEFT : null };
  }

  get kept(): Kept {
    return keepings()[this.key] ?? {};
  }

  private keep(change: Kept): void {
    const { [this.key]: was, ...rest } = keepings();
    kept = Object.fromEntries([...Object.entries(rest).slice(1 - KEPT_AT_MOST), [this.key, { ...was, ...change }]]);
    writeJson(STORE, kept);
  }

  get = (): Shown => this.shown;
  hear = (hearer: () => void): (() => void) => {
    this.hearers.add(hearer);
    return () => this.hearers.delete(hearer);
  };

  private set(change: Partial<Shown>): void {
    this.shown = { ...this.shown, ...change };
    this.hearers.forEach((hearer) => hearer());
  }

  look = (): (() => void) => {
    this.lookers += 1;
    if (this.wanted || (!this.shown.drawing && !this.shown.error)) void this.draw();
    return () => {
      this.lookers -= 1;
      if (this.lookers === 0) void engine().then(({ stop }) => this.lookers === 0 && stop(this.key));
    };
  };

  again = (): void => {
    this.set({ error: null });
    void this.draw();
  };

  private async draw(): Promise<void> {
    this.wanted = true;
    if (this.busy) return;
    this.busy = true;
    if (!this.shown.drawing) this.keep({ starting: true });
    const { ask } = await engine();
    while (this.wanted && this.lookers > 0) {
      this.wanted = false;
      const { values, step } = this.shown;
      const answer = await ask(this.key, this.source, { values, step }, () => this.lookers > 0).catch((problem): Answer => ({ error: String(problem) }));
      if (this.lookers === 0) this.wanted = true;
      else this.take(answer);
    }
    this.busy = false;
    if (this.kept.starting) requestAnimationFrame(() => window.setTimeout(() => this.keep({ starting: undefined })));
  }

  private take({ error, pieces, steps, step, values, ...about }: Answer): void {
    try {
      if (about.controls) {
        weigh(about);
        this.set(readAbout(about));
      }
      if (error !== undefined) throw error;
      weigh(pieces);
      const now = this.wanted ? this.shown : { values: {}, step: Number(step) };
      this.set({ drawing: { pieces: pieces as Piece[], steps: Number(steps) }, error: null, values: { ...(values as Values), ...now.values }, step: now.step });
    } catch (problem) {
      if (!this.shown.drawing && (this.shown.step > 0 || Object.keys(this.shown.values).length > 0)) this.putBack();
      else if (!this.wanted) this.set({ error: String(problem) });
    }
  }

  refuse = (error: string): void => this.set({ error, ...(isMoved(this.shown) ? {} : { drawing: null }) });

  private putBack(): void {
    this.set({ values: {}, step: 0 });
    this.keep({ values: {}, step: 0 });
    this.wanted = true;
  }

  reset = (): void => {
    this.putBack();
    void this.draw();
  };

  private move(change: Partial<Shown>): void {
    this.touched = true;
    this.set(change);
    const { values, step } = this.shown;
    this.keep({ values, step });
    void this.draw();
  }

  change = (key: string, value: Value): void => this.move({ values: { ...this.shown.values, [key]: value } });

  go = (wanted: number): void => {
    const step = Math.min(Math.max(0, wanted), (this.shown.drawing?.steps ?? 1) - 1);
    if (step !== this.shown.step) this.move({ step });
  };

  predict = (said: string): void => {
    this.touched = true;
    this.set({ said });
    this.keep({ said });
  };

  sized = (height: number): void => {
    if (Math.abs((this.kept.height ?? 0) - height) > 1) this.keep({ height });
  };

  news(): News | null {
    const { title, values, step, drawing, error, said } = this.shown;
    if (error === LEFT || (!error && !this.touched)) return null;
    const at = movedIn(this.shown).flatMap(({ key, kind }) => (kind === "button" ? [] : `${key} = ${values[key]}`));
    if (drawing && drawing.steps > 1 && step > 0) at.push(`step ${step + 1} of ${drawing.steps}`);
    const words = said ? [`predicted "${said}"`] : [];
    if (error) words.push(`could not be drawn${at.length > 0 ? ` at ${at.join(", ")}` : ""} (${error})`);
    else if (at.length > 0) words.push(`now at ${at.join(", ")}`);
    const line = `${title || "a visual"}: ${words.join("; ")}`
      .replace(/[\s\p{Cc}]+/gu, " ")
      .slice(0, LINE_AT_MOST)
      .replace(/\p{Cs}/gu, "");
    if (words.length === 0 || line === this.told || (error && line === this.kept.told)) return null;
    const told = () => {
      this.told = line;
      if (error) this.keep({ told: line });
    };
    return { line, told };
  }
}

const held = new Map<string, Visual>();

export function visualOf(source: string, place: string): Visual {
  const key = hashOf(`${place}\u0000${source}`);
  const found = held.get(key) ?? new Visual(key, source, place);
  held.set(key, found);
  return found;
}

export const pathOf = (visual: Visual, title: string): string => `visual:${encodeURIComponent(title.trim())}:${visual.key}`;
export const pictureAt = (path: string): Visual | null => (isVisual(path) ? (held.get(path.split(":")[2]) ?? null) : null);

export function visualNews(root: HTMLElement | null): News | null {
  const keys = new Set(Array.from(root?.querySelectorAll<HTMLElement>("[data-picture]") ?? [], (each) => each.dataset.picture ?? ""));
  const going = [...keys].flatMap((key) => held.get(key)?.news() ?? []);
  const line = () => going.map((each) => each.line).join(" | ");
  while (new TextEncoder().encode(line()).length > TOLD_BYTES_AT_MOST) going.pop();
  return going.length === 0 ? null : { line: line(), told: () => going.forEach((each) => each.told()) };
}
