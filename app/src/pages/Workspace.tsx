import { useEffect, useLayoutEffect, useRef, useState, type CSSProperties } from "react";

import { readAheadTurns } from "../ahead";
import { api } from "../bridge";
import { fileStatus } from "../courseMap";
import { fitPanelWidth, tellLooked, withClosed } from "../docs";
import { onStruck } from "../itemMarks";
import { loadSide, useKit } from "../later";
import { namedSessions } from "../next";
import { addMaterial, folderName, forgetFolder, goWorkspace, handedIn, handles, newSession, openSession, spacePanel } from "../shell";
import { sourceRef } from "../sources";
import { docsBeside, keepKnown, knownOf, onPanelWidth, openBeside, readHome, readMap, readMapAgain, readMaterials, readSessions, setDocsBeside, widenPanel } from "../space";
import { attempt, change, note, useShell } from "../state";
import { Line } from "../surface/Line";
import type { DocHandle } from "../surface/SidePanel";
import type { Materials, Paper } from "../types";
import { materialKind, materialTitle, openedDay, withoutPaths } from "../words";
import { Beside, CourseMapParts } from "./CourseMap";
import { Act, More, Part, stepRows, useFirst, useMargin, usePlacesFocus } from "./Margin";
import { Requests } from "./Requests";
import { RunningPaper } from "./RunningPaper";

const SESSIONS_SHOWN = 8;
const MATERIAL = "Study/materials/";
const isPaper = (path: string) => /(^|\/)papers?\//i.test(path);

function Sessions({ folder, blocked }: { folder: string; blocked: boolean }) {
  const { tabs, busy } = useShell();
  const { sessions = [], home } = knownOf(folder);
  const places = usePlacesFocus();
  const [chosen, setChosen] = useState("new");
  const { shown, long, ...more } = useFirst(namedSessions(sessions, home?.last?.goal ?? null), SESSIONS_SHOWN, 0);
  return (
    <Part head="Sessions" className="mg-sessions">
      <div role="list" {...places}>
        <div role="listitem">
          <button
            className={`place new-session${chosen === "new" ? " chosen" : ""}`}
            data-row=""
            data-drive="new-session"
            disabled={blocked}
            onFocus={() => setChosen("new")}
            onClick={() => newSession(folder)}
          >
            <span className="place-name">New session</span>
            <span className="place-key" aria-hidden="true">
              Start <span className="keys">↩</span>
            </span>
          </button>
        </div>
        {shown.map(({ info: { session, opened_ms }, title }) => {
          const open = tabs.find((tab) => tab.kind === "session" && tab.folder === folder && tab.session === session);
          const live = open !== undefined && open.key === busy;
          const readAhead = () => readAheadTurns(api, folder, session);
          return (
            <div role="listitem" key={session}>
              <button
                className={`place session-row${chosen === session ? " chosen" : ""}${open ? " is-open" : ""}`}
                data-row=""
                data-drive={`session-${session}`}
                onFocus={() => (setChosen(session), readAhead())}
                onPointerEnter={readAhead}
                onPointerDown={readAhead}
                onClick={() => openSession(folder, session, title)}
              >
                {open && <span className={`open-dot${live ? " live" : ""}`} aria-hidden="true" />}
                <span className="place-name">
                  <Line text={title} />
                </span>
                {open && <span className="visually-hidden">{live ? ", the tutor is writing" : ", open"}</span>}
                <span className="place-end">{openedDay(opened_ms)}</span>
              </button>
            </div>
          );
        })}
      </div>
      {long && <More drive="show-sessions" className=" more-sessions" label={`All ${sessions.length} sessions`} {...more} />}
    </Part>
  );
}

function Work({ folder }: { folder: string }) {
  const { map, mapFailed } = knownOf(folder);
  if (map && !mapFailed && map.map !== "none") return <CourseMapParts folder={folder} map={map} />;
  const failed = mapFailed || map === undefined;
  return (
    <>
      <Part head="Your work" className="mg-work">
        <p className="mg-cue">
          {failed ? "The record could not be read." : "No course map yet. Name a test or goal in a lesson, and the map of its material fills in here with your work on each part."}
        </p>
      </Part>
      {!failed && <Beside folder={folder} items={map?.noticed_beside ?? []} head="From your lessons" cue="What you got right, what was missing and what was explained." />}
    </>
  );
}

