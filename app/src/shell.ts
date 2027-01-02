import { api } from "./bridge";
import { moveDocs, sessionDocsKey } from "./docs";
import { NO_DRAFT, together } from "./draft";
import { applyPrefs, keepPlace, movePlace, panelWidthKept, placeKey, placeOf, savePrefs, type Prefs } from "./prefs";
import { widenPanel } from "./space";
import { attempt, change, note, state, type Checking, type HomeTab, type LessonNow, type Saved, type Tab } from "./state";
import type { SessionHandle, SessionTab } from "./surface/Session";
import type { Account, Added, AgentEvent, MenuChoice, Payment, Permissions, Provider, Setup, Workspace } from "./types";
import { displayName, fileName } from "./words";

const NEW_TITLE = "New session";
const PAGES_QUIET_MS = 1500;
const SITTING_GAP_MS = 3 * 60 * 60 * 1000;
const SIGN_IN_MS = 15 * 60 * 1000;
const LINES_IN_A_LESSON = 2;

export const handles: Record<string, SessionHandle> = {};
export const spacePanel: { run: ((command: string) => boolean) | null } = { run: null };
export let setupWait: Promise<Setup>;

let made = 0;
const newKey = () => `s${Date.now().toString(36)}${(made++).toString(36)}`;

const isHome = (tab: Tab): tab is HomeTab => tab.kind === "home";
const isSession = (tab: Tab): tab is SessionTab => tab.kind === "session";
const tabOf = (key: string) => state.tabs.find((tab) => tab.key === key);

export const frontTab = (): Tab => tabOf(state.active) ?? state.tabs[0] ?? { key: "", kind: "home", folder: null };

export const folderName = (folder: string) => displayName(state.spaces.find((each) => each.folder === folder)?.name ?? fileName(folder));

export function tabTitle(tab: Tab): string {
  if (tab.kind === "settings") return "Settings";
  if (tab.kind === "home") return tab.folder ? folderName(tab.folder) : "Home";
  return tab.title || (tab.session ? "A session" : NEW_TITLE);
}

const studiedMs = (space: Workspace) => space.latest?.opened_ms ?? 0;
export const mostRecent = (spaces: Workspace[]): Workspace | undefined => [...spaces].sort((a, b) => studiedMs(b) - studiedMs(a))[0];

export function prefer(more: Partial<Prefs>): void {
  change({ prefs: { ...state.prefs, ...more } });
  savePrefs(state.prefs);
  applyPrefs(state.prefs);
}

async function loadSpaces(): Promise<void> {
  const spaces = await api.workspaces().catch(() => null);
  if (spaces) change({ spaces });
}

let pagesTimer: number | undefined;

function readPagesSoon(): void {
  window.clearTimeout(pagesTimer);
  pagesTimer = window.setTimeout(() => {
    void loadSpaces();
    change({ readAgain: state.readAgain + 1 });
  }, PAGES_QUIET_MS);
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
  if (moved) void loadSpaces();
}

function addTab(tab: Tab): void {
  const pages = state.tabs.filter((each) => each.kind !== "settings");
  change({ tabs: [...pages, tab, ...state.tabs.slice(pages.length)] });
  activate(tab.key);
}

const swapTab = (was: Tab, now: Tab) => change({ tabs: state.tabs.map((tab) => (tab === was ? now : tab)) });

function editSession(key: string, more: Partial<SessionTab>): void {
  const tab = tabOf(key);
  if (tab && isSession(tab)) swapTab(tab, { ...tab, ...more });
}

export function showSpace(folder: string | null, into?: HomeTab): void {
  if (!into) return addTab({ key: newKey(), kind: "home", folder });
  swapTab(into, { ...into, folder });
  activate(into.key);
}

export function goWorkspace(folder: string | null): void {
  const homes = state.tabs.filter(isHome);
  const open = folder === null ? undefined : homes.find((tab) => tab.folder === folder);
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
  return (tab.kind === "settings" ? null : tab.folder) ?? state.spaces[0]?.folder;
}

export function newSession(folder = folderInFront()): void {
  if (!folder) {
    goWorkspace(null);
    return note("Open a space first.");
  }
  const waiting = state.tabs.find((tab) => isSession(tab) && tab.folder === folder && !tab.session && !state.lessons[tab.key]?.begun);
  if (waiting) return activate(waiting.key);
  addSession(folder);
  void loadSpaces();
}

export function openSession(folder: string, session: string, title: string | null): void {
  const open = state.tabs.find((tab) => isSession(tab) && tab.folder === folder && tab.session === session);
  if (open) activate(open.key);
  else addSession(folder, { session, title: title ?? "" });
}

