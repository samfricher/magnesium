import { opening, type LessonTurn, type Said } from "./lesson";
import { marksOfTurns } from "./marks";
import { changesOf } from "./prefs";
import type { Mark, Turn as SavedTurn } from "./types";

export type PageStart = { open: string | null; beforeMs: number | null };

export function rebuild(saved: SavedTurn[], marks: Mark[] | null, session: string, start: PageStart = { open: null, beforeMs: null }): LessonTurn[] {
  const saids = saved.map((turn): Said | undefined => (turn.signals?.answer ? "answer" : undefined) ?? (!turn.signals && opening(turn.learner) ? "opening" : undefined));
  const owned = marksOfTurns(saved, marks ?? [], (at) => saids[at] === "answer" || saids[at] === undefined, start.beforeMs);
  const changeOf = changesOf(session);
  const out: LessonTurn[] = [];
  let open: string | null = start.open;
  saved.forEach((turn, at) => {
    const said = saids[at];
    const lesson: LessonTurn = { ms: turn.ms, learner: turn.learner, tutor: turn.tutor, interrupted: turn.interrupted, ...(said ? { said } : {}), ...(turn.signals ? { signals: turn.signals } : {}) };
    if ((said === "answer" || said === undefined) && open) lesson.question = open;
    if (turn.noted && turn.posed && turn.task) lesson.posed = turn.task;
    if (owned[at].length > 0) lesson.marks = owned[at];
    if (turn.closing && turn.closing.length > 0) lesson.closing = turn.closing;
    const change = changeOf(turn.learner, turn.tutor);
    if (change) lesson.change = change;
    if (turn.noted) open = turn.task ?? null;
    out.push(lesson);
  });
  return out;
}
