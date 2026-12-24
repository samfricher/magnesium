import { api, core, isDemo } from "./bridge";
import { wantGlass } from "./glass";
import { putOnLine } from "./lineWords";
import { checksAlone } from "./next";
import { applyPrefs, panelWidthKept, placeKey, savePrefs, type Prefs } from "./prefs";
import { keepKnown, knownOf, widenPanel } from "./space";
import { attempt, change, note, state, type HomeTab, type Tab } from "./state";
import type { AnswerPage, Pending, SessionHandle, SessionTab } from "./surface/Session";
import type { Account, Added, AgentEvent, MenuChoice, Payment, Permissions, Setup, Workspace } from "./types";
import { displayName } from "./words";

const NEW_TITLE = "New session";
const PAGES_QUIET_MS = 1500;
const SITTING_GAP_MS = 3 * 60 * 60 * 1000;
const SIGN_IN_MS = 15 * 60 * 1000;

export const handles: Record<string, SessionHandle> = {};
export const spacePanel: { run: ((command: string) => boolean) | null } = { run: null };
export let setupWait: Promise<Setup>;

let made = 0;
const newKey = () => `s${Date.now().toString(36)}${(made++).toString(36)}`;

const isHome = (tab: Tab): tab is HomeTab => tab.kind === "home";
const isSession = (tab: Tab): tab is SessionTab => tab.kind === "session";
const tabOf = (key: string) => state.tabs.find((tab) => tab.key === key);

export const frontTab = (): Tab => tabOf(state.active) ?? state.tabs[0];

export const folderName = (folder: string) => displayName(state.spaces.find((each) => each.folder === folder)?.name ?? folder.split("/").pop()!);

export function tabTitle(tab: Tab): string {
  if (tab.kind === "settings") return "Settings";
  if (tab.kind === "home") return tab.folder ? folderName(tab.folder) : "Home";
  return tab.title || NEW_TITLE;
}

export function mostRecent(spaces: Workspace[]): Workspace | undefined {
  const studied = spaces.filter((space) => space.latest);
  return studied.sort((a, b) => b.latest!.opened_ms - a.latest!.opened_ms)[0] ?? spaces[0];
}

export function prefer(more: Partial<Prefs>): void {
  change({ prefs: { ...state.prefs, ...more } });
  savePrefs(state.prefs);
  applyPrefs(state.prefs);
  wantGlass(state.prefs.glass);
}

async function loadSpaces(): Promise<void> {
  const spaces = await api.workspaces().catch(() => null);
  if (spaces) change({ spaces });
}

let pagesTimer: number | undefined;
let pagesOf: string | null | undefined;

function readPagesAgain(folder: string | null = null): void {
  window.clearTimeout(pagesTimer);
  pagesOf = undefined;
  void loadSpaces();
  if (folder === null || state.tabs.some((tab) => isHome(tab) && tab.folder === folder)) change({ readAgain: state.readAgain + 1 });
}

function readPagesSoon(folder: string | null): void {
  window.clearTimeout(pagesTimer);
  pagesOf = pagesOf === undefined || pagesOf === folder ? folder : null;
  pagesTimer = window.setTimeout(() => readPagesAgain(pagesOf), PAGES_QUIET_MS);
}

let lastHome = "";
let beforeSettings = "";

export function activate(key: string): void {
  const tab = tabOf(key);
  if (!tab) return;
  const moved = key !== state.active;
  change({ overlay: null, active: key });
  if (tab.kind !== "settings") beforeSettings = key;
  if (isSession(tab) && tab.session) void api.touchSession(tab.folder, tab.session).catch(() => {});
  if (!isHome(tab)) return;
  lastHome = key;
  if (moved) readPagesAgain();
}

function addTab(tab: Tab): void {
  const pages = state.tabs.filter((each) => each.kind !== "settings");
  change({ tabs: [...pages, tab, ...state.tabs.slice(pages.length)] });
  activate(tab.key);
}

const editTab = (key: string, more: Partial<HomeTab> | Partial<SessionTab>) =>
  change({ tabs: state.tabs.map((tab) => (tab.key === key ? ({ ...tab, ...more } as Tab) : tab)) });

export function showSpace(folder: string | null, into?: HomeTab): void {
  if (!into) return addTab({ key: newKey(), kind: "home", folder });
  editTab(into.key, { folder });
  activate(into.key);
}

