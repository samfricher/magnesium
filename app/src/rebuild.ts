import { opening, type LessonTurn, type Said } from "./lesson";
import { marksOfTurns } from "./marks";
import type { Mark, Turn as SavedTurn } from "./types";

export type PageStart = { open: string | null; beforeMs: number | null };

const saidOf = ({ signals, learner }: SavedTurn): Said | undefined => (signals?.answer ? "answer" : !signals && opening(learner) ? "opening" : undefined);

export function rebuild(saved: SavedTurn[], marks: Mark[], start: PageStart = { open: null, beforeMs: null }): LessonTurn[] {
  const owned = marksOfTurns(saved, marks, (at) => saved[at] !== undefined && saidOf(saved[at]) !== "opening", start.beforeMs);
  let open = start.open;
  return saved.map((turn, at) => {
    const { ms, learner, tutor, interrupted, signals } = turn;
    const said = saidOf(turn);
    const question = said === "opening" ? null : open;
    if (turn.noted) open = turn.task ?? null;
    return {
      ms,
      learner,
      tutor,
      interrupted,
      ...(said && { said }),
      ...(signals && { signals }),
      ...(question && { question }),
      ...(turn.noted && turn.posed && turn.task && { posed: turn.task }),
      ...(owned[at]?.length && { marks: owned[at] }),
      ...(turn.closing?.length && { closing: turn.closing }),
    };
  });
}
