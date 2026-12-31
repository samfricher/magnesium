import { Suspense, useEffect, useLayoutEffect, useRef, useState } from "react";

import { api } from "../bridge";
import { fileStatus } from "../courseMap";
import { fitPanelWidth, isPaper, tellLooked, useDocs, workspaceDocsKey } from "../docs";
import { SidePanel } from "../later";
import { addMaterial, folderName, forgetFolder, goWorkspace, newSession, openSession, spacePanel } from "../shell";
import { keepKnown, knownOf, openBeside, readHome, readMap, readMaterials, readSessions, widenPanel, type Part as PartName } from "../space";
import { onPage } from "../stable";
import { attempt, change, note, useShell } from "../state";
import { useDocsBeside } from "../surface/useDocsBeside";
import { Line } from "../surface/Line";
import type { Home, Materials, Paper } from "../types";
import { materialKind, materialTitle, openedDay, withoutPaths } from "../words";
import { Beside, CourseMapParts } from "./CourseMap";
import { Act, More, Part, stepRows, useFirst, useMargin, usePlacesFocus } from "./Margin";
import { Requests } from "./Requests";

const SESSIONS_SHOWN = 8;
const MATERIAL = "Study/materials/";

function Sessions({ folder, blocked }: { folder: string; blocked: boolean }) {
  const { tabs, busy } = useShell();
  const { sessions = [] } = knownOf(folder);
  const places = usePlacesFocus();
  const [chosen, setChosen] = useState("new");
  const { shown, long, ...more } = useFirst(sessions, SESSIONS_SHOWN, 0);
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
        {shown.map(({ session, opened_ms, title }) => {
          const open = tabs.find((tab) => tab.kind === "session" && tab.folder === folder && tab.session === session);
          const live = open?.key === busy;
          return (
            <div role="listitem" key={session}>
              <button
                className={`place session-row${chosen === session ? " chosen" : ""}${open ? " is-open" : ""}`}
                data-row=""
                data-drive={`session-${session}`}
                onFocus={() => setChosen(session)}
                onClick={() => openSession(folder, session, title)}
              >
                {open && <span className={`open-dot${live ? " live" : ""}`} aria-hidden="true" />}
                <span className="place-name">
                  <Line text={title ?? "A session"} />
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
  const { map } = knownOf(folder);
  if (map !== undefined && map !== "unread" && map.map !== "none") return <CourseMapParts folder={folder} map={map} />;
  const words = {
    waiting: "\u00a0",
    unread: "The record could not be read.",
    none: "No course map yet. Name a test or goal in a lesson, and the map of its material fills in here with your work on each part.",
  };
  return (
    <>
      <Part head="Your work" className="mg-work">
        <p className="mg-cue">{words[map === undefined ? "waiting" : map === "unread" ? map : "none"]}</p>
      </Part>
      {typeof map === "object" && <Beside folder={folder} items={map.noticed_beside ?? []} head="From your lessons" cue="What you got right, what was missing and what was explained." />}
    </>
  );
}

function Papers({ papers, folder, reading }: { papers: Paper[]; folder: string; reading: string | null }) {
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
          </div>
        ))}
      </div>
    </Part>
  );
}

