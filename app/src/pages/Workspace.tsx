import { useCallback, useEffect, useId, useLayoutEffect, useRef, useState } from "react";

import { readAheadTurns } from "../ahead";
import { loadSide, type SideKit } from "../later";
import { fileStatus } from "../courseMap";
import { docsOf, keepDocs, tellLooked, withClosed, withOpened, workspaceDocsKey, type Docs } from "../docs";
import { checksAlone, namedSessions, openedDay } from "../next";
import { DISC_R, discFill, shareLeft } from "../paperTime";
import type { DocHandle } from "../surface/DocView";
import { onStruck } from "../itemMarks";
import { Line } from "../surface/Line";
import { strikeOf } from "../noticed";
import { sourceRef } from "../sources";
import type { Core, CourseMap, Home, LessonInfo, Materials, Paper, PaperSitting } from "../types";
import { displayName, goalName, materialKind, materialTitle, namedByItsWords, shortDay, withoutPaths } from "../words";
import { Beside, CourseMapParts } from "./CourseMap";
import { Part, Row as PageRow, useMargin } from "./Margin";
import type { NoticedActs } from "./Noticed";
import { usePlacesFocus } from "./places";
import { Requests } from "./Requests";

type Props = {
  api: Core;
  folder: string;
  focus: boolean;
  front: boolean;
  running: boolean;
  open: Record<string, "open" | "live">;
  onBack: () => void;
  onNewSession: (folder: string) => void;
  onOpenSession: (folder: string, session: string, title: string) => void;
  onChecksDue?: (folder: string, due: number) => void;
  onHandedIn: (folder: string, words: { shown: string; sent: string }, title: string) => void;
  onSetNext: (folder: string, words: string) => void;
  onForget: (folder: string) => void;
  onPaste: (folder: string) => void;
  panelWidth: number;
  onPanelWidth: (width: number) => void;
  onShowPanel: () => void;
  onSessionRenamed: (folder: string, session: string, title: string) => void;
  onDocsChange: () => void;
  registerPanel: (run: ((command: string) => boolean) | null) => void;
  onPaper?: (folder: string, running: boolean) => void;
  onNote: (text: string) => void;
  refresh: number;
};

type Known = { sessions?: LessonInfo[]; home?: Home | null; materials?: Materials | "none"; map?: CourseMap | null; mapFailed?: boolean; at: number };

const known = new Map<string, Known>();
const reading = new Map<string, Promise<unknown>>();
const listeners = new Map<string, Set<() => void>>();

const told = (folder: string) => listeners.get(folder)?.forEach((tell) => tell());
const put = (folder: string, fresh: Partial<Known>) => {
  known.set(folder, { ...(known.get(folder) ?? { at: 0 }), ...fresh, at: Date.now() });
  told(folder);
};

function once<T>(key: string, work: () => Promise<T>): Promise<T> {
  const going = reading.get(key) as Promise<T> | undefined;
  if (going) return going;
  const started = work().finally(() => reading.delete(key));
  reading.set(key, started);
  return started;
}

const readSessions = (api: Core, folder: string) =>
  once(`sessions:${folder}`, () => api.lessons(folder).then((sessions) => put(folder, { sessions }), () => put(folder, { sessions: known.get(folder)?.sessions ?? [] })));
const readHome = (api: Core, folder: string, visit: boolean) =>
  once(`home:${folder}`, () => (visit ? api.visitFolder(folder) : api.home(folder)).then((home) => put(folder, { home }), () => put(folder, { home: known.get(folder)?.home ?? null })));
const readMaterials = (api: Core, folder: string) =>
  once(`materials:${folder}`, () => api.materialList(folder).then((materials) => put(folder, { materials }), () => put(folder, { materials: "none" })));
const readMap = (api: Core, folder: string, target: string | null = null) =>
  once(`map:${folder}:${target ?? ""}`, () => api.courseMap(folder, target).then((map) => put(folder, { map, mapFailed: false }), () => put(folder, { mapFailed: true })));

