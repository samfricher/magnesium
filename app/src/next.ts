import type { Home, LessonInfo, PlanItem } from "./types";
import { sessionName, shortDay } from "./words";

export function namedSessions(sessions: LessonInfo[], goal: string | null): { info: LessonInfo; title: string }[] {
  return sessions.map((info) => ({ info, title: sessionName(info, info.current ? goal : null) }));
}

export const checksAlone = (home: Pick<Home, "checks_alone" | "sitting"> | null): number => (home?.sitting ? 0 : (home?.checks_alone ?? 0));

export function startsOn(
  home: Pick<Home, "next_up" | "sitting" | "checks_due"> | null,
  item: Pick<PlanItem, "title" | "note"> | null,
): { next: string; where: string | null } | null {
  const first = home?.sitting ? null : home?.next_up;
  const about = home?.next_up?.block ?? item?.title ?? null;
  if (first) {
    const from = first.day ? `, from ${shortDay(first.day)}` : "";
    if (about === null) return { next: first.name, where: `${from ? `First${from}.` : "First in line."} Or say what else this session is about.` };
    return { next: about, where: first.name === about ? "The whole paper, in one sitting." : `First: ${first.name}${from}.` };
  }
  if (about === null) return null;
  return { next: about, where: home?.checks_due ? "First: a question from earlier." : (item?.note ?? null) };
}
