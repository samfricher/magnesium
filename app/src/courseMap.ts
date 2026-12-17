import type { Carrying, CourseMap, EarlierRow, Errors, MapEvidence, MapItem, SureLater, Sureness } from "./types";

export type ItemState = "cut" | "aside" | "passed" | "practised" | "missed" | "test" | "earlier" | "shown" | "noticed" | "new";

export type Group = { id: string; head: string | null; title: string; items: MapItem[] };

const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

function isoToday(now = new Date()): string {
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}`;
}

export function dayWords(day: string | null | undefined, today = isoToday()): string {
  if (!day) return "";
  const found = /^(\d{4})-(\d{2})-(\d{2})/.exec(day);
  if (!found) return day;
  if (day.slice(0, 10) === today) return "today";
  const date = new Date(Number(found[1]), Number(found[2]) - 1, Number(found[3]), 12);
  const [y, m, d] = today.split("-").map(Number);
  const back = Math.round((new Date(y, m - 1, d, 12).getTime() - date.getTime()) / 86_400_000);
  if (back === 1) return "yesterday";
  return `${date.getDate()} ${MONTHS[date.getMonth()]}`;
}

const passesOf = (e: MapEvidence) => e.passes + (e.steps ?? 0);

const times = (n: number) => ["", "once", "twice"][n] ?? `${n} times`;

const noticedOn = (e: MapEvidence) => (e.noticed ?? []).some((line) => !line.struck);

export function stateOf(e: MapEvidence): ItemState {
  if (e.choice === "cut") return "cut";
  if (e.choice === "set_aside") return "aside";
  if (passesOf(e) > 0) return "passed";
  if ((e.practised ?? 0) > 0) return "practised";
  if (e.answers > 0) return "missed";
  if ((e.tests ?? []).length > 0) return "test";
  if ((e.earlier?.answers ?? 0) > 0) return "earlier";
  if (e.shown > 0) return "shown";
  if (noticedOn(e)) return "noticed";
  return "new";
}

export function shortWords(e: MapEvidence): string {
  switch (stateOf(e)) {
    case "cut":
      return "cut by you";
    case "aside":
      return "set aside";
    case "passed":
      return `passed ${times(passesOf(e))}`;
    case "practised":
      return "practised, not yet passed";
    case "missed":
      return "not right yet";
    case "test":
      return "only on a test";
    case "earlier":
      return e.earlier?.worked_on_earlier ? "worked on earlier" : "answered earlier";
    case "shown":
      return "shown, not yet asked";
    case "noticed":
      return "not asked yet";
    case "new":
      return "not started";
  }
}

const count = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

const MARKED: Record<string, string> = { right: "right", partly: "partly right", wrong: "not right", declined: "not answered" };

export function earlierLines(e: MapEvidence, today = isoToday()): string[] {
  const earlier = e.earlier;
  if (!earlier || earlier.answers === 0) return [];
  const own = earlier.right_unaided_cold;
  const last = `${dayWords(earlier.last_day, today)}, ${MARKED[earlier.last_mark] ?? earlier.last_mark}`;
  const lines = [
    earlier.answers === 1
      ? `Before this record: 1 answer, ${last}${own === 1 ? " on your own" : ""}. It counts toward no pass.`
      : `Before this record: ${earlier.answers} answers, ${own === 0 ? "none" : own} right on your own. The last was ${last}. They count toward no pass.`,
  ];
  if (earlier.worked_on_earlier) lines.push("The plan checks it once before teaching it again.");
  return lines;
}

export function detailLines(e: MapEvidence, today = isoToday(), carrier: string | null = null): string[] {
  const lines: string[] = [];
  const before = earlierLines(e, today);
  const steps = e.steps ?? 0;
  const unasked = steps > 0 ? "Not asked on its own yet." : "Not asked yet.";
  if (e.answers === 0) {
    lines.push(
      e.shown > 0
        ? `Shown ${count(e.shown, "time", "times")}, last ${dayWords(e.last_shown_day, today)}. ${unasked}`
        : before.length > 0
          ? "Not asked on this record yet."
          : steps > 0 || noticedOn(e)
            ? unasked
            : "Not started.",
    );
  } else {
    const parts = [
      e.passes > 0 && `${e.passes} passed from a blank page`,
      (e.practised ?? 0) > 0 && `${e.practised} right the day it was shown`,
      (e.helped ?? 0) > 0 && `${e.helped} with help`,
      (e.missed ?? 0) > 0 && `${e.missed} not right`,
    ].filter(Boolean) as string[];
    lines.push(`${count(e.answers, "answer", "answers")}: ${parts.join(", ")}. Last ${dayWords(e.last_day, today)}.`);
  }
  if (steps > 0) lines.push(`Passed ${times(steps)} inside a larger answer.`);
  for (const test of e.tests ?? []) lines.push(`On ${test.test}${test.day ? `, ${dayWords(test.day, today)}` : ""}: ${test.mark}.`);
  lines.push(...before);
  if (e.choice === "cut") lines.push("You cut it from this test.");
  if (e.choice === "set_aside") lines.push("You set it aside; it comes back next sitting.");
  if (e.due) lines.push(carrier ? `Due today: ${carrier}, next in the plan, carries it, so it gets no question of its own.` : "Due today: it is on the ask-again list.");
  return lines;
}

function headOf(title: string): { head: string | null; title: string } {
  const at = title.indexOf(": ");
  if (at > 0 && at <= 14) return { head: title.slice(0, at), title: title.slice(at + 2) };
  return { head: null, title };
}

export function groupsOf(map: CourseMap): Group[] {
  const ids = new Set(map.items.map((item) => item.id));
  const under = new Map<string, MapItem[]>();
  const tops: MapItem[] = [];
  for (const item of map.items) {
    if (!item.parent || !ids.has(item.parent)) tops.push(item);
    else under.set(item.parent, [...(under.get(item.parent) ?? []), item]);
  }
  const leavesOf = (item: MapItem): MapItem[] => (item.leaf ? [item] : (under.get(item.id) ?? []).flatMap(leavesOf));
  const groups = tops.filter((top) => !top.leaf).map((top) => ({ id: top.id, ...headOf(top.title), items: leavesOf(top) }));
  const other: Group = { id: "other", head: null, title: "Beside the material", items: tops.filter((top) => top.leaf) };
  return [...groups, other].filter((group) => group.items.length > 0);
}

export function itemName(item: MapItem, byId: Map<string, MapItem>, under?: string): string {
  let on: MapItem | undefined = item;
  const seen = new Set<string>();
  while (on?.kind === "form" && on.parent && !seen.has(on.id)) {
    seen.add(on.id);
    on = byId.get(on.parent);
  }
  return on && on !== item && on.kind !== "form" && on.id !== under ? `${on.title}: ${item.title}` : item.title;
}

export function tally(map: CourseMap) {
  const leaves = map.items.filter((item) => item.leaf);
  const of = (state: ItemState) => leaves.filter((item) => stateOf(item.evidence) === state).length;
  return {
    items: leaves.length,
    passed: of("passed"),
    practised: of("practised"),
    started: leaves.filter((item) => !["new", "noticed", "shown", "earlier"].includes(stateOf(item.evidence))).length,
    due: leaves.filter((item) => item.evidence.due).length,
    untouched: of("new"),
    workedEarlier: leaves.filter((item) => stateOf(item.evidence) === "earlier" && item.evidence.earlier?.worked_on_earlier).length,
  };
}

export type TestRun = { test: string; day: string | null; marks: { item: MapItem; mark: string }[] };

export function testsOf(map: CourseMap): TestRun[] {
  const runs = new Map<string, TestRun>();
  for (const item of map.items)
    for (const test of item.evidence.tests ?? []) {
      const key = `${test.test}@${test.day ?? ""}`;
      const run = runs.get(key) ?? { test: test.test, day: test.day, marks: [] };
      run.marks.push({ item, mark: test.mark });
      runs.set(key, run);
    }
  return [...runs.values()].sort((a, b) => (b.day ?? "").localeCompare(a.day ?? ""));
}

export function markCount(marks: { mark: string }[]): string {
  const order = ["right", "partly", "wrong", "blank"];
  return order
    .map((mark) => [mark, marks.filter((m) => m.mark === mark).length] as const)
    .filter(([, n]) => n > 0)
    .map(([mark, n]) => `${n} ${mark}`)
    .join(", ");
}

export function fileStatus(map: CourseMap | null, path: string): string | null {
  if (!map || map.map === "none") return null;
  if (map.files.some((file) => file.file === path)) return "in";
  if (map.cuts.some((cut) => cut.title === path)) return "cut";
  if (map.beside_scope?.files.includes(path)) return "not in the plan";
  return null;
}

export function latestItem(map: CourseMap): string | null {
  let best: string | null = null;
  let at = "";
  for (const item of map.items) {
    const day = [item.evidence.last_day, item.evidence.last_shown_day].filter(Boolean).sort().pop() ?? "";
    if (day > at) {
      at = day;
      best = item.title;
    }
  }
  return best;
}

const SAID = { sure: "Sure", unsure: "Unsure", guess: "Guess" } as const;

export function surenessRow(row: Sureness): { name: string; words: string } {
  const then = `${row.right} of ${row.parts} right then`;
  const later = row.asked_later > 0 ? `${row.held} of ${row.asked_later} held on a later day` : "none asked again yet";
  return { name: SAID[row.said], words: `${then}; ${later}` };
}

export function sureLaterWords(later: SureLater | null | undefined): string | null {
  if (!later || later.asked <= 0) return null;
  const right = later.held === later.asked ? `all ${later.asked}` : later.held === 0 ? "none" : `${later.held}`;
  return `You were sure on ${later.asked} answers that came up again on a later day, and right on ${right} of them with no help.`;
}

function listed(names: string[]): string {
  if (names.length <= 1) return names.join("");
  return `${names.slice(0, -1).join(", ")} and ${names[names.length - 1]}`;
}

export function carryingWords(carrying: Carrying): string {
  const n = carrying.carries.length;
  const ideas = listed(carrying.carries.map((idea) => idea.title));
  return n === 1
    ? `${carrying.title}, next in the plan, carries 1 idea due today: ${ideas}. It gets no question of its own.`
    : `${carrying.title}, next in the plan, carries ${n} ideas due today: ${ideas}. They get no question of their own.`;
}

export function carriedBy(map: CourseMap, id: string): Carrying | null {
  return (map.carrying ?? []).find((each) => each.carries.some((idea) => idea.item === id)) ?? null;
}

export function errorRows(errors: Errors | null | undefined): { key: string; name: string; words: string }[] {
  if (!errors || errors.slips + errors.gaps === 0) return [];
  const answers = (n: number) => `${n} ${n === 1 ? "answer" : "answers"}`;
  const rows = [
    { key: "slip", name: "Slips", words: answers(errors.slips) },
    { key: "gap", name: "Gaps", words: answers(errors.gaps) },
  ];
  if (errors.unsaid > 0) rows.push({ key: "unsaid", name: "Kind not said", words: answers(errors.unsaid) });
  return rows;
}

export function slipLines(errors: Errors | null | undefined): { key: string; name: string; note: string | null; day: string }[] {
  return (errors?.latest_slips ?? []).map((row, at) => ({ key: `${row.item}-${row.day}-${at}`, name: row.title ?? row.item, note: row.note, day: row.day }));
}

export function earlierWords(earlier: { total: number; placed: number; by_model?: number; unsorted: unknown[] }): string {
  const answers = (n: number) => `${n} ${n === 1 ? "answer" : "answers"}`;
  const one = earlier.total === 1;
  const placed = earlier.placed === 0 ? (one ? "it is on no idea on this map yet" : "none is on an idea on this map yet") : earlier.placed === earlier.total ? (one ? "it is placed on an idea on this map" : "each is placed on an idea on this map") : `${earlier.placed} ${earlier.placed === 1 ? "is" : "are"} placed on an idea on this map`;
  const model = Math.min(earlier.by_model ?? 0, earlier.placed);
  const by = model === 0 ? "" : model < earlier.placed ? `, ${model} of them by a model that read the question` : model === 1 ? ", by a model that read the question" : ", by a model that read each question";
  return `${answers(earlier.total)} from before this record, kept as ${one ? "it was" : "they were"}: ${placed}${by}. ${one ? "It counts" : "They count"} toward no pass.`;
}

export type EarlierGroup = { label: string; count: number; last: EarlierRow };

export function earlierGroups(rows: EarlierRow[]): EarlierGroup[] {
  const groups = new Map<string, EarlierGroup>();
  for (const row of rows) {
    const key = row.label.trim().toLowerCase();
    const found = groups.get(key);
    if (!found) groups.set(key, { label: row.label, count: 1, last: row });
    else {
      found.count += 1;
      if (row.at >= found.last.at) found.last = row;
    }
  }
  return [...groups.values()].sort((a, b) => b.last.at.localeCompare(a.last.at) || a.label.localeCompare(b.label));
}

export function earlierGroupWords(group: EarlierGroup): string {
  const mark = group.last.mark === "partly" ? "partly right" : group.last.mark === "wrong" ? "not right" : group.last.mark;
  const answers = group.count === 1 ? "1 answer" : `${group.count} answers`;
  return `${group.label}: ${answers}, the last ${mark} on ${group.last.at.slice(0, 10)}`;
}
