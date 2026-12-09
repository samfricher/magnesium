import type { Core, Turn } from "./types";

const KEPT_MS = 5000;
const read = new Map<string, { at: number; turns: Promise<Turn[]> }>();
const keyOf = (folder: string, session: string) => `${folder}\u0000${session}`;

export function readAheadTurns(api: Core, folder: string, session: string): void {
  const key = keyOf(folder, session);
  const kept = read.get(key);
  if (kept && performance.now() - kept.at < KEPT_MS) return;
  read.set(key, { at: performance.now(), turns: api.lessonTurns(folder, session).catch(() => [] as Turn[]) });
}

export function takeTurns(api: Core, folder: string, session: string): Promise<Turn[]> {
  const key = keyOf(folder, session);
  const kept = read.get(key);
  read.delete(key);
  if (kept && performance.now() - kept.at < KEPT_MS) return kept.turns;
  return api.lessonTurns(folder, session).catch(() => [] as Turn[]);
}
