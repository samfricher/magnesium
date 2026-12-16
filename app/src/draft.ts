import { bareLine, withQuote, type Role } from "./lesson";
import { minuteOf } from "./marks";
import { fieldMaths } from "./maths";

export const CONFIDENCE = ["sure", "unsure", "guess"] as const;
export type Confidence = (typeof CONFIDENCE)[number];

export type Draft = {
  text: string;
  field: string | null;
  asTyped: boolean;
  quote: string | null;
  files: string[];
  confidence: Confidence | null;
};

export const NO_DRAFT: Draft = { text: "", field: null, asTyped: false, quote: null, files: [], confidence: null };

export type Sent = { role: Role; learner: string; ms: number; draft: Draft; marks: string[] };

const words = (value: unknown): string | null => (typeof value === "string" && value.trim() !== "" ? value : null);

export function readDraft(kept: unknown): Draft {
  if (typeof kept === "string") return { ...NO_DRAFT, text: kept };
  if (typeof kept !== "object" || kept === null) return NO_DRAFT;
  const raw = kept as Record<string, unknown>;
  return {
    text: typeof raw.text === "string" ? raw.text : "",
    field: words(raw.field),
    asTyped: raw.asTyped === true,
    quote: words(raw.quote),
    files: Array.isArray(raw.files) ? raw.files.filter((each): each is string => typeof each === "string") : [],
    confidence: CONFIDENCE.find((each) => each === raw.confidence) ?? null,
  };
}

export function readSent(kept: unknown): Sent | null {
  if (typeof kept !== "object" || kept === null) return null;
  const raw = kept as Record<string, unknown>;
  const role = (["rest", "line", "answer", "chat"] as const).find((each) => each === raw.role);
  const draft = readDraft(raw.draft);
  if (!role || typeof raw.learner !== "string" || typeof raw.ms !== "number" || !holdsWords(draft)) return null;
  return { role, learner: raw.learner, ms: raw.ms, draft, marks: Array.isArray(raw.marks) ? raw.marks.filter((each): each is string => typeof each === "string") : [] };
}

export function saysSomething(draft: Draft): boolean {
  return !bareLine(draft.text) || draft.field !== null || draft.files.length > 0;
}

export function holdsWords(draft: Draft): boolean {
  return saysSomething(draft) || draft.quote !== null;
}

export function sameDraft(a: Draft, b: Draft): boolean {
  return a === b || JSON.stringify(readDraft(a)) === JSON.stringify(readDraft(b));
}

export function onTheLine(draft: Draft): Draft {
  if (draft.field === null) return draft;
  const text = [draft.text.trimEnd(), `$${fieldMaths(draft.field).tex}$`].filter((each) => each !== "").join(" ");
  return { ...draft, text, field: null };
}

export function together(older: Draft, newer: Draft): Draft {
  if (!holdsWords(older)) return newer;
  if (!holdsWords(newer)) return older;
  const first = onTheLine(older);
  const aboutTwo = first.quote !== null && newer.quote !== null && first.quote !== newer.quote;
  const then = aboutTwo ? withQuote(newer.quote!, newer.text) : newer.text;
  return {
    text: [first.text.trimEnd(), then].filter((each) => !bareLine(each)).join(aboutTwo ? "\n\n" : "\n"),
    field: newer.field,
    asTyped: first.asTyped || newer.asTyped,
    quote: first.quote ?? newer.quote,
    files: [...first.files, ...newer.files.filter((each) => !first.files.includes(each))],
    confidence: newer.confidence ?? first.confidence,
  };
}

type Marked = { id: string; at: string; record?: boolean };

export function marksSoFar(marks: Marked[], ms: number): string[] {
  const since = minuteOf(ms);
  return marks.filter((mark) => mark.at >= since).map((mark) => mark.id);
}

export function markedSince(sent: Sent, marks: Marked[]): boolean {
  const since = minuteOf(sent.ms);
  return marks.some((mark) => mark.record === true && mark.at >= since && !sent.marks.includes(mark.id));
}

export function keptAmong(sent: Sent, turns: { learner: string; ms: number }[]): boolean {
  return turns.some((turn) => turn.ms >= sent.ms && turn.learner.trim() === sent.learner.trim());
}
