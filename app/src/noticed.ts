import type { LineStruck, NoticedBeside, NoticedLine, StandingWish } from "./types";

export const NOTICED_SHOWN = 5;

export const noticedKey = (line: NoticedLine): string => (line.line !== undefined ? `n${line.line}` : `x${line.turn}:${line.item}`);

export function noticedLabel(line: NoticedLine): string {
  if (line.saw === "explained") return "Explained";
  if (line.saw === "gap") return "Missing";
  return line.in_an_answer ? "Right, inside a larger answer" : "Right";
}

const AFTER: Record<string, string> = { right: "next answer right", broke: "next answer not right", again: "explained again since" };

const CREDIT: Record<string, string> = {
  pass: "counted as a pass",
  once: "already passed that day",
  soon: "too soon after it was shown",
  helped: "with help",
  open: "notes open",
  unsaid: "not said if from memory",
  guess: "a guess",
  supplied: "the task gave a step",
};

export const noticedAfter = (line: NoticedLine): string | null => (line.saw === "explained" ? AFTER[line.after ?? ""] : CREDIT[line.credit ?? ""]) ?? null;

export const strikeOf = (line: NoticedLine, struck: boolean): LineStruck =>
  line.line !== undefined ? { line: line.line, struck } : { turn: line.turn, item: line.item, struck };

export const besideName = (item: NoticedBeside): string => {
  if (item.title) return item.title;
  const words = item.id.replace(/[-_.]+/g, " ").trim();
  return words.charAt(0).toUpperCase() + words.slice(1);
};

export type WishRow = StandingWish & { gone: boolean };

export function wishGroups(kept: StandingWish[], gone: StandingWish[]): { head: string; every: boolean; rows: WishRow[] }[] {
  const ids = new Set(kept.map((wish) => wish.id));
  const all = [...kept.map((wish) => ({ ...wish, gone: false })), ...gone.filter((wish) => !ids.has(wish.id)).map((wish) => ({ ...wish, gone: true }))];
  const newest = (a: WishRow, b: WishRow) => b.at_ms - a.at_ms || (a.id < b.id ? 1 : -1);
  return [
    { head: "In every space", every: true, rows: all.filter((wish) => wish.every_course).sort(newest) },
    { head: "In this space", every: false, rows: all.filter((wish) => !wish.every_course).sort(newest) },
  ].filter((group) => group.rows.length > 0);
}
