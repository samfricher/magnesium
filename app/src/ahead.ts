import { api } from "./bridge";
import type { CourseMap, Home, LessonPage, Plan } from "./types";

export const FIRST_PAGE = 6;
export const OLDER_PAGE = 12;
export const DRAWN_AT_MOST = 150;

type Question<T> = { key: string; keptMs: number; ask: () => Promise<T> };
const ONE_PRESS_MS = 200;
const asked = new Map<string, { at: number; answer: Promise<unknown> }>();

function young<T>({ key, keptMs }: Question<T>): Promise<T> | undefined {
  const last = asked.get(key);
  return last && performance.now() - last.at < keptMs ? (last.answer as Promise<T>) : undefined;
}

export function askAhead<T>(...questions: Question<T>[]): void {
  for (const question of questions) {
    if (young(question)) continue;
    const answer = question.ask();
    answer.catch(() => asked.delete(question.key));
    asked.set(question.key, { at: performance.now(), answer });
  }
}

export function take<T>(question: Question<T>): Promise<T> {
  const answer = young(question);
  asked.delete(question.key);
  return answer ?? question.ask();
}

export const pageOf = (folder: string, session: string): Question<LessonPage> => ({
  key: `turns\u0000${folder}\u0000${session}`,
  keptMs: 5000,
  ask: () => api.lessonPage(folder, session, null, FIRST_PAGE).catch(() => ({ from: 0, turns: [] })),
});
export const homeOf = (folder: string): Question<Home> => ({ key: `home\u0000${folder}`, keptMs: ONE_PRESS_MS, ask: () => api.home(folder) });
export const planOf = (folder: string): Question<Plan> => ({ key: `plan\u0000${folder}`, keptMs: ONE_PRESS_MS, ask: () => api.plan(folder) });
export const mapOf = (folder: string, target: string | null): Question<CourseMap> => ({
  key: `map\u0000${folder}\u0000${target}`,
  keptMs: ONE_PRESS_MS,
  ask: () => api.courseMap(folder, target),
});
