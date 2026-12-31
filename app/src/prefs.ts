import { useSyncExternalStore } from "react";

import { NO_ANSWER, NO_DRAFT, type AnswerDraft, type Draft, type Sent } from "./draft";
import { keptUnder, readJson, writeJson } from "./kept";
import type { Memory } from "./lesson";

export const KEYS = [
  ["home", "Home", "cmd+1"],
  ["new-tab", "New tab", "cmd+t"],
  ["new-session", "New session", "cmd+n"],
  ["open-workspace", "Open a folder", "cmd+o"],
  ["close-session", "Close session", "cmd+w"],
  ["attach", "Attach a photo or PDF", "cmd+u"],
  ["plan", "Show or hide the plan", "cmd+p"],
  ["expand-panel", "Expand panel", "cmd+shift+e"],
  ["flip-panel", "Switch to the document", "cmd+\\"],
  ["open-document", "Open document", "cmd+shift+o"],
  ["close-document", "Close document", "cmd+shift+w"],
  ["zoom-in-document", "Zoom in on the document", "cmd+alt+="],
  ["zoom-out-document", "Zoom out of the document", "cmd+alt+-"],
  ["zoom-fit-document", "Fit the document to the panel", "none"],
  ["share-document", "Share document", "none"],
  ["settings", "Settings", "cmd+,"],
  ["commands", "Command menu", "cmd+k"],
  ["symbols", "Symbols", "cmd+shift+m"],
  ["model", "Model and effort", "cmd+shift+j"],
  ["stop-reply", "Stop the reply", "cmd+."],
  ["bigger", "Bigger text", "cmd+="],
  ["smaller", "Smaller text", "cmd+-"],
  ["actual-size", "Actual size", "cmd+0"],
] as const;

export type KeyAction = (typeof KEYS)[number][0];

export type Prefs = {
  size: number;
  measure: number;
  scheme: "system" | "light" | "dark";
  hints: boolean;
};

export const DEFAULTS: Prefs = { size: 17, measure: 66, scheme: "system", hints: true };

const PREFS = "mg.prefs.2";

export const loadPrefs = (): Prefs => ({ ...DEFAULTS, ...readJson<Partial<Prefs>>(PREFS) });
export const savePrefs = (prefs: Prefs): void => writeJson(PREFS, prefs);

export function applyPrefs(prefs: Prefs): void {
  const root = document.documentElement;
  const measure = (prefs.measure * 0.47).toFixed(2);
  root.style.setProperty("--size", `${prefs.size}px`);
  root.style.setProperty("--measure", `${measure}em`);
  root.style.setProperty("--measure-rem", `${measure}rem`);
  root.dataset.hints = prefs.hints ? "on" : "off";
  if (prefs.scheme === "system") delete root.dataset.scheme;
  else root.dataset.scheme = prefs.scheme;
}

type Press = { key: string; code: string; metaKey: boolean; ctrlKey: boolean; altKey: boolean; shiftKey: boolean };

const modsOf = (event: Press) => [event.metaKey && "cmd", event.ctrlKey && "ctrl", event.altKey && "alt", event.shiftKey && "shift"].filter((mod) => mod !== false);
const letterOf = (event: Press) => /^(?:Key|Digit)(\w)$/.exec(event.code)?.[1]?.toLowerCase();

export function actionOf(event: Press): KeyAction | null {
  const pressed = [event.key.toLowerCase(), letterOf(event)].map((key) => [...modsOf(event), key].join("+"));
  return KEYS.find(([, , combo]) => pressed.includes(combo))?.[0] ?? null;
}

const MODS = { alt: "⌥", shift: "⇧", cmd: "⌘" };

export function keyName(combo: string): string {
  if (combo === "none") return "";
  const [, mods = "", key = ""] = /^((?:\w+\+)*)(.+)$/.exec(combo) ?? [];
  return `${Object.entries(MODS).map(([mod, mark]) => (mods.includes(mod) ? mark : "")).join("")}${key.toUpperCase()}`;
}

export const keyFor = (action: KeyAction): string => keyName(KEYS.find(([each]) => each === action)?.[2] ?? "none");

const PANEL = "mg.panel";

export function panelWidthKept(): number {
  const usual = Math.round(15.5 * parseFloat(getComputedStyle(document.documentElement).fontSize));
  return readJson<{ width: number }>(PANEL)?.width ?? usual;
}

export const keepPanelWidth = (width: number): void => writeJson(PANEL, { width });

export type Reader = { fromFoot: number; words: { ms: number; at: number; y: number } | null };

export type Place = Reader & {
  line: Draft;
  answer: AnswerDraft;
  sent: Sent | null;
  memory: Memory | null;
};

const places = keptUnder<Place>("mg.place", 200, { line: NO_DRAFT, answer: NO_ANSWER, sent: null, fromFoot: 0, words: null, memory: null });

export const placeKey = (folder: string, session: string | null, tab: string) => `${folder}#${session ?? tab}`;
export const { get: placeOf, keep: keepPlace, move: movePlace, flush: flushPlaces } = places;
export const usePlaced = <Part extends keyof Place>(key: string, part: Part): Place[Part] => useSyncExternalStore(places.listen, () => places.get(key)[part]);
