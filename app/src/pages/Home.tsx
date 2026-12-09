import { useEffect, useLayoutEffect, useRef, useState } from "react";

import { mark } from "../boot";
import { Part, useMargin } from "./Margin";
import { readAheadSpace } from "./Workspace";
import type { Core, Setup, Workspace } from "../types";
import { displayName } from "../words";
import { usePlacesFocus } from "./places";

export function later(a: string, b: string): number {
  const parts = (version: string) => (version.split("+")[0] ?? "").split(".").map((part) => Number.parseInt(part, 10));
  const [x, y] = [parts(a), parts(b)];
  if ([...x, ...y].some((n) => Number.isNaN(n))) return 0;
  for (let at = 0; at < Math.max(x.length, y.length); at++) {
    const [p, q] = [x[at] ?? 0, y[at] ?? 0];
    if (p !== q) return p > q ? 1 : -1;
  }
  return 0;
}

export type Step = { next: string; where: string | null; choices: { label: string; run: () => void }[]; status?: string | null };

export type Note = { text: string; choices: { label: string; run: () => void }[] };

export function programNote(setup: Setup | null, act: { replace: () => void; keep: () => void }): Note | null {
  const runtime = setup?.runtime;
  if (runtime?.state !== "different" || !runtime.installed || !runtime.bundled) return null;
  const keep = { label: "Keep the one on this Mac", run: act.keep };
  const newer = later(runtime.bundled.version, runtime.installed.version);
  if (newer > 0)
    return {
      text: "Lessons use the version of Magnesium already on this Mac. This app comes with a newer one, which updates each space’s record the first time it opens it, after keeping a copy.",
      choices: [{ label: "Use the newer version", run: act.replace }, keep],
    };
  if (newer < 0)
    return {
      text: "Lessons use the version of Magnesium already on this Mac, which is newer than the one this app comes with. Switching would put the older one in its place for every space.",
      choices: [keep, { label: "Use this app’s older version", run: act.replace }],
    };
  return {
    text: "Lessons use the version of Magnesium already on this Mac. This app comes with another build of the same version, the one it was made with.",
    choices: [{ label: "Use this app’s build", run: act.replace }, keep],
  };
}

export function setupStep(
  setup: Setup | null,
  signingIn: boolean,
  act: { replace: () => void; checkAgain: () => void; openUrl: (url: string) => void; signIn: () => void },
): Step | null {
  if (!setup) return null;
  const { runtime, account } = setup;
  if (runtime.state === "too_old" || runtime.state === "missing" || runtime.state === "failed") {
    const guide = "https://github.com/samfricher/magnesium/blob/main/docs/install.md";
    return {
      next: runtime.state === "too_old" ? "The magnesium program on this Mac is too old for this window" : "The magnesium program could not be set up",
      where: runtime.state === "too_old" ? "Lessons need a newer magnesium program." : "Lessons need the magnesium program, which this window could not put in place.",
      choices: [
        ...(runtime.bundled && runtime.state === "too_old" ? [{ label: "Replace it with this app’s copy", run: act.replace }] : []),
        ...(!runtime.bundled ? [{ label: "Open the install guide", run: () => act.openUrl(guide) }] : []),
        { label: "Check again", run: act.checkAgain },
      ],
    };
  }
  if (!account.installed) {
    return {
      next: `Install ${account.name}`,
      where: `Magnesium teaches through ${account.name}, which this window cannot find on this Mac. It needs a paid Claude plan or an Anthropic Console account.`,
      choices: [
        ...(account.install_page ? [{ label: "Open Anthropic’s install page", run: () => act.openUrl(account.install_page!) }] : []),
        { label: "Check again", run: act.checkAgain },
      ],
    };
  }
  if (!account.signed_in) {
    return {
      next: `Sign in to ${account.name}`,
      where: signingIn ? "Waiting for the sign-in to finish in your browser." : (account.problem ?? `${account.name}’s own sign-in opens Anthropic’s page in your browser. This window never sees your password.`),
      choices: [
        { label: "Sign in", run: act.signIn },
        { label: "Check again", run: act.checkAgain },
      ],
    };
  }
  return null;
}