export function goWorkspace(folder: string | null): void {
  const homes = state.tabs.filter(isHome);
  const open = folder !== null && homes.find((tab) => tab.folder === folder);
  if (!open) return showSpace(folder, homes.find((tab) => tab.key === state.active) ?? homes.find((tab) => tab.key === lastHome) ?? homes.at(-1));
  if (open.key !== state.active) activate(open.key);
}

function newTab(): void {
  const atHome = state.tabs.find((tab) => isHome(tab) && tab.folder === null);
  if (atHome) activate(atHome.key);
  else showSpace(null);
}

function addSession(folder: string, more: Partial<SessionTab> = {}): string {
  const key = newKey();
  addTab({ key, kind: "session", folder, session: null, title: NEW_TITLE, ...more });
  return key;
}

function folderInFront(): string | undefined {
  const tab = frontTab();
  return (tab.kind !== "settings" && tab.folder) || state.spaces[0]?.folder;
}

export function newSession(folder = folderInFront(), pending?: Pending): void {
  if (!folder) {
    goWorkspace(null);
    return note("Open a space first.");
  }
  const waiting = state.tabs.find((tab) => isSession(tab) && tab.folder === folder && !tab.session && !tab.pending && !handles[tab.key]?.state().live);
  if (waiting) {
    activate(waiting.key);
    if (pending?.kind === "start") void handles[waiting.key]?.start();
    if (pending?.kind === "checks") void handles[waiting.key]?.checks(pending.answer);
    return;
  }
  addSession(folder, { pending });
  void loadSpaces();
}

export function openSession(folder: string, session: string, title: string): void {
  const open = state.tabs.find((tab) => isSession(tab) && tab.folder === folder && tab.session === session);
  if (open) activate(open.key);
  else addSession(folder, { session, title });
}

export const handedIn = (folder: string, words: { shown: string; sent: string }, title: string) => addSession(folder, { title, pending: { kind: "paper", ...words } });

export function setNext(folder: string, words: string): void {
  const here = state.tabs.filter(isSession).filter((tab) => tab.folder === folder);
  const open = here.find((tab) => tab.key === state.live) ?? here.at(-1);
  const key = open?.key ?? addSession(folder);
  putOnLine(placeKey(folder, open?.session ?? null, key), words);
  if (open) activate(key);
  else void loadSpaces();
}

export async function closeTab(key: string): Promise<void> {
  if (!tabOf(key)) return;
  await handles[key]?.close();
  const at = state.tabs.findIndex((tab) => tab.key === key);
  if (at === -1) return;
  if (state.live === key) change({ live: null });
  onBusy(key, false);
  if (state.tabs.length === 1) return closeWindow();
  if (state.active === key) activate((state.tabs[at - 1] ?? state.tabs[at + 1]).key);
  change({ tabs: state.tabs.filter((tab) => tab.key !== key) });
  void loadSpaces();
}

export function openSettings(section: string | null = null): void {
  change({ section: { name: section, asked: state.section.asked + 1 } });
  if (tabOf("settings")) activate("settings");
  else addTab({ key: "settings", kind: "settings" });
}

function step(by: number): void {
  const at = state.tabs.findIndex((tab) => tab.key === state.active) + by + state.tabs.length;
  activate(state.tabs[at % state.tabs.length].key);
}

export function crumb(): { label: string; title: string; run: () => void } | null {
  const tab = frontTab();
  if (tab.kind === "home") return null;
  if (tab.kind === "session") return { label: folderName(tab.folder), title: `Back to ${folderName(tab.folder)}`, run: () => goWorkspace(tab.folder) };
  const before = tabOf(beforeSettings);
  return { label: before ? tabTitle(before) : "Home", title: "Close Settings   ⌘W", run: () => void closeTab("settings") };
}

export const pickFolder = () =>
  attempt(async () => {
    const path = await api.pickFolder();
    if (!path) return;
    await api.visitFolder(path);
    await loadSpaces();
    goWorkspace(path);
  });

export const newFolder = () =>
  attempt(async () => {
    const path = await api.pickNewFolder();
    if (!path) return;
    const { folder } = await api.newFolder(path);
    await loadSpaces();
    goWorkspace(folder);
  });

export const findFolders = () =>
  attempt(async () => {
    const added = await api.findFolders();
    note(added === 0 ? "No other space was found on this Mac." : `${added} ${added === 1 ? "space" : "spaces"} added.`);
    await loadSpaces();
  });

