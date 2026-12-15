import type { Mark, Struck } from "./types";

export const MARKS_SHOWN = 3;

export const answerOf = (mark: Mark): string => mark.id.slice(0, mark.id.indexOf(":"));

export type ItemMark = { mark: Mark; others: number };

export function marksOn(item: string, marks: Mark[]): ItemMark[] {
  const parts = new Map<string, number>();
  for (const mark of marks) if (mark.record) parts.set(answerOf(mark), (parts.get(answerOf(mark)) ?? 0) + 1);
  return marks
    .filter((mark) => mark.record && mark.id.slice(mark.id.indexOf(":") + 1) === item)
    .map((mark) => ({ mark, others: (parts.get(answerOf(mark)) ?? 1) - 1 }))
    .reverse();
}

export const withOthers = (others: number): string | null => (others === 0 ? null : `with ${others} other ${others === 1 ? "part" : "parts"} of the same answer`);

type Tell = (struck: Struck) => void;
const listeners = new Map<string, Set<Tell>>();

export function onStruck(folder: string, tell: Tell): () => void {
  const all = listeners.get(folder) ?? new Set();
  all.add(tell);
  listeners.set(folder, all);
  return () => void all.delete(tell);
}

export function tellStruck(folder: string, struck: Struck): void {
  listeners.get(folder)?.forEach((tell) => tell(struck));
}