function Files({ folder, reading, materials: { files, keys, names } }: { folder: string; reading: string | null; materials: Materials }) {
  const [open, setOpen] = useState(false);
  const { map } = knownOf(folder);
  const mixed = new Set(names.map(materialKind)).size > 1;
  if (files === 0) return <p className="mg-cue">Nothing here yet. Add anything you want to learn from.</p>;
  return (
    <>
      <p className="mg-cue">
        {files === 1 ? "1 file" : `${files} files`}
        {keys > 0 && `, and ${keys === 1 ? "one answer key" : `${keys} answer keys`} kept out of sight`}.{" "}
        <button className="space-link inline" data-drive="material" aria-expanded={open} onClick={() => setOpen(!open)}>
          {open ? "Hide" : "Show"} {files === 1 ? "it" : "them"}
        </button>
      </p>
      {open && (
        <div className="mg-files" role="list">
          {names.map((name) => {
            const path = MATERIAL + name;
            const end = (typeof map === "object" ? fileStatus(map, path) : null) ?? (mixed ? materialKind(name) : "");
            return (
              <div role="listitem" key={name}>
                <button className="mg-row file-row mg-hit" data-row="" aria-current={reading === path ? "true" : undefined} onClick={() => openBeside(folder, path)}>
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

function Material({ folder, reading, ready }: { folder: string; reading: string | null; ready: boolean }) {
  const { tabs, lessons } = useShell();
  const { materials } = knownOf(folder);
  const [busy, setBusy] = useState(false);
  const running = tabs.some((tab) => tab.kind === "session" && tab.folder === folder && lessons[tab.key]?.open);
  const addFiles = async () => {
    setBusy(true);
    await attempt(async () => {
      const picked = await api.pickMaterial();
      if (picked.length > 0) await addMaterial(folder, () => api.addMaterial(picked, folder));
    });
    setBusy(false);
  };
  return (
    <Part head="Material" className="mg-material space-part">
      {typeof materials === "object" ? (
        <Files folder={folder} reading={reading} materials={materials} />
      ) : (
        <p className="mg-cue">{materials === "unread" ? "The material folder could not be read." : "\u00a0"}</p>
      )}
      <p className="mg-controls mg-material-acts">
        <Act drive="add-material" disabled={!ready || busy || typeof materials !== "object"} onClick={addFiles}>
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
  );
}

function SpaceHead({ folder, home, focus }: { folder: string; home: Home | null; focus: boolean }) {
  const [busy, setBusy] = useState(false);
  const setUp = async () => {
    setBusy(true);
    await attempt(async () => keepKnown(folder, { home: await api.setUp(folder) }));
    setBusy(false);
  };
  const unset = home?.state === "not_set_up";
  return (
    <header className="mg-course-head">
      <button className="back" data-drive="home" onClick={() => goWorkspace(null)}>
        ‹ Home
      </button>
      <h1 className="page-title space-title">{folderName(folder)}</h1>
      {home?.message && <p className="mg-where">{withoutPaths(home.message)}</p>}
      {home && home.state !== "ready" && (
        <p className="mg-controls" role="group">
          <button className="mg-start" autoFocus={focus} disabled={busy} onClick={() => void (unset ? setUp() : readHome(folder))}>
            {unset ? "Set it up for Magnesium" : "Check again"} <span className="keys">↩</span>
          </button>
        </p>
      )}
    </header>
  );
}

const READS: Partial<Record<PartName, ((folder: string) => Promise<void>)[]>> = { work: [readMap], material: [readMaterials, readMap] };
const readPart = (folder: string, part: PartName) => READS[part]?.forEach((read) => void read(folder));

function PartLink({ folder, part, label, drive }: { folder: string; part: PartName; label: string; drive: string }) {
  const { parts = [] } = knownOf(folder);
  const on = parts.includes(part);
  const toggle = () => {
    keepKnown(folder, { parts: on ? parts.filter((each) => each !== part) : [...parts, part] });
    if (!on) readPart(folder, part);
  };
  return (
    <button className={`space-link${on ? " on" : ""}`} data-drive={drive} aria-expanded={on} onClick={toggle}>
      {label}
    </button>
  );
}

export function WorkspacePage({ folder, front, focus }: { folder: string; front: boolean; focus: boolean }) {
  const { panelWidth, readAgain } = useShell();
  const { sessions, home = null, parts = [] } = knownOf(folder);
  const docsKey = workspaceDocsKey(folder);
  const docs = useDocs(docsKey);
  const page = useRef<HTMLDivElement>(null);
  const column = useRef<HTMLDivElement>(null);

  const papers = home?.papers ?? [];
  const usable = home?.state === "ready";
  const width = fitPanelWidth(panelWidth);
  const reads = docs.open.length > 0;

  const toPage = () => column.current?.querySelector<HTMLElement>("button")?.focus();
  const beside = useDocsBeside({ docsKey, root: page, active: front, visible: reads, covered: false, show: widenPanel, toPage });
  const withDocs = reads || beside.picking;
  const hung = useMargin(column, ".page-scroll", [withDocs, sessions !== undefined]);
  useEffect(() => {
    if (!front) return;
    spacePanel.run = (command) => {
      if (command === "escape") return reads && beside.toLesson();
      if (reads || command === "open-document") beside.command(command);
      return true;
    };
    return () => void (spacePanel.run = null);
  });

  useLayoutEffect(() => {
    if (front && focus && !page.current?.contains(document.activeElement)) column.current?.querySelector<HTMLElement>("[data-row], section button:not(:disabled)")?.focus({ preventScroll: true });
  }, [front]);
  useEffect(() => {
    if (!front) return;
    void readSessions(folder);
    void readHome(folder, true);
    parts.forEach((part) => readPart(folder, part));
  }, [front, readAgain]);
  const reading = front ? (docs.shown ?? docs.open[0]?.path ?? null) : null;
  useEffect(() => {
    if (reading !== null && !isPaper(reading)) tellLooked(folder);
  }, [reading, folder]);

  const layout = [withDocs && "with-docs", withDocs && docs.expanded && "expanded", withDocs && docs.expanded && docs.lessonFront && "lesson-front"].filter(Boolean).join(" ");
  const room: Record<string, string> = withDocs ? { "--side-w": `${width}px` } : {};

  return (
    <div ref={page} className={`page workspace-page ${layout}`} data-page="workspace" data-read={sessions ? "" : undefined}>
      <div className="page-scroll" style={room}>
        <div
          className={`page-column mg space-column${hung ? "" : " stacked"}`}
          ref={column}
          onKeyDown={(event) => stepRows(event, Array.from(onPage(column).querySelectorAll<HTMLElement>(".mg-sessions [data-row]")))}
        >
          <SpaceHead folder={folder} home={home} focus={focus} />
          <Sessions folder={folder} blocked={home !== null && !usable} />
          {sessions && (
            <nav className="space-links" aria-label="More about this space">
              <PartLink folder={folder} part="work" label="Your work" drive="your-work" />
              {papers.length > 0 && <PartLink folder={folder} part="papers" label="Papers" drive="papers" />}
              <PartLink folder={folder} part="material" label="Material" drive="material-part" />
              {usable && <PartLink folder={folder} part="requests" label="Your requests" drive="requests-part" />}
            </nav>
          )}
          {parts.includes("work") && (
            <div className="space-part" data-part="work">
              <Work folder={folder} />
            </div>
          )}
          {parts.includes("papers") && papers.length > 0 && <Papers papers={papers} folder={folder} reading={docs.shown} />}
          {usable && parts.includes("requests") && <Requests folder={folder} front={front} />}
          {parts.includes("material") && <Material folder={folder} reading={docs.shown} ready={usable || home?.state === "not_set_up"} />}
        </div>
      </div>
      <Suspense>{withDocs && <SidePanel beside={beside} folder={folder} width={width} onNote={note} />}</Suspense>
    </div>
  );
}
