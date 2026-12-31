import { api } from "./bridge";
import { docCommandsOff, docsOf, NONE_OPEN, onDocs, sessionDocsKey, workspaceDocsKey, type Docs } from "./docs";
import { actionOf, type KeyAction } from "./prefs";
import { frontTab, goWorkspace, handles, press, saveOpen, spacePanel, tabTitle } from "./shell";
import { composing } from "./stable";
import { onChange, state } from "./state";
import type { MenuSpec } from "./types";
import { displayName } from "./words";

export function docsInFront(): Docs {
  const tab = frontTab();
  if (tab.kind === "session") return docsOf(sessionDocsKey(tab.folder, tab.session, tab.key));
  return tab.kind === "home" && tab.folder ? docsOf(workspaceDocsKey(tab.folder)) : NONE_OPEN;
}

function commandsOff(): string[] {
  const tab = frontTab();
  const inSession = tab.kind === "session";
  const folder = tab.kind === "settings" ? null : tab.folder;
  const lesson = state.lessons[tab.key];
  const off: Partial<Record<KeyAction | "look-back", boolean>> = {
    attach: !inSession,
    symbols: !inSession,
    model: !inSession,
    plan: !inSession,
    "look-back": true,
    "open-document": folder === null,
    "stop-reply": state.busy === null,
  };
  return [...Object.entries(off).flatMap(([command, is]) => (is ? [command] : [])), ...docCommandsOff(docsInFront(), { session: inSession, panel: state.panel, covered: lesson?.covered ?? false })];
}

function menuSpec(): MenuSpec {
  const tab = frontTab();
  const docs = docsInFront();
  const page = tab.kind === "session" ? "Lesson" : "Page";
  const filling = docs.expanded && !docs.lessonFront;
  return {
    workspaces: state.spaces.map((space) => ({ id: space.folder, title: displayName(space.name) })),
    tabs: state.tabs.map((each) => ({ id: each.key, title: tabTitle(each) })),
    disabled: commandsOff(),
    titles: {
      plan: state.panel ? "Hide Plan" : "Show Plan",
      "expand-panel": filling ? `Put the Panel Beside the ${page}` : "Expand Panel",
      "flip-panel": filling ? `Switch to the ${page}` : "Switch to the Document",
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
  const soon = () => {
    window.clearTimeout(timer);
    timer = window.setTimeout(tellWindow, 100);
  };
  soon();
  const quiet = [onChange(soon), onDocs(soon)];
  return () => quiet.forEach((stop) => stop());
}

export function onKey(event: KeyboardEvent): void {
  if (event.defaultPrevented || composing(event)) return;
  const tab = frontTab();
  const action = actionOf(event);
  const now = (act: () => void) => {
    event.preventDefault();
    act();
  };
  if (action) {
    if (state.overlay && action !== "commands") return;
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
  if (tab.kind !== "home" || !tab.folder) return;
  event.preventDefault();
  if (spacePanel.run?.("escape") !== true) goWorkspace(null);
}