type Props = {
  api: Core | null;
  workspaces: Workspace[] | null;
  step: Step | null;
  note: Note | null;
  focus: boolean;
  front: boolean;
  notes: string[];
  open: Set<string>;
  onWorkspace: (folder: string) => void;
  onPickFolder: () => void;
  onNewFolder: () => void;
  onFindFolders: () => void;
};

export function mostRecent(workspaces: Workspace[]): Workspace | null {
  let best: Workspace | null = null;
  for (const each of workspaces) if (each.latest && (!best || each.latest.opened_ms > best.latest!.opened_ms)) best = each;
  return best;
}

export function leadOf(workspaces: Workspace[]): Workspace | null {
  return mostRecent(workspaces) ?? workspaces[0] ?? null;
}

function NoteBlock({ note }: { note: Note }) {
  return (
    <div className="home-note" role="group" aria-label="Which Magnesium lessons use">
      <p className="page-note">{note.text}</p>
      <p className="page-acts">
        {note.choices.map((choice, at) => (
          <button key={choice.label} className={at === 0 ? "quiet-act strong" : "quiet-act"} onClick={choice.run}>
            {choice.label}
          </button>
        ))}
      </p>
    </div>
  );
}

function AddSpace(props: { open: boolean; onOpen: (open: boolean) => void; onPickFolder: () => void; onNewFolder: () => void; onFindFolders: () => void; first?: boolean }) {
  const choices = useRef<HTMLParagraphElement>(null);
  useLayoutEffect(() => {
    if (props.open && !props.first) choices.current?.querySelector<HTMLElement>("button")?.focus();
  }, [props.open, props.first]);
  if (!props.open)
    return (
      <button className="add-space" data-drive="add-space" aria-expanded={false} onClick={() => props.onOpen(true)}>
        Add a space…
      </button>
    );
  return (
    <p
      className="add-space-choices"
      ref={choices}
      role="group"
      aria-label="Add a space"
      onKeyDown={(event) => {
        if (event.key !== "Escape" || props.first) return;
        event.preventDefault();
        event.stopPropagation();
        props.onOpen(false);
      }}
    >
      <button className={props.first ? "mg-start" : "add-choice"} data-drive="open-folder" autoFocus={props.first} onClick={props.onPickFolder}>
        Open a folder…{props.first && <span className="keys"> ↩</span>}
      </button>
      <button className="add-choice" onClick={props.onNewFolder}>
        Make a new folder…
      </button>
      <button className="add-choice" onClick={props.onFindFolders}>
        Find spaces on this Mac
      </button>
    </p>
  );
}