export function setNext(folder: string, words: string): void {
  const here = state.tabs.filter(isSession).filter((tab) => tab.folder === folder);
  const open = here.find((tab) => tab.key === state.live) ?? here.at(-1);
  const key = open?.key ?? addSession(folder);
  const place = placeKey(folder, open?.session ?? null, key);
  keepPlace(place, { line: together(placeOf(place).line, { ...NO_DRAFT, text: words }) });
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
  const back = key === "settings" ? tabOf(beforeSettings) : undefined;
  const next = back ?? state.tabs[at - 1] ?? state.tabs[at + 1];
  if (state.active === key && next) activate(next.key);
  change({ tabs: state.tabs.filter((tab) => tab.key !== key) });
  void loadSpaces();
}

export function openSettings(section: string | null = null): void {
  change({ section: { name: section, asked: state.section.asked + 1 } });
  if (tabOf("settings")) activate("settings");
  else addTab({ key: "settings", kind: "settings" });
}

function step(by: number): void {
  const at = state.tabs.findIndex((tab) => tab.key === state.active) + by;
  const next = state.tabs.at(at % state.tabs.length);
  if (next) activate(next.key);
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

const noteIn = (lesson = "") => handles[lesson]?.note ?? note;

let lastSearch: Promise<Added | null> = Promise.resolve(null);

async function hearFromSearch(added: Checking): Promise<void> {
  const { folder, lesson, said, problems, to_search } = added;
  change({ checking: [...state.checking, added] });
  lastSearch = lastSearch.then(() => api.searchSays(to_search, folder)).catch(() => null);
  const search = await lastSearch;
  change({ checking: state.checking.filter((each) => each !== added) });
  if (!search || search.said.length + search.problems.length === 0) return;
  [...said, ...search.said, ...search.problems, ...problems].forEach(noteIn(lesson));
  const front = frontTab();
  if (isSession(front) && front.folder === folder && front.key !== lesson) search.problems.slice(-LINES_IN_A_LESSON).forEach(noteIn(front.key));
}

export async function addMaterial(folder: string, adding: () => Promise<Added>, lesson?: string): Promise<void> {
  try {
    const added = await adding();
    [...added.said, ...added.problems].forEach(noteIn(lesson));
    change({ readAgain: state.readAgain + 1 });
    if (added.to_search.length > 0) void hearFromSearch({ ...added, folder, lesson });
  } catch (problem) {
    noteIn(lesson)(String(problem));
  }
}

const resize = (size: number) => prefer({ size: Math.max(12, Math.min(28, size)) });

const COMMANDS: Record<string, (arg?: string) => unknown> = {
  home: () => goWorkspace(null),
  "new-tab": newTab,
  go: (space) => space && goWorkspace(space),
  "open-workspace": pickFolder,
  "new-session": newSession,
  "close-session": () => closeTab(state.active),
  settings: openSettings,
  about: () => openSettings("about"),
  "keys-help": () => openSettings("keys"),
  commands: () => change({ overlay: state.overlay?.kind === "commands" ? null : { kind: "commands" } }),
  plan: () => change({ panel: !state.panel, overlay: null }),
  bigger: () => resize(state.prefs.size + 1),
  smaller: () => resize(state.prefs.size - 1),
  "actual-size": () => resize(17),
  tab: (key) => key && activate(key),
  "previous-tab": () => step(-1),
  "next-tab": () => step(1),
  "stop-reply": () => state.live && handles[state.live]?.command("stop-reply"),
};

const IN_LESSON = ["attach", "symbols", "model"];

export function run(command: string, arg?: string | null): void {
  const tab = frontTab();
  const own = COMMANDS[command];
  if (own) own(arg ?? undefined);
  else if (isSession(tab)) handles[tab.key]?.command(command);
  else if (IN_LESSON.includes(command)) note("Open a session first.");
  else if (isHome(tab)) spacePanel.run?.(command);
}

const keepSetup = (more: Partial<Setup>) => state.setup && change({ setup: { ...state.setup, ...more } });
const keptAccount = (provider: Provider, account: Account) => {
  const setup = state.setup;
  if (setup) keepSetup({ accounts: {...setup.accounts, [provider]: account} });
};

export async function checkAgain(): Promise<void> {
  change({ setup: await api.setup() });
  void loadSpaces();
}

const setLogin = (provider: Provider, login?: "checking" | symbol) =>
  change({ logins: { ...state.logins, [provider]: login } });

export const connect = (provider: Provider, payment?: Payment) =>
  attempt(async () => {
    if (state.logins[provider]) return;
    setLogin(provider, "checking");
    try {
      const account = payment ? await api.setPayment(payment) : await api.connect(provider);
      if (payment) keepSetup({ payment });
      keptAccount(provider, account);
    } finally {
      setLogin(provider);
    }
  });

export function releaseTutor() {
  if (state.live) handles[state.live]?.release();
  change({ live: null, busy: null });
}

export const disconnect = (provider: Provider) =>
  attempt(async () => {
    if (await api.disconnect(provider)) releaseTutor();
    const accounts = {...state.setup?.accounts};
    delete accounts[provider];
    keepSetup({ accounts, ...(provider === "claude" && { payment: "plan" }) });
  });

export const cancelSignIn = (provider: Provider) =>
  attempt(async () => {
    setLogin(provider, "checking");
    try {
      await api.cancelSignIn(provider);
    } finally {
      setLogin(provider);
    }
  });

export const signIn = (provider: Provider) =>
  attempt(async () => {
    if (state.logins[provider]) return;
    const login = Symbol();
    const current = () => state.logins[provider] === login;
    setLogin(provider, login);
    try {
      await api.signIn(provider);
      const until = Date.now() + SIGN_IN_MS;
      while (Date.now() < until) {
        await new Promise((done) => window.setTimeout(done, 2000));
        if (!current()) return;
        const account = await api.account(provider);
        if (!current()) return;
        if (account.signed_in) {
          setLogin(provider);
          await connect(provider);
          return;
        }
      }
    } finally {
      if (current()) setLogin(provider);
    }
  });

export function choosePermissions(permissions: Permissions): void {
  keepSetup({ permissions });
  void api.setPermissions(permissions).catch(note);
}

export const tellLesson = (key: string, now: LessonNow) => change({ lessons: { ...state.lessons, [key]: now } });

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

export function onSession(key: string, session: string | null): void {
  const tab = tabOf(key);
  if (tab && isSession(tab)) {
    movePlace(placeKey(tab.folder, tab.session, key), placeKey(tab.folder, session, key));
    moveDocs(sessionDocsKey(tab.folder, tab.session, key), sessionDocsKey(tab.folder, session, key));
  }
  editSession(key, { session });
  void loadSpaces();
}

export const onTitle = (key: string, title: string) => editSession(key, { title });

export function onShowPanel(): void {
  change({ panel: true });
  widenPanel();
}

const CHANGES_PAGES = ["turn_ended", "marked", "plan_changed", "closing", "exited"];

function heard(event: AgentEvent): void {
  if (state.live) handles[state.live]?.event(event);
  if (CHANGES_PAGES.includes(event.type)) readPagesSoon();
  if (event.type === "notice" && event.kind === "sign_in") void checkAgain();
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
  else void addMaterial(folder, () => api.addMaterial(paths, folder));
}

const SAVED_AGAIN_MS = 5 * 60 * 1000;
let savedAs = "";
let savedMs = 0;
let leaving = false;

export function saveOpen(): void {
  const { tabs, panel, checking } = state;
  const open = { tabs, active: tabs.findIndex((tab) => tab.key === state.active), panel, checking };
  const as = JSON.stringify(open);
  const seen_ms = Date.now();
  if (leaving || (as === savedAs && seen_ms - savedMs < SAVED_AGAIN_MS)) return;
  savedAs = as;
  savedMs = seen_ms;
  void api.setWindowState({ ...open, seen_ms }).catch(() => {});
}

async function closeWindow(): Promise<void> {
  leaving = true;
  await api.setWindowState({ tabs: [], active: 0, panel: state.panel, checking: state.checking, seen_ms: Date.now() }).catch(() => {});
  await api.closeWindow().catch(() => (leaving = false));
}

function restore(saved: Saved, asked: string | null): void {
  const recently = Date.now() - saved.seen_ms < SITTING_GAP_MS;
  const listed = (folder: string | null) => state.spaces.some((space) => space.folder === folder);
  const kept = saved.tabs.flatMap((tab): Tab[] => {
    switch (tab.kind) {
      case "settings":
        return [tab];
      case "session":
        return tab.session && listed(tab.folder) ? [tab] : [];
      case "home":
        return recently ? [listed(tab.folder) ? tab : { ...tab, folder: null }] : [];
    }
  });
  const open =
    recently && asked === null
      ? (kept.find((tab) => tab.key === saved.tabs[saved.active]?.key) ?? kept[0])
      : kept.find((tab) => isHome(tab) && tab.folder === asked);
  const front: Tab = open ?? { key: newKey(), kind: "home", folder: asked };
  if (isHome(front)) lastHome = front.key;
  beforeSettings = front.kind === "settings" ? (kept.find(isHome)?.key ?? "") : front.key;
  change({ tabs: open ? kept : [front, ...kept], active: front.key, panel: saved.panel });
}

export async function start(): Promise<void> {
  applyPrefs(state.prefs);
  setupWait = api.setup();
  void api.about().then((about) => change({ about }), () => {});
  void api.onDrop(dropped, (dragging) => change({ dragging }));
  const [asked, saved, spaces] = await Promise.all([
    api.initialFolder(),
    api.windowState().catch(() => null),
    api.workspaces().catch(() => []),
    api.onEvent(heard),
    api.onMenu(chosen),
  ]);
  change({ spaces, panelWidth: panelWidthKept() });
  restore(saved ?? { tabs: [], active: 0, panel: false, seen_ms: 0 }, asked);
  saved?.checking?.forEach(hearFromSearch);
  if (asked) void api.visitFolder(asked).then(loadSpaces, () => {});
  void setupWait.then((setup) => {
    change({ setup });
    if (!Object.keys(setup.accounts).length && frontTab().kind !== "settings") goWorkspace(null);
  });
}
