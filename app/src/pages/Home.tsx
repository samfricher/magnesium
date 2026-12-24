import { useEffect, useLayoutEffect, useRef, useState } from "react";

import { api } from "../bridge";
import { checkAgain, findFolders, goWorkspace, mostRecent, newFolder, pickFolder, signIn } from "../shell";
import { readAheadSpace } from "../space";
import { useShell } from "../state";
import type { Setup } from "../types";
import { displayName } from "../words";
import { Act, Part, stepRows, useMargin, usePlacesFocus } from "./Margin";

const GUIDE = "https://github.com/samfricher/magnesium/blob/main/docs/install.md";

type Step = { next: string; where: string; choices: [label: string, run: () => unknown][] };

function setupStep(setup: Setup | null, signingIn: boolean): Step | null {
  if (!setup) return null;
  const { runtime, account } = setup;
  const again: Step["choices"][number] = ["Check again", checkAgain];
  const page = account.install_page;
  if (runtime.state !== "ready")
    return {
      next: "The magnesium program could not be set up",
      where: "Lessons need the magnesium program, which this window could not put in place.",
      choices: runtime.state === "missing" ? [["Open the install guide", () => api.openUrl(GUIDE)], again] : [again],
    };
  if (!account.installed)
    return {
      next: `Install ${account.name}`,
      where: `Magnesium teaches through ${account.name}, which this window cannot find on this Mac. It needs a paid Claude plan or an Anthropic Console account.`,
      choices: page ? [["Open Anthropic’s install page", () => api.openUrl(page)], again] : [again],
    };
  if (account.signed_in) return null;
  const how = account.problem ?? `${account.name}’s own sign-in opens Anthropic’s page in your browser. This window never sees your password.`;
  return { next: `Sign in to ${account.name}`, where: signingIn ? "Waiting for the sign-in to finish in your browser." : how, choices: [["Sign in", signIn], again] };
}

function SetupPart({ step, focus }: { step: Step; focus: boolean }) {
  const [[label, run], ...others] = step.choices;
  return (
    <Part head="Set up" className="home-setup" label="This Mac">
      <h1 className="setup-step">{step.next}</h1>
      <p className="mg-where">{step.where}</p>
      <p className="mg-controls" role="group">
        <button key={label} className="mg-start" autoFocus={focus} onClick={() => void run()}>
          {label} <span className="keys">↩</span>
        </button>
        {others.map(([label, run]) => (
          <Act key={label} onClick={run}>
            {label}
          </Act>
        ))}
      </p>
    </Part>
  );
}

function AddSpace({ first }: { first: boolean }) {
  const [open, setOpen] = useState(first);
  const choices = useRef<HTMLParagraphElement>(null);
  useLayoutEffect(() => {
    if (open) choices.current?.querySelector("button")?.focus();
  }, [open]);
  if (!open)
    return (
      <button className="add-space" data-drive="add-space" aria-expanded={false} onClick={() => setOpen(true)}>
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
        if (event.key !== "Escape" || first) return;
        event.preventDefault();
        event.stopPropagation();
        setOpen(false);
      }}
    >
      <button className={first ? "mg-start" : "add-choice"} data-drive="open-folder" onClick={() => void pickFolder()}>
        Open a folder…{first && <span className="keys"> ↩</span>}
      </button>
      <button className="add-choice" onClick={() => void newFolder()}>
        Make a new folder…
      </button>
      <button className="add-choice" onClick={() => void findFolders()}>
        Find spaces on this Mac
      </button>
    </p>
  );
}

export function HomePage({ focus }: { focus: boolean }) {
  const { spaces, setup, signingIn, notes, tabs } = useShell();
  const places = usePlacesFocus();
  const column = useRef<HTMLDivElement>(null);
  const [chosen, setChosen] = useState<string | null>(null);
  const step = setupStep(setup, signingIn);
  const lead = mostRecent(spaces)?.folder;
  const here = spaces.find((space) => space.folder === chosen)?.folder ?? lead;
  const hung = useMargin(column, ".home-scroll", [spaces.length, step !== null]);
  const rows = () => Array.from(column.current!.querySelectorAll<HTMLElement>("[data-row]"));

  useLayoutEffect(() => {
    if (!focus || step || column.current!.contains(document.activeElement)) return;
    (rows().find((row) => row.dataset.folder === here) ?? rows()[0])?.focus({ preventScroll: true });
  }, [focus, step !== null, spaces.length, here]);

  useEffect(() => {
    if (!lead || step) return;
    const idle = window.setTimeout(() => readAheadSpace(lead), 120);
    return () => window.clearTimeout(idle);
  }, [lead, step !== null]);

  return (
    <div className="page home-page home-scroll" data-page="home">
      <div className={`page-column mg home-column${hung ? "" : " stacked"}`} ref={column} onKeyDown={(event) => stepRows(event, rows(), true)}>
        {step && <SetupPart step={step} focus={focus} />}
        <Part head="Spaces" className={`home-spaces${spaces.length === 0 ? " empty" : ""}`}>
          <h1 className="visually-hidden">Spaces</h1>
          {spaces.length === 0 && (
            <p className="home-empty">A space is a folder of what you are learning from: notes, slides, past papers. Lessons, your record and the plan live beside them.</p>
          )}
          {spaces.length > 0 && (
            <div role="list" {...places}>
              {spaces.map(({ folder, name }) => {
                const open = tabs.some((tab) => tab.kind === "session" && tab.folder === folder);
                return (
                  <div role="listitem" key={folder}>
                    <button
                      className={`place${folder === here ? " chosen" : ""}`}
                      data-row=""
                      data-folder={folder}
                      data-drive={`workspace-${displayName(name)}`}
                      onFocus={() => {
                        setChosen(folder);
                        readAheadSpace(folder);
                      }}
                      onPointerEnter={() => readAheadSpace(folder)}
                      onClick={() => goWorkspace(folder)}
                    >
                      {open && <span className="open-dot" aria-hidden="true" />}
                      <span className="place-name">{displayName(name)}</span>
                      {open && <span className="visually-hidden">, a session is open</span>}
                      <span className="place-key" aria-hidden="true">
                        ↩
                      </span>
                    </button>
                  </div>
                );
              })}
            </div>
          )}
          {!step && <AddSpace key={spaces.length === 0 ? "first" : "more"} first={spaces.length === 0} />}
        </Part>
        {notes.length > 0 && (
          <div className="notices home-notices">
            {notes.map((text) => (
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