export const forgetFolder = (folder: string) =>
  attempt(async () => {
    await api.forgetFolder(folder);
    await loadSpaces();
    goWorkspace(null);
  });

export const addMaterial = (adding: () => Promise<Added>) =>
  attempt(async () => {
    (await adding()).lines.forEach(note);
    change({ readAgain: state.readAgain + 1 });
  });

async function justChecks(folder = folderInFront()): Promise<void> {
  if (!folder) return note("Open a space first.");
  const home = await api.home(folder).catch(() => null);
  if (home) keepKnown(folder, { home });
  if (home?.sitting) return note(`A paper is running in ${folderName(folder)}. Hand it in or end it first.`);
  if (checksAlone(home) === 0) return note(`No quick check is due in ${folderName(folder)} now.`);
  newSession(folder, { kind: "checks" });
}

const resize = (size: number) => prefer({ size: Math.max(12, Math.min(28, size)) });

const COMMANDS: Record<string, (arg?: string) => unknown> = {
  home: () => goWorkspace(null),
  "new-tab": newTab,
  go: (space) => space && goWorkspace(space),
  "open-workspace": pickFolder,
  "new-session": newSession,
  "just-checks": justChecks,
  "close-session": () => closeTab(state.active),
  settings: openSettings,
  about: () => openSettings("about"),
  "keys-help": () => openSettings("keys"),
  commands: () => change({ overlay: state.overlay?.kind === "commands" ? null : { kind: "commands" } }),
  plan: () => change({ panel: !state.panel }),
  bigger: () => resize(state.prefs.size + 1),
  smaller: () => resize(state.prefs.size - 1),
  "actual-size": () => resize(17),
  tab: (key) => key && activate(key),
  "previous-tab": () => step(-1),
  "next-tab": () => step(1),
  "stop-reply": () => state.live && handles[state.live]?.command("stop-reply"),
};

const IN_LESSON = ["attach", "photo", "look-back", "hint", "lost", "unknown", "symbols", "model"];

export function run(command: string, arg?: string | null): void {
  const tab = frontTab();
  if (command in COMMANDS) COMMANDS[command](arg ?? undefined);
  else if (isSession(tab)) handles[tab.key]?.command(command);
  else if (IN_LESSON.includes(command)) note("Open a session first.");
  else if (isHome(tab)) spacePanel.run?.(command);
}

const keptAccount = (account: Account) => state.setup && change({ setup: { ...state.setup, account } });

export async function checkAgain(): Promise<void> {
  change({ setup: await api.setup() });
  void loadSpaces();
}

export const signIn = () =>
  attempt(async () => {
    await api.signIn();
    if (state.signingIn) return;
    change({ signingIn: true });
    const until = Date.now() + SIGN_IN_MS;
    const timer = window.setInterval(async () => {
      if (Date.now() < until) keptAccount(await api.account());
      if (Date.now() < until && !state.setup?.account.signed_in) return;
      window.clearInterval(timer);
      change({ signingIn: false });
    }, 2000);
  });

export async function choosePayment(payment: Payment): Promise<void> {
  change({ setup: { ...state.setup!, payment } });
  keptAccount(await api.setPayment(payment));
}

export function choosePermissions(permissions: Permissions): void {
  change({ setup: { ...state.setup!, permissions } });
  void api.setPermissions(permissions).catch(() => {});
}

const keptFor = <Name extends "asking" | "taskOpen" | "answerPage">(name: Name) =>
  (key: string, now: (typeof state)[Name][string]) => {
    if (state[name][key] !== now) change({ [name]: { ...state[name], [key]: now } });
  };

export const onAsking = keptFor("asking");
export const onTaskChange = keptFor("taskOpen");
export const onAnswerPage: (key: string, page: AnswerPage) => void = keptFor("answerPage");

export function onBusy(key: string, busy: boolean): void {
  if (busy) change({ busy: key });
  else if (state.busy === key) change({ busy: null });
}

export function claim(key: string): void {
  const before = state.live;
  if (before && before !== key) {
    handles[before]?.release();
    onBusy(before, false);
  }
  change({ live: key });
}

export function register(key: string, handle: SessionHandle | null): void {
  if (handle) handles[key] = handle;
  else delete handles[key];
}

export function onSession(key: string, session: string): void {
  editTab(key, { session });
  void loadSpaces();
}

export const onTitle = (key: string, title: string) => editTab(key, { title });
export const onStarted = (key: string) => editTab(key, { pending: undefined });