function Papers({ papers, folder, reading, disabled, onSit }: { papers: Paper[]; folder: string; reading: string | null; disabled: boolean; onSit: (paper: Paper) => void }) {
  return (
    <Part head="Papers" className="mg-papers space-part">
      <div role="list">
        {papers.map((paper) => (
          <div key={paper.path} role="listitem" className="mg-row mg-paper">
            <span className="mg-row-name">
              <button
                type="button"
                className="mg-name-act"
                data-drive={`read-${paper.name}`}
                aria-current={reading === paper.path ? "true" : undefined}
                title="Read it beside the page"
                onClick={() => openBeside(folder, paper.path)}
              >
                {paper.name}
              </button>
              {(paper.sat || paper.minutes) && <span className="mg-inline">{paper.sat ? "sat before" : `${paper.minutes} min`}</span>}
            </span>
            <span className="mg-row-end">
              <Act drive={`paper-${paper.name}`} disabled={disabled} onClick={() => onSit(paper)}>
                Sit it
              </Act>
            </span>
          </div>
        ))}
      </div>
    </Part>
  );
}

type FilesProps = { folder: string; reading: string | null; materials: Materials; open: boolean; onOpen: (open: boolean) => void };

function Files({ folder, reading, materials: { files, keys, names }, open, onOpen }: FilesProps) {
  const { map } = knownOf(folder);
  const mixed = new Set(names.map(materialKind)).size > 1;
  if (files === 0) return <p className="mg-cue">Nothing here yet. Add anything you want to learn from.</p>;
  return (
    <>
      <p className="mg-cue">
        {files === 1 ? "1 file" : `${files} files`}
        {keys > 0 && `, and ${keys === 1 ? "one answer key" : `${keys} answer keys`} kept out of sight`}.{" "}
        <button className="space-link inline" data-drive="material" aria-expanded={open} onClick={() => onOpen(!open)}>
          {open ? "Hide" : "Show"} {files === 1 ? "it" : "them"}
        </button>
      </p>
      {open && (
        <div className="mg-files" role="list">
          {names.map((name) => {
            const end = fileStatus(map ?? null, MATERIAL + name) ?? (mixed ? materialKind(name) : "");
            return (
              <div role="listitem" key={name}>
                <button className="mg-row file-row mg-hit" data-row="" aria-current={reading === MATERIAL + name ? "true" : undefined} onClick={() => openBeside(folder, MATERIAL + name)}>
                  <span className="mg-row-name row-name">{materialTitle(name)}</span>
                  {end !== "" && <span className="mg-row-end">{end}</span>}
                </button>
              </div>
            );
          })}
        </div>
      )}
      {open && files > names.length && <p className="mg-cue">and {files - names.length} more, in the folder</p>}
    </>
  );
}

