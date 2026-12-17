import type { Core, LessonPage, Turn } from "./types";

export const FIRST_PAGE = 6;
export const OLDER_PAGE = 12;
export const DRAWN_AT_MOST = 150;

const KEPT_MS = 5000;
const read = new Map<string, { at: number; page: Promise<LessonPage> }>();
const keyOf = (folder: string, session: string) => `${folder}\u0000${session}`;
const empty = (): LessonPage => ({ total: 0, from: 0, turns: [] });

export function pageOf(all: Turn[], before: number | null, limit: number): LessonPage {
  const total = all.length;
  const at = before === null ? -1 : all.findIndex((turn) => turn.ms >= before);
  const upTo = at < 0 ? total : at;
  const from = Math.max(0, upTo - Math.max(1, limit));
  const openTask = all.slice(0, from).reverse().find((turn) => turn.noted)?.task ?? undefined;
  const lastNoted = [...all].reverse().find((turn) => turn.noted);
  return {
    total,
    from,
    turns: all.slice(from, upTo),
    ...(from > 0 ? { before_ms: all[from - 1].ms } : {}),
    ...(openTask ? { open_task: openTask } : {}),
    ...(lastNoted ? { last_noted: { task: lastNoted.task ?? null, ...(lastNoted.check ? { check: true } : {}) } } : {}),
  };
}

export function readAheadTurns(api: Core, folder: string, session: string): void {
  const key = keyOf(folder, session);
  const kept = read.get(key);
  if (kept && performance.now() - kept.at < KEPT_MS) return;
  read.set(key, { at: performance.now(), page: api.lessonPage(folder, session, null, FIRST_PAGE).catch(empty) });
}

export function takeTurns(api: Core, folder: string, session: string): Promise<LessonPage> {
  const key = keyOf(folder, session);
  const kept = read.get(key);
  read.delete(key);
  if (kept && performance.now() - kept.at < KEPT_MS) return kept.page;
  return api.lessonPage(folder, session, null, FIRST_PAGE).catch(empty);
}
