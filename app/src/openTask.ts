import { taskKindKnown, taskLeftAt, type LessonTurn, type SessionState } from "./lesson";
import { hasTask, poses } from "./render";

export type OpenTask = { text: string; at: number; check?: boolean; known: boolean };

export function openTaskOf(session: SessionState, turns: LessonTurn[]): OpenTask | null {
  if (session.task !== undefined && !(session.task.text === null && session.task.fallback)) {
    const text = session.task.text;
    if (!text) return null;
    const check = session.task.check === true ? { check: true } : {};
    for (let i = turns.length - 1; i >= 0; i--) if (turns[i].posed === text || poses(turns[i].tutor, text)) return { text, at: i, ...check, known: true };
    return { text, at: -1, ...check, known: true };
  }
  const at = taskLeftAt(turns, hasTask, session.task !== undefined);
  return at >= 0 ? { text: taskText(turns[at].tutor), at, known: taskKindKnown(session) } : null;
}

export function taskText(reply: string): string {
  const found = [...reply.matchAll(/\*\*(?:task|check|quick check|question|your turn|try it|try this|redo|paper redo|now you)\b/gi)].pop();
  return found?.index !== undefined ? reply.slice(found.index) : reply;
}
