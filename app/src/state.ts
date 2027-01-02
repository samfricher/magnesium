import { useSyncExternalStore } from "react";

import type { Known } from "./space";
import { loadPrefs } from "./prefs";
import type { SessionTab } from "./surface/Session";
import type { About, Added, Provider, Setup, Workspace } from "./types";
import { withoutPaths } from "./words";

export type HomeTab = { key: string; kind: "home"; folder: string | null };
export type Tab = HomeTab | SessionTab | { key: "settings"; kind: "settings" };

type Overlay = { kind: "commands" } | { kind: "document" } | { kind: "paste"; folder: string };

export type Checking = Added & { folder: string; lesson?: string };

export type LessonNow = { open: boolean; begun: boolean; asking: boolean; covered: boolean };

export type Saved = { tabs: Tab[]; active: number; panel: boolean; checking?: Checking[]; seen_ms: number };

type State = {
  setup: Setup | null;
  about: About | null;
  prefs: ReturnType<typeof loadPrefs>;
  spaces: Workspace[];
  known: Record<string, Known>;
  tabs: Tab[];
  active: string;
  live: string | null;
  busy: string | null;
  lessons: Record<string, LessonNow | undefined>;
  panel: boolean;
  panelWidth: number;
  overlay: Overlay | null;
  notes: string[];
  checkingAccount: Provider | null;
  signingIn: Provider | null;
  dragging: boolean;
  section: { name: string | null; asked: number };
  readAgain: number;
  checking: Checking[];
  drawn: boolean;
};

export const state: State = {
  setup: null,
  about: null,
  prefs: loadPrefs(),
  spaces: [],
  known: {},
  tabs: [],
  active: "",
  live: null,
  busy: null,
  lessons: {},
  panel: false,
  panelWidth: 0,
  overlay: null,
  notes: [],
  checkingAccount: null,
  signingIn: null,
  dragging: false,
  section: { name: null, asked: 0 },
  readAgain: 0,
  checking: [],
  drawn: false,
};

const listeners = new Set<() => void>();
let version = 0;

export function onChange(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

export function change(more: Partial<State> = {}): void {
  Object.assign(state, more);
  version += 1;
  listeners.forEach((listener) => listener());
}

export function useShell(): State {
  useSyncExternalStore(onChange, () => version);
  return state;
}

export function note(said: unknown): void {
  const text = withoutPaths(String(said).replace(/^Error: /, ""));
  change({ notes: [...state.notes.filter((each) => each !== text), text].slice(-3) });
}

export async function attempt(work: () => Promise<unknown>): Promise<void> {
  try {
    await work();
  } catch (problem) {
    note(problem);
  }
}
