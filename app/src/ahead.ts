import { api } from "./bridge";
import type { LessonPage } from "./types";

export const FIRST_PAGE = 6;
export const OLDER_PAGE = 12;
export const DRAWN_AT_MOST = 150;

const KEPT_MS = 5000;
const read = new Map<string, { at: number; page: Promise<LessonPage> }>();
const keyOf = (folder: string, session: string) => `${folder}\u0000${session}`;
const empty = (): LessonPage => ({ total: 0, from: 0, turns: [] });

export function readAheadTurns(folder: string, session: string): void {
  const key = keyOf(folder, session);
  const kept = read.get(key);
  if (kept && performance.now() - kept.at < KEPT_MS) return;
  read.set(key, { at: performance.now(), page: api.lessonPage(folder, session, null, FIRST_PAGE).catch(empty) });
}

export function takeTurns(folder: string, session: string): Promise<LessonPage> {
  const key = keyOf(folder, session);
  const kept = read.get(key);
  read.delete(key);
  if (kept && performance.now() - kept.at < KEPT_MS) return kept.page;
  return api.lessonPage(folder, session, null, FIRST_PAGE).catch(empty);
}
