import type { NotTried, NotTriedItem } from "./types";
import { materialTitle } from "./words";

const isPdf = (file: string) => /\.pdf$/i.test(file);

export const pageOf = (file: string, start: number | null): number | null => (start !== null && isPdf(file) ? start : null);

const fileTitle = (file: string) => materialTitle(file.replace(/^.*\//, ""));

const wordsOf = (title: string) => title.toLowerCase().split(/\s+/).sort().join(" ");

export function whereWords(file: string, start: number | null, end: number | null): string {
  const title = fileTitle(file);
  if (!start) return title;
  const last = end ?? start;
  if (isPdf(file)) return last === start ? `${title}, p. ${start}` : `${title}, pp. ${start}–${last}`;
  return `${title}, lines ${start}–${last}`;
}

export type UntriedRow = { item: string; name: string; where: string | null; file: string | null; page: number | null; comingUp: string | null; ask: string };
export type UntriedGroup = { key: string; title: string; from: string | null; rows: UntriedRow[] };

const untriedName = (item: NotTriedItem) => (item.idea ? `${item.idea}: ${item.title}` : item.title);

export function untriedGroups(found: NotTried | null | undefined): UntriedGroup[] {
  const groups = new Map<string, { title: string; items: NotTriedItem[] }>();
  for (const item of found?.items ?? []) {
    const key = item.section?.id ?? item.file ?? "";
    const group = groups.get(key) ?? { title: item.section?.title ?? (item.file ? fileTitle(item.file) : "Written for the plan"), items: [] };
    group.items.push(item);
    groups.set(key, group);
  }
  return [...groups].map(([key, { title, items }]) => {
    const files = new Set(items.map((item) => item.file));
    const one = files.size === 1 ? items[0].file : null;
    const from = one && wordsOf(fileTitle(one)) !== wordsOf(title) ? fileTitle(one) : null;
    return {
      key,
      title,
      from,
      rows: items.map((item) => ({
        item: item.item,
        name: untriedName(item),
        where: item.file === null ? null : one ? (item.page ? `p. ${item.page}` : null) : whereWords(item.file, item.page, null),
        file: item.file,
        page: item.page,
        comingUp: item.coming_up?.title ?? null,
        ask: `Set me ${untriedName(item)}`,
      })),
    };
  });
}

export function firstRows(groups: UntriedGroup[], most: number): UntriedGroup[] {
  let left = most;
  return groups.flatMap((group) => {
    const rows = group.rows.slice(0, Math.max(0, left));
    left -= rows.length;
    return rows.length > 0 ? [{ ...group, rows }] : [];
  });
}

export function untriedWords(found: NotTried): string {
  const n = found.count;
  const head = `${n} ${n === 1 ? "problem" : "problems"} you have never been asked.`;
  if (!found.planned) return head;
  const coming = found.items.filter((item) => item.coming_up).length;
  const rest = n - coming;
  if (rest === 0) return `${head} ${n === 1 ? "It comes" : "They all come"} up in the plan.`;
  if (coming === 0) return `${head} ${n === 1 ? "It is" : "None of them is"} in ${n === 1 ? "no" : "a"} block of the plan.`;
  return `${head} ${coming} ${coming === 1 ? "comes" : "come"} up in the plan; ${rest} ${rest === 1 ? "is" : "are"} in no block of it.`;
}
