import type { Carrying, CourseMap, Errors, MapEvidence, MapItem, SureLater, Sureness } from "./types";
import { dateOf, isoDay, MONTHS } from "./words";

type ItemState = "cut" | "aside" | "passed" | "practised" | "missed" | "test" | "shown" | "noticed" | "new";

export type Group = { id: string; head: string | null; title: string; items: MapItem[] };

export function dayWords(day: string | null | undefined, today = isoDay(new Date())): string {
  const date = dateOf(day ?? "");
  if (!date) return day ?? "";
  const back = Math.round((dateOf(today)!.getTime() - date.getTime()) / 86_400_000);
  return back === 0 ? "today" : back === 1 ? "yesterday" : `${date.getDate()} ${MONTHS[date.getMonth()]}`;
}

const count = (n: number, one: string, many = `${one}s`) => `${n} ${n === 1 ? one : many}`;
const times = (n: number) => ["", "once", "twice"][n] ?? `${n} times`;

const passesOf = (e: MapEvidence) => e.passes + (e.steps ?? 0);
const noticedOn = (e: MapEvidence) => (e.noticed ?? []).some((line) => !line.struck);

export function stateOf(e: MapEvidence): ItemState {
  if (e.choice === "cut") return "cut";
  if (e.choice === "set_aside") return "aside";
  if (passesOf(e) > 0) return "passed";
  if (e.practised) return "practised";
  if (e.answers > 0) return "missed";
  if (e.tests?.length) return "test";
  if (e.shown > 0) return "shown";
  return noticedOn(e) ? "noticed" : "new";
}

const STATE_WORDS: Record<Exclude<ItemState, "passed">, string> = {
  cut: "cut by you",
  aside: "set aside",
  practised: "practised, not yet passed",
  missed: "not right yet",
  test: "only on a test",
  shown: "shown, not yet asked",
  noticed: "not asked yet",
  new: "not started",
};

export function shortWords(e: MapEvidence): string {
  const state = stateOf(e);
  return state === "passed" ? `passed ${times(passesOf(e))}` : STATE_WORDS[state];
}

export function detailLines(e: MapEvidence, today?: string, carrier: string | null = null): string[] {
  const lines: string[] = [];
  const unasked = e.steps ? "Not asked on its own yet." : "Not asked yet.";
  if (e.answers > 0) {
    const parts = [
      e.passes > 0 && `${e.passes} passed from a blank page`,
      e.practised && `${e.practised} right the day it was shown`,
      e.helped && `${e.helped} with help`,
      e.missed && `${e.missed} not right`,
    ];
    lines.push(`${count(e.answers, "answer")}: ${parts.filter(Boolean).join(", ")}. Last ${dayWords(e.last_day, today)}.`);
  } else if (e.shown > 0) lines.push(`Shown ${count(e.shown, "time")}, last ${dayWords(e.last_shown_day, today)}. ${unasked}`);
  else lines.push(e.steps || noticedOn(e) ? unasked : "Not started.");
  if (e.steps) lines.push(`Passed ${times(e.steps)} inside a larger answer.`);
  for (const test of e.tests ?? []) lines.push(`On ${test.test}${test.day ? `, ${dayWords(test.day, today)}` : ""}: ${test.mark}.`);
  if (e.choice === "cut") lines.push("You cut it from this test.");
  if (e.choice === "set_aside") lines.push("You set it aside; it comes back next sitting.");
  if (e.due) lines.push(carrier ? `Due today: ${carrier}, next in the plan, carries it, so it gets no question of its own.` : "Due today: it is on the ask-again list.");
  return lines;
}

function headOf(title: string): { head: string | null; title: string } {
  const at = title.indexOf(": ");
  return at > 0 && at <= 14 ? { head: title.slice(0, at), title: title.slice(at + 2) } : { head: null, title };
}

