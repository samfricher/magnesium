import { keptUnder } from "./kept";
import { materialTitle } from "./words";

export type OpenDoc = { path: string; page: number; zoom: "fit" | number; scroll: number };

export type Docs = { open: OpenDoc[]; shown: string | null; expanded: boolean; lessonFront: boolean };

export const PANEL_MIN = 300;
const LESSON_MIN = 360;

export function fitPanelWidth(width: number, room = window.innerWidth): number {
  const widest = Math.max(PANEL_MIN, Math.min(room * 0.72, room - LESSON_MIN));
  return Math.round(Math.min(Math.max(PANEL_MIN, width), widest));
}

const ZOOMS = [0.5, 0.67, 0.8, 0.9, 1, 1.1, 1.25, 1.5, 1.75, 2, 2.5, 3];

export function stepZoom(now: number, by: 1 | -1): number {
  return (by > 0 ? ZOOMS.find((step) => step > now + 0.001) : [...ZOOMS].reverse().find((step) => step < now - 0.001)) ?? now;
}

export const isVisual = (path: string): boolean => path.startsWith("visual:");

export const isPaper = (path: string): boolean => /(^|\/)papers?\//i.test(path);

export function docTitle(path: string): string {
  if (isVisual(path)) return decodeURIComponent(path.split(":")[1]) || "Picture";
  const file = path.split("/").pop()!;
  return isPaper(path) ? file.replace(/(?!^)\.[a-z0-9]{1,5}$/i, "") : materialTitle(file);
}

export function docCommandsOff(docs: Docs | null, at: { session: boolean; panel: boolean; covered: boolean }): string[] {
  const { open = [], shown = null, expanded = false, lessonFront = false } = docs ?? {};
  const aside = expanded && lessonFront;
  const inFront = shown !== null && (at.panel || !at.session) && !aside;
  const usable = inFront && !at.covered;
  const nothingOpen = !at.session && open.length === 0;
  const off = {
    "expand-panel": nothingOpen || at.covered,
    "flip-panel": nothingOpen || (shown === null && !expanded) || (at.covered && !aside),
    "close-document": !inFront,
    "share-document": !usable,
    "zoom-in-document": !usable || !/\.pdf$/i.test(shown),
    "zoom-out-document": !usable || !/\.pdf$/i.test(shown),
    "zoom-fit-document": !usable || !/\.pdf$/i.test(shown),
  };
  return Object.entries(off).flatMap(([command, is]) => (is ? [command] : []));
}

export const sessionDocsKey = (folder: string, session: string | null, tab: string) => `session:${folder}#${session ?? tab}`;
export const workspaceDocsKey = (folder: string) => `workspace:${folder}`;

const NONE_OPEN: Docs = { open: [], shown: null, expanded: false, lessonFront: false };
const kept = keptUnder<Docs>("mg.docs", 200);

export function docsOf(key: string): Docs {
  const docs = kept.get(key) ?? NONE_OPEN;
  const open = docs.open.filter((doc) => !isVisual(doc.path));
  if (open.length === docs.open.length) return docs;
  return { ...docs, open, shown: open.some((doc) => doc.path === docs.shown) ? docs.shown : null };
}

export const keepDocs = (key: string, docs: Docs): void => kept.put(key, docs.open.length > 0 || docs.expanded ? docs : null);
export const moveDocs = kept.move;

const lookers = new Set<(folder: string) => void>();
export const tellLooked = (folder: string): void => lookers.forEach((looked) => looked(folder));
export function onLooked(looked: (folder: string) => void): () => void {
  lookers.add(looked);
  return () => void lookers.delete(looked);
}

export function withOpened(docs: Docs, path: string, page: number | null): Docs {
  const open = docs.open.some((doc) => doc.path === path)
    ? docs.open.map((doc) => (doc.path === path && page !== null ? { ...doc, page, scroll: 0 } : doc))
    : [...docs.open, { path, page: page ?? 1, zoom: "fit" as const, scroll: 0 }];
  return { ...docs, open, shown: path, lessonFront: false };
}

export function withClosed(docs: Docs, path: string): Docs {
  const at = docs.open.findIndex((doc) => doc.path === path);
  if (at === -1) return docs;
  const open = docs.open.filter((doc) => doc.path !== path);
  const shown = docs.shown === path ? (open[Math.min(at, open.length - 1)]?.path ?? null) : docs.shown;
  return open.length === 0 ? NONE_OPEN : { ...docs, open, shown };
}

export function withPlace(docs: Docs, path: string, change: Partial<OpenDoc>): Docs {
  return { ...docs, open: docs.open.map((doc) => (doc.path === path ? { ...doc, ...change } : doc)) };
}
