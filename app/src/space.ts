import { api } from "./bridge";
import { docsOf, fitPanelWidth, keepDocs, withOpened, workspaceDocsKey } from "./docs";
import { keepPanelWidth } from "./prefs";
import { sourceRef } from "./sources";
import { change, note, state } from "./state";
import type { CourseMap, Home, LessonInfo, Materials, NoMap } from "./types";

export type Part = "work" | "papers" | "material" | "requests";

export type Known = {
  sessions?: LessonInfo[];
  home?: Home | null;
  materials?: Materials | "unread";
  map?: CourseMap | NoMap | "unread";
  target?: string;
  parts?: Part[];
};

const NOTHING: Known = {};

export const knownOf = (folder: string): Known => state.known[folder] ?? NOTHING;

export function keepKnown(folder: string, fresh: Known): void {
  change({ known: { ...state.known, [folder]: { ...knownOf(folder), ...fresh } } });
}

export async function readSessions(folder: string): Promise<void> {
  const sessions = await api.lessons(folder).catch(() => knownOf(folder).sessions ?? []);
  keepKnown(folder, { sessions });
}

export async function readHome(folder: string, visit = false): Promise<void> {
  const home = await (visit ? api.visitFolder(folder) : api.home(folder)).catch(() => knownOf(folder).home ?? null);
  keepKnown(folder, { home });
}

export async function readMaterials(folder: string): Promise<void> {
  const materials = await api.materialList(folder).catch(() => "unread" as const);
  keepKnown(folder, { materials });
}

export async function readMap(folder: string, target = knownOf(folder).target): Promise<void> {
  keepKnown(folder, { target });
  const map = await api.courseMap(folder, target ?? null).catch(() => "unread" as const);
  if (knownOf(folder).target === target) keepKnown(folder, { map });
}

export function openBeside(folder: string, path: string, page: number | null = null): void {
  if (!sourceRef(path)) return note("PDFs, notes and pictures open beside the page; this kind of file stays in the folder.");
  const key = workspaceDocsKey(folder);
  keepDocs(key, withOpened(docsOf(key), path, page));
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