export function HomePage(props: Props) {
  const places = usePlacesFocus();
  const column = useRef<HTMLDivElement>(null);
  const workspaces = props.workspaces ?? [];
  const lead = leadOf(workspaces);
  const [chosen, setChosen] = useState<string | null>(null);
  const [adding, setAdding] = useState(false);
  const hung = useMargin(column, ".home-scroll", [workspaces.length, props.step !== null]);
  const here = chosen !== null && workspaces.some((each) => each.folder === chosen) ? chosen : (lead?.folder ?? null);

  useEffect(() => {
    if (props.workspaces !== null) mark("home");
  }, [props.workspaces !== null]);

  useLayoutEffect(() => {
    if (!props.focus || props.step || workspaces.length === 0) return;
    const page = column.current;
    if (!page || page.contains(document.activeElement)) return;
    const row = page.querySelector<HTMLElement>(`[data-row][data-folder="${CSS.escape(here ?? "")}"]`) ?? page.querySelector<HTMLElement>("[data-row]");
    row?.focus({ preventScroll: true });
  }, [props.focus, props.step !== null, workspaces.length, here]);

  useEffect(() => {
    if (!props.api || !lead || props.step) return;
    const api = props.api;
    const idle = window.setTimeout(() => readAheadSpace(api, lead.folder), 120);
    return () => window.clearTimeout(idle);
  }, [props.api, lead?.folder, props.step !== null]);

  const intent = (folder: string) => {
    if (props.api) readAheadSpace(props.api, folder);
  };

  const onKeyDown = (event: React.KeyboardEvent) => {
    if (event.metaKey || event.ctrlKey || event.altKey) return;
    if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
    const rows = Array.from(column.current?.querySelectorAll<HTMLElement>("[data-row]") ?? []);
    if (rows.length === 0) return;
    const at = rows.indexOf(document.activeElement as HTMLElement);
    const next = at === -1 ? rows[0] : rows[Math.min(rows.length - 1, Math.max(0, at + (event.key === "ArrowDown" ? 1 : -1)))];
    event.preventDefault();
    next.focus();
  };

  const add = (first: boolean) => (
    <AddSpace open={first || adding} first={first} onOpen={setAdding} onPickFolder={props.onPickFolder} onNewFolder={props.onNewFolder} onFindFolders={props.onFindFolders} />
  );

  return (
    <div className="page home-page home-scroll" data-page="home">
      <div className={`page-column mg home-column${hung ? "" : " stacked"}`} ref={column} onKeyDown={onKeyDown}>
        {props.step && (
          <Part head="Set up" className="home-setup" label="This Mac">
            <h1 className="setup-step">{props.step.next}</h1>
            {props.step.where && <p className="mg-where">{props.step.where}</p>}
            <p className="mg-controls" role="group">
              {props.step.choices.map((choice, at) =>
                at === 0 ? (
                  <button key={choice.label} className="mg-start" autoFocus={props.focus} onClick={choice.run}>
                    {choice.label} <span className="keys">↩</span>
                  </button>
                ) : (
                  <button key={choice.label} className="mg-act" onClick={choice.run}>
                    {choice.label}
                  </button>
                ),
              )}
            </p>
          </Part>
        )}
        {props.workspaces === null ? null : workspaces.length === 0 ? (
          <Part head="Spaces" className="home-spaces empty">
            <h1 className="visually-hidden">Spaces</h1>
            <p className="home-empty">A space is a folder of what you are learning from: notes, slides, past papers. Lessons, your record and the plan live beside them.</p>
            {!props.step && add(true)}
          </Part>
        ) : (
          <Part head="Spaces" className="home-spaces">
            <h1 className="visually-hidden">Spaces</h1>
            <div role="list" {...places}>
              {workspaces.map((workspace) => {
                const name = displayName(workspace.name);
                const on = workspace.folder === here;
                const open = props.open.has(workspace.folder);
                return (
                  <div role="listitem" key={workspace.folder}>
                    <button
                      className={`place${on ? " chosen" : ""}`}
                      data-row=""
                      data-folder={workspace.folder}
                      data-drive={`workspace-${name}`}
                      onFocus={() => {
                        setChosen(workspace.folder);
                        intent(workspace.folder);
                      }}
                      onPointerEnter={() => intent(workspace.folder)}
                      onClick={() => props.onWorkspace(workspace.folder)}
                    >
                      {open && <span className="open-dot" aria-hidden="true" />}
                      <span className="place-name">{name}</span>
                      {open && <span className="visually-hidden">, a session is open</span>}
                      <span className="place-key" aria-hidden="true">
                        ↩
                      </span>
                    </button>
                  </div>
                );
              })}
            </div>
            {!props.step && add(false)}
          </Part>
        )}
        {props.note && <NoteBlock note={props.note} />}
        {props.notes.length > 0 && (
          <div className="notices home-notices">
            {props.notes.map((text) => (
              <p key={text} className="record note">
                {text}
              </p>
            ))}
          </div>
        )}
      </div>
    </div>
  );
}
