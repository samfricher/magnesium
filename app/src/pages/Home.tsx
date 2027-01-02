import { useLayoutEffect, useRef, useState } from "react";

import { api } from "../bridge";
import { checkAgain, findFolders, goWorkspace, mostRecent, newFolder, pickFolder } from "../shell";
import { onPage } from "../stable";
import { useShell } from "../state";
import { Accounts } from "../surface/Accounts";
import { displayName } from "../words";
import { Part, stepRows, useMargin, usePlacesFocus } from "./Margin";

const GUIDE = "https://github.com/samfricher/magnesium/blob/main/docs/install.md";
function SetupPart() {
  const { setup } = useShell();
  if (!setup) return null;
  return (
    <Part head="Set up" className="home-setup" label="This Mac">
      {setup.runtime.state !== "ready" ? (
        <>
          <h1 className="setup-step">Magnesium could not set up the study tools</h1>
          <p className="mg-controls">
            <button className="mg-start" onClick={() => void api.openUrl(GUIDE)}>Open the install guide</button>
            <button className="mg-act" onClick={() => void checkAgain()}>Check again</button>
          </p>
        </>
      ) : (
        <>
          <h1 className="setup-step">Connect your subscriptions</h1>
          <Accounts welcome />
        </>
      )}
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
  const { spaces, setup, tabs } = useShell();
  const places = usePlacesFocus();
  const column = useRef<HTMLDivElement>(null);
  const [chosen, setChosen] = useState<string | null>(null);
  const step = !!setup && (setup.runtime.state !== "ready" || !Object.values(setup.accounts).some((account) => account.signed_in));
  const lead = mostRecent(spaces)?.folder;
  const here = spaces.find((space) => space.folder === chosen)?.folder ?? lead;
  const hung = useMargin(column, ".home-scroll", [spaces.length, step]);
  const rows = () => Array.from(onPage(column).querySelectorAll<HTMLElement>("[data-row]"));

  useLayoutEffect(() => {
    if (!focus || step || onPage(column).contains(document.activeElement)) return;
    (rows().find((row) => row.dataset.folder === here) ?? rows()[0])?.focus({ preventScroll: true });
  }, [focus, step, spaces.length, here]);

  return (
    <div className="page home-page home-scroll" data-page="home">
      <div className={`page-column mg home-column${hung ? "" : " stacked"}`} ref={column} onKeyDown={(event) => stepRows(event, rows(), true)}>
        {(step || spaces.length === 0) && <SetupPart />}
        {(!step || spaces.length > 0) && <Part head="Spaces" className={`home-spaces${spaces.length === 0 ? " empty" : ""}`}>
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
                      onFocus={() => setChosen(folder)}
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
          {setup && !step && <AddSpace key={spaces.length === 0 ? "first" : "more"} first={spaces.length === 0} />}
        </Part>}
      </div>
    </div>
  );
}
