import { bareLine, withQuote, type Role } from "./lesson";
import { minuteOf } from "./marks";

export type Draft = {
  text: string;
  asTyped: boolean;
  quote: string | null;
  files: string[];
};

export type AnswerDraft = Draft & { task: string | null };

export const NO_DRAFT: Draft = { text: "", asTyped: false, quote: null, files: [] };
export const NO_ANSWER: AnswerDraft = { ...NO_DRAFT, task: null };

export type Sent = { role: Role; learner: string; ms: number; draft: Draft; marks: string[] };

export const holdsWords = (draft: Draft): boolean => !bareLine(draft.text) || draft.files.length > 0 || draft.quote !== null;

export function together(older: Draft, newer: Draft): Draft {
  if (!holdsWords(older)) return newer;
  if (!holdsWords(newer)) return older;
  const aboutTwo = older.quote !== null && newer.quote !== null && older.quote !== newer.quote;
  const then = aboutTwo ? withQuote(newer.quote ?? "", newer.text) : newer.text;
  return {
    text: [older.text.trimEnd(), then].filter((each) => !bareLine(each)).join(aboutTwo ? "\n\n" : "\n"),
    asTyped: older.asTyped || newer.asTyped,
    quote: older.quote ?? newer.quote,
    files: [...older.files, ...newer.files.filter((each) => !older.files.includes(each))],
  };
}

type Marked = { id: string; at: string };

export function marksSoFar(marks: Marked[], ms: number): string[] {
  const since = minuteOf(ms);
  return marks.filter((mark) => mark.at >= since).map((mark) => mark.id);
}

export function markedSince(sent: Sent, marks: Marked[]): boolean {
  const since = minuteOf(sent.ms);
  return marks.some((mark) => mark.at >= since && !sent.marks.includes(mark.id));
}

export const keptAmong = (sent: Sent, turns: { learner: string; ms: number }[]): boolean => turns.some((turn) => turn.ms >= sent.ms && turn.learner.trim() === sent.learner.trim());
