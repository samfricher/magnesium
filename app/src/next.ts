import type { Home, LessonInfo, Mark, PlanItem } from "./types";
import { sessionName, shortDay, whenOpened } from "./words";

export type Named = { info: LessonInfo; title: string };

export type Next = { item: PlanItem; carried: Named | null };

export function namedSessions(sessions: LessonInfo[], goal: string | null): Named[] {
  return sessions.map((info) => ({ info, title: sessionName(info, info.current ? goal : null) }));
}

export function nextOf(items: PlanItem[], named: Named[]): Next | null {
  const item = items.find((each) => each.status === "doing") ?? items.find((each) => each.status !== "done") ?? null;
  if (!item) return null;
  return { item, carried: named.find((each) => each.title.trim() === item.title.trim()) ?? null };
}

const aboutMinutes = (checks: number, each: number | null | undefined) => {
  if (!each || each <= 0) return "";
  const minutes = Math.max(1, Math.round(checks * each));
  return `, about ${minutes === 1 ? "a minute" : `${minutes} minutes`}`;
};

const counted = (checks: number) => `${checks} ${checks === 1 ? "quick check" : "quick checks"}`;

export function startsWithWords(home: Pick<Home, "opening" | "sitting" | "pace_minutes"> | null): string | null {
  const checks = home?.opening?.checks ?? 0;
  if (!home || home.sitting || checks <= 0) return null;
  return `Starts with ${counted(checks)}${aboutMinutes(checks, home.pace_minutes)}.`;
}

export function checksDueWords(checks: number, each?: number | null): string | null {
  if (checks <= 0) return null;
  return `${counted(checks)} due${aboutMinutes(checks, each)}.`;
}

export function dueWords(home: Pick<Home, "checks_due" | "sitting" | "pace_minutes"> | null): string | null {
  if (home?.sitting) return null;
  return checksDueWords(home?.checks_due ?? 0, home?.pace_minutes);
}

export function uncheckedWords(home: Pick<Home, "unchecked" | "sitting"> | null): string | null {
  const unchecked = home?.unchecked;
  if (!unchecked || home?.sitting || unchecked.cannot.length === 0) return null;
  const shown = unchecked.cannot.slice(0, 3);
  const more = unchecked.cannot.length - shown.length;
  const names = more > 0 ? `${shown.join(", ")} and ${more} more` : shown.join(", ");
  const count = (n: number) => `${n} ${n === 1 ? "item" : "items"}`;
  return `${count(unchecked.never_passed)} not yet checked on your own. At this sitting's length ${unchecked.fit} can be before the test and ${unchecked.cannot.length} cannot: ${names}.`;
}

export function checkKicker(checks: number): string {
  return checks <= 1 ? "A quick check, about a minute." : `First of ${checks} quick checks, about ${checks} minutes.`;
}

export function checksAlone(home: Pick<Home, "checks_alone" | "sitting"> | null): number {
  if (!home || home.sitting) return 0;
  return home.checks_alone ?? 0;
}

export function planDay(day: string | null, now = new Date()): string {
  if (!day) return "";
  const pad = (n: number) => String(n).padStart(2, "0");
  const iso = (date: Date) => `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`;
  if (day === iso(now)) return "today";
  if (day === iso(new Date(now.getFullYear(), now.getMonth(), now.getDate() + 1))) return "tomorrow";
  return shortDay(day);
}

export function firstQuestion(
  home: Pick<Home, "first_check" | "first_check_id" | "checks_alone" | "sitting" | "opening"> | null,
): { text: string; meta: string; id: string | null } | null {
  const checks = checksAlone(home);
  const text = home?.first_check?.trim() ?? "";
  if (checks === 0 || text === "" || !home?.opening?.checks) return null;
  return { text, meta: checkKicker(checks), id: home?.first_check_id ?? null };
}

export function latestSkill(marks: Mark[]): string | null {
  const latest = marks.reduce<Mark | null>((best, mark) => (best && best.at >= mark.at ? best : mark), null);
  return latest?.label.trim() || null;
}

export function nextUp(home: Pick<Home, "next_up" | "sitting"> | null): string | null {
  const first = home?.sitting ? null : home?.next_up;
  const name = first?.name.trim() ?? "";
  if (name === "") return null;
  return first?.day ? `${name}, from ${shortDay(first.day)}` : name;
}

export function startsOn(
  home: Pick<Home, "next_up" | "sitting" | "checks_due"> | null,
  item: Pick<PlanItem, "title" | "note"> | null,
): { next: string; where: string | null } | null {
  const first = nextUp(home);
  const name = home?.next_up?.name.trim() ?? "";
  const about = home?.next_up?.block ?? item?.title ?? null;
  if (about === null) {
    if (first === null) return null;
    const day = home?.next_up?.day;
    return { next: name, where: `${day ? `First, from ${shortDay(day)}.` : "First in line."} Or say what else this session is about.` };
  }
  if (first !== null && name !== about) return { next: about, where: `First: ${first}.` };
  if (first !== null) return { next: about, where: "The whole paper, in one sitting." };
  return { next: about, where: (home?.checks_due ?? 0) > 0 ? "First: a question from earlier." : (item?.note ?? null) };
}

export function openedDay(ms: number | null | undefined, now = new Date()): string {
  return whenOpened(ms, now).replace(/, \d\d:\d\d$/, "");
}

export function courseFact(
  home: Pick<Home, "checks_due" | "exam" | "can_count_today"> & Partial<Pick<Home, "sitting">> | null,
  openedMs: number | null | undefined,
  offered: boolean,
  now = new Date(),
): string {
  const checks = home?.sitting ? 0 : (home?.checks_due ?? 0);
  if (!offered && checks > 0) return `${checks} ${checks === 1 ? "quick check" : "quick checks"} due`;
  const left = home?.exam?.days_left ?? null;
  if (home?.exam && left !== null && left >= 0 && left <= 14) return `${home.exam.title} ${left === 0 ? "today" : left === 1 ? "tomorrow" : `in ${left} days`}`;
  const count = home?.can_count_today ?? 0;
  if (count > 0) return `${count} can count today`;
  return openedMs ? `studied ${openedDay(openedMs, now)}` : "not studied yet";
}