export function groupsOf(map: CourseMap): Group[] {
  const ids = new Set(map.items.map((item) => item.id));
  const under = (id: string) => map.items.filter((item) => item.parent === id);
  const leavesOf = (item: MapItem): MapItem[] => (item.leaf ? [item] : under(item.id).flatMap(leavesOf));
  const tops = map.items.filter((item) => !item.parent || !ids.has(item.parent));
  const groups = tops.filter((top) => !top.leaf).map((top): Group => ({ id: top.id, ...headOf(top.title), items: leavesOf(top) }));
  groups.push({ id: "other", head: null, title: "Beside the material", items: tops.filter((top) => top.leaf) });
  return groups.filter((group) => group.items.length > 0);
}

export function itemName(item: MapItem, byId: Map<string, MapItem>, under?: string): string {
  let on: MapItem | undefined = item;
  while (on?.kind === "form" && on.parent) on = byId.get(on.parent);
  return on && on !== item && on.kind !== "form" && on.id !== under ? `${on.title}: ${item.title}` : item.title;
}

export function tally(map: CourseMap) {
  const leaves = map.items.filter((item) => item.leaf);
  const of = (state: ItemState) => leaves.filter((item) => stateOf(item.evidence) === state).length;
  return { items: leaves.length, passed: of("passed"), practised: of("practised"), due: leaves.filter((item) => item.evidence.due).length, untouched: of("new") };
}

type TestRun = { test: string; day: string | null; marks: { item: MapItem; mark: string }[] };

export function testsOf(map: CourseMap): TestRun[] {
  const runs = new Map<string, TestRun>();
  for (const item of map.items)
    for (const { test, day, mark } of item.evidence.tests ?? []) {
      const key = `${test}@${day ?? ""}`;
      if (!runs.has(key)) runs.set(key, { test, day, marks: [] });
      runs.get(key)!.marks.push({ item, mark });
    }
  return [...runs.values()].sort((a, b) => (b.day ?? "").localeCompare(a.day ?? ""));
}

export function markCount(marks: { mark: string }[]): string {
  return ["right", "partly", "wrong", "blank"]
    .map((mark) => ({ mark, n: marks.filter((each) => each.mark === mark).length }))
    .flatMap(({ mark, n }) => (n > 0 ? [`${n} ${mark}`] : []))
    .join(", ");
}

export function fileStatus(map: CourseMap | null, path: string): string | null {
  if (!map || map.map === "none") return null;
  if (map.files.some((file) => file.file === path)) return "in";
  if (map.cuts.some((cut) => cut.title === path)) return "cut";
  return map.beside_scope?.files.includes(path) ? "not in the plan" : null;
}

const SAID = { sure: "Sure", unsure: "Unsure", guess: "Guess" };

export function surenessRow(row: Sureness): { name: string; words: string } {
  const later = row.asked_later > 0 ? `${row.held} of ${row.asked_later} held on a later day` : "none asked again yet";
  return { name: SAID[row.said], words: `${row.right} of ${row.parts} right then; ${later}` };
}

export function sureLaterWords(later: SureLater | null | undefined): string | null {
  if (!later || later.asked <= 0) return null;
  const right = later.held === later.asked ? `all ${later.asked}` : later.held === 0 ? "none" : later.held;
  return `You were sure on ${later.asked} answers that came up again on a later day, and right on ${right} of them with no help.`;
}

export function carryingWords({ title, carries }: Carrying): string {
  const names = carries.map((idea) => idea.title);
  const ideas = names.length > 1 ? `${names.slice(0, -1).join(", ")} and ${names.at(-1)}` : names[0];
  return `${title}, next in the plan, carries ${count(carries.length, "idea")} due today: ${ideas}. ${carries.length === 1 ? "It gets no question of its own." : "They get no question of their own."}`;
}

export function carriedBy(map: CourseMap, id: string): Carrying | null {
  return map.carrying?.find((each) => each.carries.some((idea) => idea.item === id)) ?? null;
}

export function errorRows(errors: Errors | null | undefined): { key: string; name: string; words: string }[] {
  if (!errors || errors.slips + errors.gaps === 0) return [];
  const rows = [
    { key: "slip", name: "Slips", n: errors.slips },
    { key: "gap", name: "Gaps", n: errors.gaps },
    { key: "unsaid", name: "Kind not said", n: errors.unsaid },
  ];
  return rows.filter(({ key, n }) => key !== "unsaid" || n > 0).map(({ n, ...row }) => ({ ...row, words: count(n, "answer") }));
}
