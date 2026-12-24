import { api, isDemo } from "./bridge";
import { docCommandsOff, type Docs } from "./docs";
import { checksAlone } from "./next";
import { actionOf, type KeyAction } from "./prefs";
import { frontTab, goWorkspace, handles, mostRecent, press, saveOpen, spacePanel, tabTitle } from "./shell";
import { docsBeside, knownOf } from "./space";
import { onChange, state } from "./state";
import type { MenuSpec } from "./types";
import { displayName } from "./words";

export function docsInFront(): Docs | null {
  const tab = frontTab();
  if (tab.kind === "session") return handles[tab.key]?.docs() ?? null;
  return tab.kind === "home" && tab.folder ? docsBeside(tab.folder) : null;
}

function commandsOff(): string[] {
  const tab = frontTab();
  const inSession = tab.kind === "session";
  const folder = tab.kind === "settings" ? null : tab.folder;
  const about = folder ?? mostRecent(state.spaces)?.folder;
  const off: Partial<Record<KeyAction, boolean>> = {
    attach: !inSession,
    symbols: !inSession,
    model: !inSession,
    plan: !inSession,
    hint: !inSession || !state.taskOpen[tab.key],
    lost: !inSession || !state.taskOpen[tab.key],
    unknown: !inSession || !state.taskOpen[tab.key],
    "look-back": !inSession || !state.answerPage[tab.key],
    "open-document": folder === null,
    "stop-reply": state.busy === null,
    "just-checks": !about || (knownOf(about).home && checksAlone(knownOf(about).home!) === 0) || false,
  };
  const covered = inSession && (handles[tab.key]?.docCovered() ?? false);
  return [...Object.keys(off).filter((command) => off[command as KeyAction]), ...docCommandsOff(docsInFront(), { session: inSession, panel: state.panel, covered })];
}

function menuSpec(): MenuSpec {
  const tab = frontTab();
  const docs = docsInFront();
  const page = tab.kind === "session" ? "Lesson" : "Page";
  const filling = docs !== null && docs.expanded && !docs.lessonFront;
  return {
    keys: state.prefs.keys,
    workspaces: state.spaces.map((space) => ({ id: space.folder, title: displayName(space.name) })),
    tabs: state.tabs.map((each) => ({ id: each.key, title: tabTitle(each) })),
    disabled: commandsOff(),
    titles: {
      plan: state.panel ? "Hide Plan" : "Show Plan",
      "expand-panel": filling ? `Put the Panel Beside the ${page}` : "Expand Panel",
      "flip-panel": filling ? `Switch to the ${page}` : "Switch to the Document",
      "look-back": state.answerPage[tab.key] === "open" ? "Hide the Lesson" : "Show the Lesson",
      ...(tab.kind !== "session" && { "close-session": tab.kind === "settings" ? "Close Settings" : "Close Tab" }),
    },
  };
}

let menuNow = "";
let timer: number | undefined;

function tellWindow(): void {
  saveOpen();
  const spec = menuSpec();
  if (JSON.stringify(spec) === menuNow) return;
  menuNow = JSON.stringify(spec);
  void api.setMenu(spec).catch(() => {});
}

export function keepWindowTold(): () => void {
  if (isDemo) return () => {};
  const soon = () => {
    window.clearTimeout(timer);
    timer = window.setTimeout(tellWindow, 100);
  };
  soon();
  return onChange(soon);
}

export function onKey(event: KeyboardEvent): void {
  if (event.defaultPrevented || event.isComposing || event.keyCode === 229) return;
  const tab = frontTab();
  const action = actionOf(event, state.prefs.keys);
  const now = (act: () => void) => {
    event.preventDefault();
    act();
  };
  if (action) {
    if (state.overlay && action !== "commands") return;
    if (action === "look-back" && !handles[tab.key]?.answerPage()) return;
    return now(() => press(action));
  }
  if (state.overlay) return;
  if (event.metaKey && !event.ctrlKey && !event.altKey) {
    const at = /^[1-9]$/.test(event.key) && !event.shiftKey ? state.tabs[Number(event.key) - 1] : undefined;
    if (at) now(() => press("tab", at.key));
    else if (event.shiftKey && event.code === "BracketLeft") now(() => press("previous-tab"));
    else if (event.shiftKey && event.code === "BracketRight") now(() => press("next-tab"));
  }
  if (event.key !== "Escape") return;
  if (tab.kind === "session" && handles[tab.key]?.escape()) event.preventDefault();
  if (tab.kind === "home" && tab.folder) now(() => spacePanel.run?.("escape") || goWorkspace(null));
}