export function onShowPanel(): void {
  change({ panel: true });
  widenPanel();
}

const CHANGES_PAGES = ["turn_ended", "marked", "plan_changed", "closing", "exited"];

function heard(event: AgentEvent): void {
  const tab = state.live ? tabOf(state.live) : undefined;
  if (state.live) handles[state.live]?.event(event);
  if (CHANGES_PAGES.includes(event.type)) readPagesSoon(tab?.kind === "session" ? tab.folder : null);
  if (event.type === "notice" && event.kind === "sign_in") void api.account().then(keptAccount, () => {});
}

const pressed: Record<string, number> = {};

export function press(command: string, arg?: string): void {
  pressed[command] = Date.now();
  run(command, arg);
}

function chosen({ command, arg }: MenuChoice): void {
  if (Date.now() - (pressed[command] ?? 0) >= 400) run(command, arg);
}

function dropped(paths: string[]): void {
  const tab = frontTab();
  if (isSession(tab)) return handles[tab.key]?.drop(paths);
  const folder = isHome(tab) && tab.folder;
  if (!folder) note("Open a space, then drop its files on its page.");
  else if (knownOf(folder).home?.sitting) note("While a paper runs, nothing is added to the material. Your working goes in when you hand the paper in.");
  else void addMaterial(() => api.addMaterial(paths, folder));
}

type Saved = { tabs: Tab[]; active: number; panel: boolean; seen_ms: number };

let savedAs = "";
let leaving = false;

export function saveOpen(): void {
  const tabs = state.tabs.map((tab) => (isSession(tab) ? { ...tab, pending: undefined } : tab));
  const open = { tabs, active: tabs.findIndex((tab) => tab.key === state.active), panel: state.panel };
  const as = JSON.stringify(open);
  if (leaving || as === savedAs) return;
  savedAs = as;
  void api.setWindowState({ ...open, seen_ms: Date.now() }).catch(() => {});
}

async function closeWindow(): Promise<void> {
  leaving = true;
  if (!isDemo) await api.setWindowState({ tabs: [], active: 0, panel: state.panel, seen_ms: Date.now() }).catch(() => {});
  await api.closeWindow().catch(() => (leaving = false));
}

function restore(saved: Saved, asked: string | null): void {
  const recently = Date.now() - saved.seen_ms < SITTING_GAP_MS;
  const listed = (folder: string | null) => state.spaces.some((space) => space.folder === folder);
  const tabs: Tab[] = [];
  let front: Tab | undefined;
  saved.tabs.forEach((tab, at) => {
    if (tab.kind === "settings") tabs.push(tab);
    else if (tab.kind === "session") {
      if (tab.session && listed(tab.folder)) tabs.push(tab);
    } else if (recently || !tabs.some(isHome)) tabs.push({ key: newKey(), kind: "home", folder: recently && listed(tab.folder) ? tab.folder : null });
    if (at <= saved.active) front = tabs.at(-1);
  });
  if (!recently || asked !== null || tabs.length === 0) {
    let home = tabs.find((tab) => isHome(tab) && tab.folder === asked) ?? (asked === null ? undefined : tabs.find(isHome));
    if (!home) tabs.unshift((home = { key: newKey(), kind: "home", folder: null }));
    front = Object.assign(home, { folder: asked });
  }
  front ??= tabs[0];
  if (isHome(front)) lastHome = front.key;
  beforeSettings = front.kind === "settings" ? (tabs.find(isHome)?.key ?? "") : front.key;
  change({ tabs, active: front.key, panel: saved.panel });
}

export async function start(): Promise<void> {
  applyPrefs(state.prefs);
  await core();
  wantGlass(state.prefs.glass);
  setupWait = api.setup();
  void api.about().then((about) => change({ about }), () => {});
  void api.onDrop(dropped, (dragging) => change({ dragging }));
  const [asked, saved, spaces] = await Promise.all([
    api.initialFolder(),
    api.windowState().catch(() => null) as Promise<Saved | null>,
    api.workspaces().catch(() => []),
    api.onEvent(heard),
    api.onMenu(chosen),
  ]);
  change({ spaces, panelWidth: panelWidthKept() });
  restore(saved ?? { tabs: [], active: 0, panel: false, seen_ms: 0 }, asked);
  if (asked) void api.visitFolder(asked).then(loadSpaces, () => {});
  void setupWait.then((setup) => change({ setup }));
}