let mapReads = 0;
const readMapAgain = async (api: Core, folder: string, target: string | null) => {
  const mine = ++mapReads;
  const map = await api.courseMap(folder, target);
  if (mine === mapReads) put(folder, { map, mapFailed: false });
};

export function readAheadSpace(api: Core, folder: string): void {
  const now = known.get(folder);
  if (now?.sessions && Date.now() - now.at < 4000) return;
  void readSessions(api, folder);
}

function useKnown(folder: string): Known {
  const [, setSeen] = useState(0);
  useEffect(() => {
    const tell = () => setSeen((n) => n + 1);
    const all = listeners.get(folder) ?? new Set();
    all.add(tell);
    listeners.set(folder, all);
    return () => void all.delete(tell);
  }, [folder]);
  return known.get(folder) ?? { at: 0 };
}

type Opened = "work" | "papers" | "requests" | "material";
const openedParts = new Map<string, Set<Opened>>();

const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

const SESSIONS_SHOWN = 8;

function TimeDisc({ share }: { share: number }) {
  const fill = discFill(share);
  return (
    <svg className="time-disc" viewBox="0 0 48 48" aria-hidden="true" data-role="time-disc" data-share={share.toFixed(3)}>
      {fill === "whole" ? <circle cx="24" cy="24" r={DISC_R} className="time-disc-left" /> : fill !== "none" && <path d={fill.path} className="time-disc-left" />}
      <circle cx="24" cy="24" r={DISC_R} className="time-disc-edge" />
    </svg>
  );
}

const MINUTE = 60_000;
const clock = (ms: number) => new Date(ms).toTimeString().slice(0, 5);
const dayOf = (ms: number) => new Date(ms).toDateString();
const isoDay = (ms: number) => {
  const date = new Date(ms);
  return `${date.getFullYear()}-${String(date.getMonth() + 1).padStart(2, "0")}-${String(date.getDate()).padStart(2, "0")}`;
};

function agoWords(ms: number): string {
  const minutes = Math.floor(ms / MINUTE);
  if (minutes < 1) return "just now";
  if (minutes < 60) return plural(minutes, "minute", "minutes") + " ago";
  if (minutes < 24 * 60) return plural(Math.floor(minutes / 60), "hour", "hours") + " ago";
  return plural(Math.floor(minutes / (24 * 60)), "day", "days") + " ago";
}

function useMinuteOf(end: number): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const left = end - now;
    const wait = (((left % MINUTE) + MINUTE) % MINUTE || MINUTE) + 50;
    const timer = window.setTimeout(() => setNow(Date.now()), wait);
    return () => window.clearTimeout(timer);
  }, [end, now]);
  return now;
}

type Running = {
  sitting: PaperSitting;
  busy: boolean;
  focus: boolean;
  onHandIn: () => void;
  onOpen: (() => void) | null;
  onEnd: () => Promise<void>;
};

