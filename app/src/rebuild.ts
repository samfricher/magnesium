import { asksForHelp } from "./help";
import { opening, writtenBefore, type LessonTurn, type Said } from "./lesson";
import { marksOfTurns } from "./marks";
import { changesOf } from "./prefs";
import type { Mark, Turn as SavedTurn } from "./types";
import type { PlanDiff } from "./words";

export type PageStart = { open: string | null; beforeMs: number | null };

export function rebuild(saved: SavedTurn[], marks: Mark[] | null, session: string | null, start: PageStart = { open: null, beforeMs: null }): LessonTurn[] {
  const saids = saved.map((turn): Said | undefined => (turn.signals?.answer ? "answer" : undefined) ?? (opening(turn.learner) ? "opening" : asksForHelp(writtenBefore(turn.learner).text) ? "help" : undefined));
  const owned = marksOfTurns(saved, marks ?? [], (at) => saids[at] === "answer" || saids[at] === "help" || saids[at] === undefined, start.beforeMs);
  const changeOf = session ? changesOf(session) : null;
  const out: LessonTurn[] = [];
  let open: string | null = start.open;
  saved.forEach((turn, at) => {
    const said = saids[at];
    const lesson: LessonTurn = { session: turn.session, ms: turn.ms, learner: turn.learner, tutor: turn.tutor, interrupted: turn.interrupted, ...(said ? { said } : {}), ...(turn.signals ? { signals: turn.signals } : {}) };
    if ((said === "answer" || said === undefined) && open) lesson.question = open;
    if (turn.noted && turn.posed && turn.task) lesson.posed = turn.task;
    if (owned[at].length > 0) lesson.marks = owned[at];
    if (turn.closing && turn.closing.length > 0) lesson.closing = turn.closing;
    if (turn.step) lesson.step = turn.step;
    const change = changeOf ? changeOf(turn.learner, turn.tutor) : null;
    if (change) lesson.change = change as PlanDiff;
    if (turn.noted) open = turn.task ?? null;
    out.push(lesson);
  });
  return out;
}
