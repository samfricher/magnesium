import { NO_DRAFT, type Draft, type Sent } from "./draft";
import { keptUnder, readJson, writeJson } from "./kept";

export const KEYS = [
  ["home", "Home", "cmd+1"],
  ["new-tab", "New tab", "cmd+t"],
  ["new-session", "New session", "cmd+n"],
  ["just-checks", "Just the quick checks", "cmd+shift+n"],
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
  ["hint", "Hint", "cmd+shift+h"],
  ["lost", "I’m lost", "cmd+shift+l"],
  ["unknown", "I don’t know", "cmd+shift+d"],
  ["look-back", "Show or hide the lesson", "cmd+arrowup"],
  ["symbols", "Symbols", "cmd+shift+m"],
  ["model", "Model and effort", "cmd+shift+j"],
  ["stop-reply", "Stop the reply", "cmd+."],
  ["bigger", "Bigger text", "cmd+="],
  ["smaller", "Smaller text", "cmd+-"],
  ["actual-size", "Actual size", "cmd+0"],
] as const;

export type KeyAction = (typeof KEYS)[number][0];
export type MathsWay = "plain" | "built";

export type Prefs = {
  size: number;
  measure: number;
  scheme: "system" | "light" | "dark";
  hints: boolean;
  maths: MathsWay;
  answer: "card" | "line";
};

export const DEFAULTS: Prefs = { size: 17, measure: 66, scheme: "system", hints: true, maths: "built", answer: "card" };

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
  root.dataset.maths = prefs.maths;
  if (prefs.scheme === "system") delete root.dataset.scheme;
  else root.dataset.scheme = prefs.scheme;
}

type Press = { key: string; code: string; metaKey: boolean; ctrlKey: boolean; altKey: boolean; shiftKey: boolean };

const modsOf = (event: Press) => [event.metaKey && "cmd", event.ctrlKey && "ctrl", event.altKey && "alt", event.shiftKey && "shift"].filter((mod) => mod !== false);
const keyOf = (event: Press) => (event.key === " " ? "space" : event.key.toLowerCase());
const letterOf = (event: Press) => /^(?:Key|Digit)(\w)$/.exec(event.code)?.[1].toLowerCase();

export function actionOf(event: Press): KeyAction | null {
  const pressed = [keyOf(event), letterOf(event)].map((key) => [...modsOf(event), key].join("+"));
  return KEYS.find(([, , combo]) => pressed.includes(combo))?.[0] ?? null;
}

const MODS = [["ctrl", "⌃"], ["alt", "⌥"], ["shift", "⇧"], ["cmd", "⌘"]];
const KEY_NAMES: Record<string, string> = { arrowup: "↑", arrowdown: "↓", arrowleft: "←", arrowright: "→", enter: "↩", escape: "esc", backspace: "⌫", space: "Space", tab: "⇥" };

export function keyName(combo: string): string {
  if (combo === "none") return "";
  const [, mods, key] = /^((?:\w+\+)*)(.+)$/.exec(combo)!;
  return `${MODS.map(([mod, mark]) => (mods.includes(mod) ? mark : "")).join("")}${KEY_NAMES[key] ?? key.toUpperCase()}`;
}

export const keyFor = (action: KeyAction): string => keyName(KEYS.find(([each]) => each === action)![2]);

const PANEL = "mg.panel";

export function panelWidthKept(): number {
  const usual = Math.round(15.5 * parseFloat(getComputedStyle(document.documentElement).fontSize));
  return readJson<{ width: number }>(PANEL)?.width ?? usual;
}

export const keepPanelWidth = (width: number): void => writeJson(PANEL, { width });

export type Memory = { task: string; on: boolean; seen: boolean; opened?: boolean };

export type Place = {
  line: Draft;
  answer: Draft;
  sent: Sent | null;
  fromFoot: number;
  inLesson: boolean;
  memory: Memory | null;
  seenMs: number;
};

const BLANK: Place = { line: NO_DRAFT, answer: NO_DRAFT, sent: null, fromFoot: 0, inLesson: false, memory: null, seenMs: 0 };

const places = keptUnder<Place>("mg.place", 200);

export const placeKey = (folder: string, session: string | null, tab: string) => `${folder}#${session ?? tab}`;
export const placeOf = (key: string): Place => ({ ...BLANK, ...places.get(key) });
export const keepPlace = (key: string, change: Partial<Place>): void => places.put(key, { ...placeOf(key), ...change });
export const movePlace = places.move;
export const flushPlaces = places.flush;

const changes = keptUnder<{ change: unknown }>("mg.changes", 300);

const changeKey = (session: string, learner: string, tutor: string) => `${session}\u241f${learner.trim()}\u241f${tutor.replace(/\s+/g, " ").trim().slice(0, 80)}`;

export const keepChange = (session: string, learner: string, tutor: string, change: unknown): void => changes.put(changeKey(session, learner, tutor), { change });
export const changesOf = (session: string) => (learner: string, tutor: string): unknown => changes.get(changeKey(session, learner, tutor))?.change ?? null;