function RunningPaper({ sitting, busy, focus, onHandIn, onOpen, onEnd }: Running) {
  const end = sitting.started_ms + sitting.minutes * MINUTE;
  const now = useMinuteOf(end);
  const [confirming, setConfirming] = useState(false);
  const said = useId();
  const endButton = useRef<HTMLButtonElement>(null);
  const keepButton = useRef<HTMLButtonElement>(null);
  const over = now >= end;
  const left = Math.ceil((end - now) / MINUTE);
  const today = dayOf(now);
  const when = (ms: number) => (dayOf(ms) === today ? clock(ms) : `${shortDay(isoDay(ms))}, ${clock(ms)}`);

  useEffect(() => {
    if (confirming) keepButton.current?.focus();
  }, [confirming]);
  const keepGoing = () => {
    setConfirming(false);
    window.requestAnimationFrame(() => endButton.current?.focus());
  };

  return (
    <section
      aria-label="The paper running"
      className="running-paper"
      onKeyDown={(event) => {
        if (confirming && event.key === "Escape") {
          event.preventDefault();
          event.stopPropagation();
          keepGoing();
        }
      }}
    >
      <p className="list-head">A paper is running</p>
      <div className="paper-head">
        <TimeDisc share={over ? 0 : shareLeft(left, sitting.minutes)} />
        <p className="paper-time" data-drive="sitting-left">
          {over ? "Time is up" : `${plural(left, "minute", "minutes")} left`}
        </p>
        <h2 className="paper-name" title={sitting.name}>
          {sitting.name}
        </h2>
        <p className="paper-facts">
          <span>{over ? `Up at ${when(end)}, ${agoWords(now - end)}` : `Until ${when(end)}`}</span>
          <span>started {when(sitting.started_ms)}</span>
          {!over && <span>{plural(sitting.minutes, "minute", "minutes")}</span>}
        </p>
      </div>
      {confirming ? (
        <div className="paper-confirm" role="group" aria-label="End without handing in" aria-describedby={said}>
          <p className="paper-confirm-text" id={said}>
            The paper ends: nothing is handed in or marked, your record stays as it was, and you can sit it again from the start.
          </p>
          <p className="page-acts">
            <button ref={keepButton} className="quiet-act strong" data-drive="sitting-keep" disabled={busy} onClick={keepGoing}>
              Keep going
            </button>
            <button className="quiet-act" data-drive="sitting-end-now" disabled={busy} onClick={() => void onEnd()}>
              End the paper
            </button>
          </p>
        </div>
      ) : (
        <>
          {over && (
            <button className="paper-hand-in" data-drive="sitting-hand-in" autoFocus={focus} disabled={busy} onClick={onHandIn}>
              Hand in your work…
            </button>
          )}
          <p className="page-acts">
            {!over && (
              <button className="quiet-act strong" data-drive="sitting-hand-in" autoFocus={focus} disabled={busy} onClick={onHandIn}>
                Hand in your work…
              </button>
            )}
            {onOpen && (
              <button className="quiet-act" data-drive="sitting-open" onClick={onOpen}>
                Open the paper again
              </button>
            )}
            <button ref={endButton} className="quiet-act" data-drive="sitting-end" disabled={busy} onClick={() => setConfirming(true)}>
              End without handing in
            </button>
          </p>
        </>
      )}
      <p className="paper-rule">No tutor until you hand in.</p>
      <dl className="paper-marks">
        <dt>?</dt>
        <dd>where you are stuck, instead of looking it up</dd>
        <dt>S U G</dt>
        <dd>after each answer: sure, unsure or a guess</dd>
      </dl>
    </section>
  );
}

