import type { CourseMap, EarlierRow, Errors, MapEvidence, MapItem, Sureness } from "./types";

export type ItemState = "cut" | "aside" | "passed" | "practised" | "missed" | "test" | "shown" | "new";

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

export function stateOf(e: MapEvidence): ItemState {
  if (e.choice === "cut") return "cut";
  if (e.choice === "set_aside") return "aside";
  if (e.passes > 0) return "passed";
  if ((e.practised ?? 0) > 0) return "practised";
  if (e.answers > 0) return "missed";
  if ((e.tests ?? []).length > 0) return "test";
  if (e.shown > 0) return "shown";
  return "new";
}

const TIMES = ["", "once", "twice"];

export function shortWords(e: MapEvidence): string {
  switch (stateOf(e)) {
    case "cut":
      return "cut by you";
    case "aside":
      return "set aside";
    case "passed":
      return `passed ${TIMES[e.passes] ?? `${e.passes} times`}`;
    case "practised":
      return "practised, not yet passed";
    case "missed":
      return "not right yet";
    case "test":
      return "only on a test";
    case "shown":
      return "shown, not yet asked";
    case "new":
      return "not started";
  }
}

const count = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

export function detailLines(e: MapEvidence, today = isoToday()): string[] {
  const lines: string[] = [];
  if (e.answers === 0) {
    lines.push(e.shown > 0 ? `Shown ${count(e.shown, "time", "times")}, last ${dayWords(e.last_shown_day, today)}. Not asked yet.` : "Not started.");
  } else {
    const parts = [
      e.passes > 0 && `${e.passes} passed from a blank page`,
      (e.practised ?? 0) > 0 && `${e.practised} right the day it was shown`,
      (e.helped ?? 0) > 0 && `${e.helped} with help`,
      (e.missed ?? 0) > 0 && `${e.missed} not right`,
    ].filter(Boolean) as string[];
    lines.push(`${count(e.answers, "answer", "answers")}: ${parts.join(", ")}. Last ${dayWords(e.last_day, today)}.`);
  }
  for (const test of e.tests ?? []) lines.push(`On ${test.test}${test.day ? `, ${dayWords(test.day, today)}` : ""}: ${test.mark}.`);
  if (e.choice === "cut") lines.push("You cut it from this test.");
  if (e.choice === "set_aside") lines.push("You set it aside; it comes back next sitting.");
  if (e.due) lines.push("Due today: it is on the ask-again list.");
  return lines;
}

function headOf(title: string): { head: string | null; title: string } {
  const at = title.indexOf(": ");
  if (at > 0 && at <= 14) return { head: title.slice(0, at), title: title.slice(at + 2) };
  return { head: null, title };
}

export function groupsOf(map: CourseMap): Group[] {
  const byId = new Map(map.items.map((item) => [item.id, item]));
  const topOf = (item: MapItem) => {
    let top = item;
    const seen = new Set<string>();
    while (top.parent && byId.has(top.parent) && !seen.has(top.parent)) {
      seen.add(top.parent);
      top = byId.get(top.parent)!;
    }
    return top;
  };
  const groups: Group[] = [];
  const found = new Map<string, Group>();
  const other: Group = { id: "other", head: null, title: "Beside the material", items: [] };
  for (const item of map.items) {
    if (!item.leaf) {
      if (!item.parent || !byId.has(item.parent)) {
        const group = { id: item.id, ...headOf(item.title), items: [] };
        found.set(item.id, group);
        groups.push(group);
      }
      continue;
    }
    const top = topOf(item);
    const group = top.id === item.id ? other : found.get(top.id);
    (group ?? other).items.push(item);
  }
  return [...groups.filter((g) => g.items.length > 0), ...(other.items.length > 0 ? [other] : [])];
}

export function tally(map: CourseMap) {
  const leaves = map.items.filter((item) => item.leaf);
  const of = (state: ItemState) => leaves.filter((item) => stateOf(item.evidence) === state).length;
  return {
    items: leaves.length,
    passed: of("passed"),
    practised: of("practised"),
    started: leaves.filter((item) => !["new", "shown"].includes(stateOf(item.evidence))).length,
    due: leaves.filter((item) => item.evidence.due).length,
    untouched: of("new"),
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

export function earlierWords(earlier: { total: number; placed: number; unsorted: unknown[] }): string {
  const answers = (n: number) => `${n} ${n === 1 ? "answer" : "answers"}`;
  const placed = earlier.placed === 0 ? (earlier.total === 1 ? "it names no idea on this map yet" : "none names an idea on this map yet") : earlier.placed === earlier.total ? (earlier.total === 1 ? "it names an idea on this map" : "each names an idea on this map") : `${earlier.placed} ${earlier.placed === 1 ? "names" : "name"} an idea on this map`;
  const one = earlier.total === 1;
  return `${answers(earlier.total)} from before this record, kept as ${one ? "it was" : "they were"}: ${placed}. ${one ? "It counts" : "They count"} toward no pass.`;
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
