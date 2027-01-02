import type { Mark } from "./types";
import { isoDay } from "./words";

export const minuteOf = (ms: number) => `${isoDay(new Date(ms))} ${new Date(ms).toTimeString().slice(0, 5)}`;

export function marksOfTurns(turns: { ms: number; mark_ids?: string[] | null }[], marks: Mark[], byMinute: (at: number) => boolean, beforeMs: number | null = null): Mark[][] {
  const byId = new Map(marks.map((mark) => [mark.id, mark]));
  const owned = new Set(turns.flatMap((turn) => turn.mark_ids ?? []));
  const free = marks.filter((mark) => !mark.paper && !owned.has(mark.id));
  return turns.map((turn, at) => {
    if (turn.mark_ids) return [...new Set(turn.mark_ids)].flatMap((id) => byId.get(id) ?? []);
    if (!byMinute(at)) return [];
    const before = turns[at - 1]?.ms ?? beforeMs;
    const from = before === null ? "" : minuteOf(before);
    const to = minuteOf(turn.ms);
    const mine = free.filter((mark) => mark.at >= from && mark.at <= to);
    for (const mark of mine) free.splice(free.indexOf(mark), 1);
    return mine;
  });
}
