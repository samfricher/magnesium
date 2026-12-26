import { askAhead, mapOf, take } from "./ahead";
import { api } from "./bridge";
import { docsOf, fitPanelWidth, keepDocs, withOpened, workspaceDocsKey, type Docs } from "./docs";
import { keepPanelWidth } from "./prefs";
import { sourceRef } from "./sources";
import { change, note, state } from "./state";
import type { CourseMap, Home, LessonInfo, Materials } from "./types";

export type Known = {
  sessions?: LessonInfo[];
  home?: Home | null;
  materials?: Materials | "none";
  map?: CourseMap | null;
  mapFailed?: boolean;
  parts?: string[];
};

const NOTHING: Known = {};

export const knownOf = (folder: string): Known => state.known[folder] ?? NOTHING;

export function keepKnown(folder: string, fresh: Known): void {
  change({ known: { ...state.known, [folder]: { ...knownOf(folder), ...fresh } } });
}

const reading = new Map<string, Promise<void>>();

function once(key: string, work: () => Promise<void>): Promise<void> {
  const going = reading.get(key) ?? work().finally(() => reading.delete(key));
  reading.set(key, going);
  return going;
}

export const readSessions = (folder: string) =>
  once(`sessions:${folder}`, async () => {
    const sessions = await api.lessons(folder).catch(() => knownOf(folder).sessions ?? []);
    sessionsReadAt.set(folder, Date.now());
    keepKnown(folder, { sessions });
  });

export const readHome = (folder: string, visit = false) =>
  once(`home:${folder}`, async () => {
    const home = await (visit ? api.visitFolder(folder) : api.home(folder)).catch(() => knownOf(folder).home ?? null);
    keepKnown(folder, { home });
  });

export const readMaterials = (folder: string) =>
  once(`materials:${folder}`, async () => {
    const materials = await api.materialList(folder).catch(() => "none" as const);
    keepKnown(folder, { materials });
  });

const mapReads = new Map<string, number>();

const pickedTargets = new Map<string, string>();

export function readMap(folder: string): Promise<void> {
  const target = pickedTargets.get(folder) ?? null;
  return once(`map:${folder}:${target}`, async () => {
    const mine = (mapReads.get(folder) ?? 0) + 1;
    mapReads.set(folder, mine);
    const fresh = await take(mapOf(folder, target)).then((map): Known => ({ map, mapFailed: false }), (): Known => ({ mapFailed: true }));
    if (mapReads.get(folder) === mine) keepKnown(folder, fresh);
  });
}

export const askMapAhead = (folder: string) => askAhead(mapOf(folder, pickedTargets.get(folder) ?? null));

export function pickTarget(folder: string, target: string): Promise<void> {
  pickedTargets.set(folder, target);
  return readMap(folder);
}

const sessionsReadAt = new Map<string, number>();

export function readAheadSpace(folder: string): void {
  if (Date.now() - (sessionsReadAt.get(folder) ?? 0) > 4000) void readSessions(folder);
}

export const docsBeside = (folder: string): Docs => docsOf(workspaceDocsKey(folder));

export function setDocsBeside(folder: string, docs: Docs): void {
  keepDocs(workspaceDocsKey(folder), docs);
  change();
}

export function openBeside(folder: string, path: string, page: number | null = null): void {
  if (!sourceRef(path)) return note("PDFs, notes and pictures open beside the page; this kind of file stays in the folder.");
  setDocsBeside(folder, withOpened(docsBeside(folder), path, page));
  change({ wentTo: state.wentTo + 1 });
  widenPanel();
}

export const onPanelWidth = (width: number): void => {
  change({ panelWidth: fitPanelWidth(width) });
  keepPanelWidth(state.panelWidth);
};

export function widenPanel(): void {
  const half = window.innerWidth * 0.5;
  if (fitPanelWidth(state.panelWidth) < half) onPanelWidth(half);
}
