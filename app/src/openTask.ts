import { busy, opening, type LessonTurn, type SessionState } from "./lesson";
import { hasTask, poses } from "./render";

export type OpenTask = { text: string; at: number; check: boolean; known: boolean };

function closesTask(turn: LessonTurn): boolean {
  if (turn.marks && turn.marks.length > 0) return turn.marks.some((mark) => !mark.struck);
  return turn.said === "answer";
}

function leftAt(turns: LessonTurn[], noneOnRecord: boolean): number {
  for (let at = turns.length - 1; at >= 0; at--) {
    const turn = turns[at];
    if (hasTask(turn.tutor)) return turn.interrupted || (noneOnRecord && turn.posed !== undefined) ? -1 : at;
    if (closesTask(turn) || turn.said === "opening" || opening(turn.learner)) return -1;
  }
  return -1;
}

export function openTaskOf(session: SessionState, turns: LessonTurn[]): OpenTask | null {
  const { task } = session;
  if (task && (task.task !== null || !task.fallback)) {
    if (!task.task) return null;
    const text = task.task;
    let at = turns.length - 1;
    while (at >= 0 && turns[at].posed !== text && !poses(turns[at].tutor, text)) at--;
    return { text, at, check: task.check === true && !task.fallback, known: true };
  }
  const at = leftAt(turns, task !== undefined);
  const known = !session.taskUntold || (task === undefined && !busy(session));
  return at >= 0 ? { text: taskText(turns[at].tutor), at, check: false, known } : null;
}

export function taskText(reply: string): string {
  const found = [...reply.matchAll(/\*\*(?:task|check|quick check|question|your turn|try it|try this|redo|paper redo|now you)\b/gi)].at(-1);
  return found ? reply.slice(found.index) : reply;
}