export function WorkspacePage({ folder, front, focus }: { folder: string; front: boolean; focus: boolean }) {
  const state = useShell();
  const { sessions, home, materials, parts = [] } = knownOf(folder);
  const docs = docsBeside(folder);
  const [picking, setPicking] = useState(false);
  const [filesOpen, setFilesOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const page = useRef<HTMLDivElement>(null);
  const column = useRef<HTMLDivElement>(null);
  const docView = useRef<DocHandle | null>(null);
  const withDocs = docs.open.length > 0 || picking;
  const side = useKit(loadSide, withDocs);
  const hung = useMargin(column, ".page-scroll", [withDocs, sessions !== undefined]);

  const sitting = home?.sitting ?? null;
  const papers = home?.papers ?? [];
  const blocked = home != null && ["not_set_up", "no_runtime", "unreadable"].includes(home.state);
  const usable = home != null && ["ready", "empty"].includes(home.state);
  const ready = usable || home?.state === "not_set_up";
  const width = fitPanelWidth(state.panelWidth);

  const firstButton = () => column.current?.querySelector<HTMLElement>("button")?.focus();
  const runPanel = (command: string): boolean => {
    const filling = docs.expanded && !docs.lessonFront;
    const inPanel = document.activeElement?.closest(".panel.side") != null;
    if (command === "open-document") {
      widenPanel();
      setDocsBeside(folder, { ...docs, lessonFront: false });
      setPicking(true);
    }
    if (docs.open.length === 0) return false;
    if (command === "escape") {
      if (!inPanel && !filling) return false;
      if (filling) setDocsBeside(folder, { ...docs, lessonFront: true });
      (document.activeElement as HTMLElement | null)?.blur();
    }
    if (command === "expand-panel") setDocsBeside(folder, { ...docs, expanded: !filling, lessonFront: false });
    if (command === "flip-panel") {
      if (docs.expanded) setDocsBeside(folder, { ...docs, lessonFront: !docs.lessonFront });
      else if (column.current?.contains(document.activeElement)) docView.current?.focus();
      else firstButton();
    }
    if (command === "close-document" && docs.shown) {
      const left = withClosed(docs, docs.shown);
      setDocsBeside(folder, left);
      if (inPanel) window.setTimeout(() => (left.shown ? docView.current?.focus() : firstButton()), 120);
    }
    if (command === "zoom-in-document") docView.current?.zoom(1);
    if (command === "zoom-out-document") docView.current?.zoom(-1);
    if (command === "zoom-fit-document") docView.current?.zoom(0);
    if (command === "share-document") page.current?.querySelector<HTMLElement>('[data-drive="share-document"]')?.click();
    return true;
  };
  useEffect(() => {
    if (!front) return;
    spacePanel.run = runPanel;
    return () => void (spacePanel.run = null);
  });

  const focusFirst = () => column.current?.querySelector<HTMLElement>("[data-row], section button:not(:disabled)")?.focus({ preventScroll: true });
  useLayoutEffect(() => {
    if (front && focus && !page.current?.contains(document.activeElement)) focusFirst();
  }, [front]);
  const sat = useRef(false);
  useLayoutEffect(() => {
    const at = document.activeElement;
    if (sat.current && !sitting && front && (at === null || at === document.body || page.current?.contains(at))) focusFirst();
    sat.current = sitting !== null;
  }, [sitting !== null, front]);

  const readPart = (part: string) => {
    if (part === "material") void readMaterials(folder);
    if (part === "work" || part === "material") void readMap(folder);
  };
  const read = (visit: boolean) => {
    void readSessions(folder);
    void readHome(folder, visit);
    parts.forEach(readPart);
  };
  useEffect(() => {
    if (front) read(true);
  }, [front, state.readAgain]);
  useEffect(
    () =>
      onStruck(folder, () => {
        void readMapAgain(folder);
        void readHome(folder);
      }),
    [folder],
  );

  const reading = front && withDocs ? (docs.shown ?? docs.open[0]?.path ?? null) : null;
  const readingNotes = reading !== null && !isPaper(reading) && !papers.some((paper) => paper.path === reading);
  useEffect(() => {
    if (readingNotes) tellLooked(folder);
  }, [readingNotes, reading, folder]);

  const act = async (work: () => Promise<unknown>) => {
    setBusy(true);
    await attempt(work);
    setBusy(false);
    read(false);
  };
  const addFiles = () =>
    act(async () => {
      const picked = await api.pickMaterial();
      if (picked.length > 0) await addMaterial(() => api.addMaterial(picked, folder));
    });
  const sit = (paper: Paper) => act(() => api.paperStart(paper, paper.minutes ?? home!.block_minutes, folder));
  const handIn = () =>
    act(async () => {
      const files = await api.pickFiles();
      const words = files.length > 0 && (await api.paperEnd(files, folder));
      if (words) handedIn(folder, words, sitting!.name);
    });
  const openPaper = (path: string) => (sourceRef(path) ? openBeside(folder, path) : void attempt(() => api.openFile(path, folder)));
  const running = state.tabs.some((tab) => tab.kind === "session" && tab.folder === folder && handles[tab.key]?.state().open);

  const link = (part: string, label: string, drive: string) => {
    const on = parts.includes(part);
    const toggle = () => {
      keepKnown(folder, { parts: on ? parts.filter((each) => each !== part) : [...parts, part] });
      readPart(part);
    };
    return (
      <button className={`space-link${on ? " on" : ""}`} data-drive={drive} aria-expanded={on} onClick={toggle}>
        {label}
      </button>
    );
  };
  const start = (label: string, onClick: () => void) => (
    <p className="mg-controls" role="group">
      <button className="mg-start" autoFocus={focus} disabled={busy} onClick={onClick}>
        {label} <span className="keys">↩</span>
      </button>
    </p>
  );
  const layout = `${withDocs ? " with-docs" : ""}${withDocs && docs.expanded ? ` expanded${docs.lessonFront ? " lesson-front" : ""}` : ""}`;

  return (
    <div
      ref={page}
      className={`page workspace-page${layout}`}
      data-page="workspace"
      data-read={sessions ? "" : undefined}
      style={withDocs ? ({ "--side-w": `${width}px` } as CSSProperties) : undefined}
    >
      <div className="page-scroll">
        <div
          className={`page-column mg space-column${hung ? "" : " stacked"}`}
          ref={column}
          onKeyDown={(event) => stepRows(event, Array.from(column.current!.querySelectorAll<HTMLElement>(".mg-sessions [data-row]")))}
        >
          <header className="mg-course-head">
            <button className="back" data-drive="home" onClick={() => goWorkspace(null)}>
              ‹ Home
            </button>
            <h1 className="page-title space-title">{folderName(folder)}</h1>
            {home?.message && home.state !== "ready" && <p className="mg-where">{withoutPaths(home.message)}</p>}
            {blocked && home.state === "not_set_up" && start("Set it up for Magnesium", () => void act(async () => keepKnown(folder, { home: await api.setUp(folder) })))}
            {blocked && home.state !== "not_set_up" && start("Check again", () => read(false))}
          </header>

          {sitting ? (
            <RunningPaper
              key={`${sitting.name}@${sitting.started_ms}`}
              sitting={sitting}
              busy={busy}
              focus={focus}
              onHandIn={() => void handIn()}
              onOpen={sitting.path ? () => openPaper(sitting.path!) : null}
              onEnd={() => void act(() => api.paperEnd([], folder))}
            />
          ) : (
            <>
              <Sessions folder={folder} blocked={blocked} />
              {sessions && (
                <nav className="space-links" aria-label="More about this space">
                  {link("work", "Your work", "your-work")}
                  {papers.length > 0 && link("papers", "Papers", "papers")}
                  {link("material", "Material", "material-part")}
                  {usable && link("requests", "Your requests", "requests-part")}
                </nav>
              )}
              {parts.includes("work") && (
                <div className="space-part" data-part="work">
                  <Work folder={folder} />
                </div>
              )}
              {parts.includes("papers") && papers.length > 0 && <Papers papers={papers} folder={folder} reading={docs.shown} disabled={busy || !ready} onSit={(paper) => void sit(paper)} />}
              {usable && parts.includes("requests") && <Requests folder={folder} front={front} />}
              {parts.includes("material") && (
                <Part head="Material" className="mg-material space-part">
                  {materials === undefined && <p className="mg-cue">&nbsp;</p>}
                  {materials === "none" && <p className="mg-cue">The material folder could not be read.</p>}
                  {materials && materials !== "none" && <Files folder={folder} reading={docs.shown} materials={materials} open={filesOpen} onOpen={setFilesOpen} />}
                  <p className="mg-controls mg-material-acts">
                    <Act drive="add-material" disabled={!ready || busy || !materials || materials === "none"} onClick={addFiles}>
                      Add files…
                    </Act>
                    <Act disabled={!ready} onClick={() => change({ overlay: { kind: "paste", folder } })}>
                      Paste text…
                    </Act>
                    <Act disabled={running} title={running ? "Close its running session first" : "Its folder and sessions stay as they are"} onClick={() => forgetFolder(folder)}>
                      Take this space off the list
                    </Act>
                  </p>
                </Part>
              )}
            </>
          )}
        </div>
      </div>
      {withDocs && side && (
        <side.SidePanel
          plan={null}
          docs={docs}
          folder={folder}
          goTo={state.wentTo}
          width={width}
          expanded={docs.expanded}
          onDocs={(next) => setDocsBeside(folder, next)}
          onWidth={onPanelWidth}
          onExpand={(expanded) => setDocsBeside(folder, { ...docsBeside(folder), expanded, lessonFront: false })}
          onNote={note}
          handle={(found) => (docView.current = found)}
          picking={picking}
          onPicking={setPicking}
        />
      )}
    </div>
  );
}