export function WorkspacePage(props: Props) {
  const places = usePlacesFocus();
  const { api, folder } = props;
  const facts = useKnown(folder);
  const home = facts.home ?? null;
  const sessions = facts.sessions ?? null;
  const materials = facts.materials ?? null;
  const map = facts.mapFailed ? undefined : facts.map;
  const [parts, setParts] = useState<Set<Opened>>(() => openedParts.get(folder) ?? new Set());
  const [materialOpen, setMaterialOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const [allSessions, setAllSessions] = useState(false);

  const docsKey = workspaceDocsKey(folder);
  const [docs, setDocsState] = useState<Docs>(() => docsOf(docsKey));
  const [goTo, setGoTo] = useState(0);
  const [picking, setPicking] = useState(false);
  const docView = useRef<DocHandle | null>(null);
  const column = useRef<HTMLDivElement>(null);
  const pageRef = useRef<HTMLDivElement>(null);
  const docsNow = useRef(docs);
  docsNow.current = docs;
  const setDocs = useCallback(
    (next: Docs) => {
      setDocsState(next);
      docsNow.current = next;
      keepDocs(docsKey, next);
      props.onDocsChange();
    },
    [docsKey],
  );
  const openMaterial = (path: string, page: number | null = null) => {
    if (!sourceRef(path)) {
      props.onNote("PDFs, notes and pictures open beside the page; this kind of file stays in the folder.");
      return;
    }
    setDocs(withOpened(docsNow.current, path, page));
    setGoTo((n) => n + 1);
    props.onShowPanel();
  };
  const panelRun = useRef<(command: string) => boolean>(() => false);
  panelRun.current = (command) => {
    const docs = docsNow.current;
    if (command === "open-document") {
      props.onShowPanel();
      if (docs.expanded && docs.lessonFront) setDocs({ ...docs, lessonFront: false });
      setPicking(true);
      return true;
    }
    if (docs.open.length === 0) return false;
    switch (command) {
      case "escape": {
        const inPanel = (document.activeElement as HTMLElement | null)?.closest(".panel.side");
        if (!inPanel && !(docs.expanded && !docs.lessonFront)) return false;
        if (docs.expanded && !docs.lessonFront) setDocs({ ...docs, lessonFront: true });
        (document.activeElement as HTMLElement | null)?.blur();
        return true;
      }
      case "expand-panel":
        setDocs({ ...docs, expanded: !docs.expanded || docs.lessonFront, lessonFront: false });
        return true;
      case "flip-panel":
        if (docs.expanded) setDocs({ ...docs, lessonFront: !docs.lessonFront });
        else if (column.current?.contains(document.activeElement) === false) column.current.querySelector<HTMLElement>("button")?.focus();
        else docView.current?.focus();
        return true;
      case "close-document": {
        if (!docs.shown) return false;
        const hadKeys = (document.activeElement as HTMLElement | null)?.closest(".panel.side") !== null;
        const left = withClosed(docs, docs.shown);
        setDocs(left);
        if (hadKeys) window.setTimeout(() => (left.shown ? docView.current?.focus() : column.current?.querySelector<HTMLElement>("button")?.focus()), 120);
        return true;
      }
      case "zoom-in-document":
      case "zoom-out-document":
      case "zoom-fit-document":
        docView.current?.zoom(command === "zoom-in-document" ? 1 : command === "zoom-out-document" ? -1 : 0);
        return true;
      case "share-document":
        pageRef.current?.querySelector<HTMLElement>('[data-drive="share-document"]')?.click();
        return true;
    }
    return false;
  };
  const { registerPanel, front } = props;
  useEffect(() => {
    if (!front) return;
    registerPanel((command) => panelRun.current(command));
    return () => registerPanel(null);
  }, [registerPanel, front]);
  const withDocs = docs.open.length > 0 || picking;
  const [sideKit, setSideKit] = useState<SideKit | null>(null);
  useEffect(() => {
    if (!withDocs || sideKit) return;
    let alive = true;
    void loadSide().then((kit) => alive && setSideKit(kit));
    return () => {
      alive = false;
    };
  }, [withDocs, sideKit]);

  const firstStop = () => column.current?.querySelector<HTMLElement>("[data-row], section button:not(:disabled)") ?? null;
  const wasFront = useRef(false);
  useLayoutEffect(() => {
    const back = front && !wasFront.current;
    wasFront.current = front;
    if (back && props.focus && !pageRef.current?.contains(document.activeElement)) firstStop()?.focus({ preventScroll: true });
  }, [front, sessions !== null]);

  const read = useCallback(
    (visit: boolean) => {
      void readSessions(api, folder);
      void readHome(api, folder, visit);
      const open = openedParts.get(folder);
      if (open?.has("material")) void readMaterials(api, folder);
      if (open?.has("work") || open?.has("material")) void readMap(api, folder);
    },
    [api, folder],
  );
  useEffect(() => {
    if (front) read(true);
  }, [front, read, props.refresh]);
  useEffect(
    () =>
      onStruck(folder, () => {
        void readMap(api, folder, known.get(folder)?.map?.target ?? null);
        void readHome(api, folder, false);
      }),
    [api, folder],
  );

  const noticedActs: NoticedActs = {
    onStrike: async (line, struck) => {
      await api.strikeLine(folder, strikeOf(line, struck));
      await readMapAgain(api, folder, map?.target ?? null);
      void readHome(api, folder, false);
    },
    onMessage: (event) => api.loggedMessage(folder, event),
    onRead: openMaterial,
    onNote: props.onNote,
  };

  const toggle = (part: Opened) => {
    setParts((old) => {
      const next = new Set(old);
      if (next.has(part)) next.delete(part);
      else next.add(part);
      openedParts.set(folder, next);
      return next;
    });
    if (part === "material") void readMaterials(api, folder);
    if (part === "work" || part === "material") void readMap(api, folder);
  };

  const { onChecksDue } = props;
  useEffect(() => {
    if (home) onChecksDue?.(folder, checksAlone(home));
  }, [home, folder, onChecksDue]);

  const { onSessionRenamed } = props;
  useEffect(() => {
    const renames = (sessions ?? [])
      .filter((info) => namedByItsWords(info))
      .map((info) => ({ info, name: goalName(info.goal, info.opening) }))
      .filter((each): each is { info: LessonInfo; name: string } => each.name !== null && each.name !== each.info.title);
    if (renames.length === 0) return;
    void Promise.all(renames.map(({ info, name }) => api.renameSession(folder, info.session, name).then(() => onSessionRenamed(folder, info.session, name)))).then(
      () => void readSessions(api, folder),
      () => {},
    );
  }, [api, folder, sessions, onSessionRenamed]);

  const act = async (work: () => Promise<unknown>) => {
    setBusy(true);
    try {
      await work();
    } catch (problem) {
      props.onNote(String(problem).replace(/^Error: /, ""));
    } finally {
      setBusy(false);
      read(false);
    }
  };

  const addFiles = () =>
    act(async () => {
      const picked = await api.pickMaterial();
      if (picked.length === 0) return;
      const added = await api.addMaterial(picked, folder);
      added.lines.forEach(props.onNote);
      void readMaterials(api, folder);
    });

  const sit = (paper: Paper) =>
    act(async () => {
      await api.paperStart(paper, paper.minutes ?? home?.block_minutes ?? 50, folder);
    });

  const handIn = () =>
    act(async () => {
      const files = await api.pickFiles();
      if (files.length === 0) return;
      const name = home?.sitting?.name ?? "The paper";
      const words = await api.paperEnd(files, folder);
      if (words) props.onHandedIn(folder, words, name);
    });

  const endPaper = async () => {
    setBusy(true);
    try {
      await api.paperEnd([], folder);
    } catch (problem) {
      props.onNote(String(problem).replace(/^Error: /, ""));
    } finally {
      setBusy(false);
      await readHome(api, folder, false);
    }
  };
  const upgrade = () =>
    act(async () => {
      put(folder, { home: await api.upgradeFolder(folder) });
      props.onNote("This space is upgraded. Magnesium kept a copy of its record from before.");
    });
  const setUp = () => act(async () => put(folder, { home: await api.setUp(folder) }));

  const name = home ? displayName(home.name) : displayName(folder.split("/").pop() ?? "");
  const mixed = materials !== null && materials !== "none" && new Set(materials.names.map(materialKind)).size > 1;
  const sitting = home?.sitting ?? null;
  const sat = useRef(sitting !== null);
  useLayoutEffect(() => {
    const had = sat.current;
    sat.current = sitting !== null;
    const at = document.activeElement;
    if (had && sitting === null && front && (at === null || at === document.body || !at.isConnected || pageRef.current?.contains(at))) firstStop()?.focus({ preventScroll: true });
  }, [sitting !== null, front]);
  const ready = home !== null && ["ready", "empty", "not_set_up"].includes(home.state);
  const requestable = home !== null && ["ready", "empty"].includes(home.state);
  const held = props.running ? "Close its running session first" : null;
  const { onPaper } = props;
  const paperRunning = sitting !== null;
  useEffect(() => {
    onPaper?.(folder, paperRunning);
    return () => onPaper?.(folder, false);
  }, [onPaper, folder, paperRunning]);
  const hung = useMargin(column, ".page-scroll", [withDocs, sessions !== null]);

  const named = namedSessions(sessions ?? [], home?.last?.goal ?? null);
  const shownSessions = allSessions ? named : named.slice(0, SESSIONS_SHOWN);
  const listed = materials !== null && materials !== "none" && materials.files > 0 ? materials : null;
  const papers = home?.papers ?? [];
  const reading = front && withDocs ? (docs.shown ?? docs.open[0]?.path ?? null) : null;
  const readingNotes = reading !== null && !papers.some((paper) => paper.path === reading) && !/(^|\/)papers?\//i.test(reading);
  useEffect(() => {
    if (readingNotes) tellLooked(folder);
  }, [readingNotes, reading, folder]);
  const blocked = home !== null && ["not_set_up", "needs_upgrade", "no_runtime", "unreadable"].includes(home.state);
  const [chosen, setChosen] = useState<string>("new");

  const onKeyDown = (event: React.KeyboardEvent) => {
    if (event.metaKey || event.ctrlKey || event.altKey) return;
    if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
    const rows = Array.from(column.current?.querySelectorAll<HTMLElement>(".mg-sessions [data-row]") ?? []);
    const at = rows.indexOf(document.activeElement as HTMLElement);
    if (at === -1) return;
    event.preventDefault();
    rows[Math.min(rows.length - 1, Math.max(0, at + (event.key === "ArrowDown" ? 1 : -1)))]?.focus();
  };

  const link = (part: Opened, label: string, drive: string) => (
    <button className={`space-link${parts.has(part) ? " on" : ""}`} data-drive={drive} aria-expanded={parts.has(part)} onClick={() => toggle(part)}>
      {label}
    </button>
  );

  return (
    <div
      ref={pageRef}
      className={`page workspace-page${withDocs ? " with-docs" : ""}${withDocs && docs.expanded ? " expanded" : ""}${withDocs && docs.expanded && docs.lessonFront ? " lesson-front" : ""}`}
      data-page="workspace"
      data-read={sessions !== null ? "" : undefined}
      style={withDocs ? ({ "--side-w": `${props.panelWidth}px` } as React.CSSProperties) : undefined}
    >
      <div className="page-scroll">
        <div className={`page-column mg space-column${hung ? "" : " stacked"}`} ref={column} onKeyDown={onKeyDown}>
          <header className="mg-course-head">
            <button className="back" data-drive="home" onClick={props.onBack}>
              ‹ Home
            </button>
            <h1 className="page-title space-title">{name}</h1>
            {home?.message && home.state !== "ready" && <p className="mg-where">{withoutPaths(home.message)}</p>}
            {blocked && (
              <p className="mg-controls" role="group">
                {home!.state === "not_set_up" && (
                  <button className="mg-start" autoFocus={props.focus} disabled={busy} onClick={() => void setUp()}>
                    Set it up for Magnesium <span className="keys">↩</span>
                  </button>
                )}
                {home!.state === "needs_upgrade" && (
                  <button className="mg-start" autoFocus={props.focus} disabled={busy} onClick={() => void upgrade()}>
                    Upgrade it <span className="keys">↩</span>
                  </button>
                )}
                {(home!.state === "no_runtime" || home!.state === "unreadable") && (
                  <button className="mg-start" autoFocus={props.focus} onClick={() => read(false)}>
                    Check again <span className="keys">↩</span>
                  </button>
                )}
              </p>
            )}
          </header>

          {sitting && (
            <RunningPaper
              key={`${sitting.name}@${sitting.started_ms}`}
              sitting={sitting}
              busy={busy}
              focus={props.focus}
              onHandIn={() => void handIn()}
              onOpen={
                sitting.path
                  ? () => (sourceRef(sitting.path!) ? openMaterial(sitting.path!) : void api.openFile(sitting.path!, folder).catch((problem) => props.onNote(String(problem))))
                  : null
              }
              onEnd={endPaper}
            />
          )}

          {!sitting && (
            <Part head="Sessions" className="mg-sessions">
              <div role="list" {...places}>
                <div role="listitem">
                  <button
                    className={`place new-session${chosen === "new" ? " chosen" : ""}`}
                    data-row=""
                    data-drive="new-session"
                    disabled={blocked}
                    onFocus={() => setChosen("new")}
                    onClick={() => props.onNewSession(folder)}
                  >
                    <span className="place-name">New session</span>
                    <span className="place-key" aria-hidden="true">
                      Start <span className="keys">↩</span>
                    </span>
                  </button>
                </div>
                {shownSessions.map(({ info, title }) => {
                  const open = props.open[info.session];
                  return (
                    <div role="listitem" key={info.session}>
                      <button
                        className={`place session-row${chosen === info.session ? " chosen" : ""}${open ? " is-open" : ""}`}
                        data-row=""
                        data-drive={`session-${info.session}`}
                        onFocus={() => (setChosen(info.session), readAheadTurns(api, folder, info.session))}
                        onPointerEnter={() => readAheadTurns(api, folder, info.session)}
                        onPointerDown={() => readAheadTurns(api, folder, info.session)}
                        onClick={() => props.onOpenSession(folder, info.session, title)}
                      >
                        {open && <span className={`open-dot${open === "live" ? " live" : ""}`} aria-hidden="true" />}
                        <span className="place-name">
                          <Line text={title} />
                        </span>
                        {open && <span className="visually-hidden">{open === "live" ? ", the tutor is writing" : ", open"}</span>}
                        <span className="place-end">{openedDay(info.opened_ms)}</span>
                      </button>
                    </div>
                  );
                })}
              </div>
              {named.length > SESSIONS_SHOWN && (
                <button className="space-link more-sessions" data-drive="show-sessions" aria-expanded={allSessions} onClick={() => setAllSessions((open) => !open)}>
                  {allSessions ? "Fewer" : `All ${named.length} sessions`}
                </button>
              )}
            </Part>
          )}

          {!sitting && sessions !== null && (
            <nav className="space-links" aria-label="More about this space">
              {link("work", "Your work", "your-work")}
              {papers.length > 0 && link("papers", "Papers", "papers")}
              {link("material", "Material", "material-part")}
              {requestable && link("requests", "Your requests", "requests-part")}
            </nav>
          )}

          {!sitting && parts.has("work") && (
            <div className="space-part" data-part="work">
              {map === undefined ? (
                <Part head="Your work" className="mg-work">
                  <p className="mg-cue">The record could not be read.</p>
                </Part>
              ) : map === null || map.map === "none" ? (
                <>
                  <Part head="Your work" className="mg-work">
                    <p className="mg-cue">No course map yet. Name a test or goal in a lesson, and the map of its material fills in here with your work on each part.</p>
                  </Part>
                  <Beside items={map?.noticed_beside ?? []} head="From your lessons" cue="What you got right, what was missing and what was explained." acts={noticedActs} />
                </>
              ) : (
                <CourseMapParts
                  map={map}
                  onTarget={(slug) => void readMap(api, folder, slug)}
                  onRead={openMaterial}
                  onSet={(words) => props.onSetNext(folder, words)}
                  acts={noticedActs}
                />
              )}
            </div>
          )}

          {!sitting && parts.has("papers") && papers.length > 0 && (
            <Part head="Papers" className="mg-papers space-part">
              <div role="list">
                {papers.map((paper) => (
                  <div key={paper.path} role="listitem" className="mg-row mg-paper">
                    <span className="mg-row-name">
                      <button
                        type="button"
                        className="mg-name-act"
                        data-drive={`read-${paper.name}`}
                        aria-current={docs.shown === paper.path ? "true" : undefined}
                        title="Read it beside the page"
                        onClick={() => openMaterial(paper.path)}
                      >
                        {paper.name}
                      </button>
                      {(paper.sat || paper.minutes) && <span className="mg-inline">{paper.sat ? "sat before" : `${paper.minutes} min`}</span>}
                    </span>
                    <span className="mg-row-end">
                      <button className="mg-act" data-drive={`paper-${paper.name}`} disabled={busy || !ready} onClick={() => void sit(paper)}>
                        Sit it
                      </button>
                    </span>
                  </div>
                ))}
              </div>
            </Part>
          )}

          {!sitting && requestable && parts.has("requests") && <Requests api={api} folder={folder} front={front} refresh={props.refresh} onNote={props.onNote} />}

          {!sitting && parts.has("material") && (
            <Part head="Material" className="mg-material space-part">
              {materials === null && <p className="mg-cue">&nbsp;</p>}
              {materials === "none" && <p className="mg-cue">The material folder could not be read.</p>}
              {materials !== null && materials !== "none" && materials.files === 0 && <p className="mg-cue">Nothing here yet. Add anything you want to learn from.</p>}
              {listed && (
                <p className="mg-cue">
                  {plural(listed.files, "file", "files")}
                  {materials !== null && materials !== "none" && materials.keys > 0 ? `, and ${materials.keys === 1 ? "one answer key" : `${materials.keys} answer keys`} kept out of sight` : ""}.{" "}
                  <button className="space-link inline" data-drive="material" aria-expanded={materialOpen} onClick={() => setMaterialOpen((open) => !open)}>
                    {materialOpen ? (listed.files === 1 ? "Hide it" : "Hide them") : listed.files === 1 ? "Show it" : "Show them"}
                  </button>
                </p>
              )}
              {listed && materialOpen && (
                <div className="mg-files" role="list">
                  {listed.names.map((file) => (
                    <PageRow
                      key={file}
                      className="file-row"
                      nameClass="row-name"
                      current={docs.shown === `Study/materials/${file}`}
                      name={materialTitle(file)}
                      end={fileStatus(map ?? null, `Study/materials/${file}`) ?? (mixed ? materialKind(file) : undefined)}
                      onClick={() => openMaterial(`Study/materials/${file}`)}
                    />
                  ))}
                </div>
              )}
              {listed && materialOpen && listed.files > listed.names.length && <p className="mg-cue">and {listed.files - listed.names.length} more, in the folder</p>}
              <p className="mg-controls mg-material-acts">
                <button className="mg-act" data-drive="add-material" disabled={!ready || busy || materials === null || materials === "none"} onClick={() => void addFiles()}>
                  Add files…
                </button>
                <button className="mg-act" disabled={!ready} onClick={() => props.onPaste(folder)}>
                  Paste text…
                </button>
                <button className="mg-act" disabled={held !== null} title={held ?? "Its folder and sessions stay as they are"} onClick={() => props.onForget(folder)}>
                  Take this space off the list
                </button>
              </p>
            </Part>
          )}
        </div>
      </div>
      {withDocs && sideKit && (
        <sideKit.SidePanel
          plan={null}
          docs={docs}
          folder={folder}
          goTo={goTo}
          width={props.panelWidth}
          expanded={docs.expanded}
          onDocs={setDocs}
          onWidth={props.onPanelWidth}
          onExpand={(expanded) => setDocs({ ...docsNow.current, expanded, lessonFront: false })}
          onNote={props.onNote}
          handle={(found) => (docView.current = found)}
          picking={picking}
          onPicking={setPicking}
        />
      )}
    </div>
  );
}
