import { useEffect } from "react";

import { api, isDemo } from "./bridge";
import { fitPanelWidth } from "./docs";
import { loadSession, loadSettings, useKit } from "./later";
import { docsInFront, keepWindowTold, onKey } from "./menu";
import { HomePage } from "./pages/Home";
import { TabPage } from "./pages/TabPage";
import { Tabs } from "./pages/Tabs";
import { WorkspacePage } from "./pages/Workspace";
import { whenBuilt, whenDrawn } from "./reveal";
import * as shell from "./shell";
import { onPanelWidth } from "./space";
import { change, useShell } from "./state";
import { Commands } from "./surface/Commands";
import { PasteSheet } from "./surface/Sheets";

const SETTINGS_AFTER_MS = 400;

async function reveal() {
  void whenBuilt().then(() => api.firstFrame().catch(() => {}));
  await whenDrawn();
  void api.showWindow().catch(() => {});
  change({ drawn: true });
  window.setTimeout(() => change({ idle: true }), SETTINGS_AFTER_MS);
  if (!isDemo) return;
  await shell.setupWait;
  await (await import("./demo")).startFromAddress();
  document.documentElement.dataset.shot = "ready";
}

const redraw = () => change();

export function App() {
  const state = useShell();
  const { tabs, active, panel, overlay } = state;
  const front = shell.frontTab();
  const covered = overlay !== null;
  const folder = front.kind === "settings" ? null : front.folder;
  const lesson = useKit(loadSession, state.drawn || tabs.some((tab) => tab.kind === "session"));
  const settings = useKit(loadSettings, state.idle || tabs.some((tab) => tab.kind === "settings"));

  useEffect(() => {
    window.addEventListener("keydown", onKey);
    window.addEventListener("resize", redraw);
    const stop = keepWindowTold();
    void reveal();
    return () => {
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("resize", redraw);
      stop();
    };
  }, []);

  return (
    <div className="app" data-active={front.kind} data-panel={panel ? "shown" : "hidden"}>
      <Tabs docs={docsInFront()} />
      <div className="views" aria-hidden={covered || undefined}>
        {tabs.map((tab) => {
          const here = tab.key === active;
          if (tab.kind === "session" || !(here || state.drawn)) return null;
          if (tab.kind === "settings" && !settings) return null;
          return (
            <TabPage key={tab.key} tab={tab.key} front={here}>
              {tab.kind === "settings" ? (
                settings && <settings.SettingsPage front={here} />
              ) : tab.folder ? (
                <WorkspacePage key={tab.folder} folder={tab.folder} front={here} focus={here && !covered} />
              ) : (
                <HomePage focus={here && !covered} />
              )}
              {tab.kind === "home" && tab.folder && <PageNotes />}
            </TabPage>
          );
        })}
        {lesson &&
          tabs.map(
            (tab) =>
              tab.kind === "session" && (
                <lesson.Session
                  key={tab.key}
                  tab={tab}
                  active={tab.key === active}
                  live={tab.key === state.live}
                  api={api}
                  setup={state.setup}
                  setupWait={shell.setupWait}
                  prefs={state.prefs}
                  panel={panel}
                  covered={covered}
                  elsewhereBusy={state.busy !== null && state.busy !== tab.key}
                  claim={shell.claim}
                  register={shell.register}
                  onSession={shell.onSession}
                  onTitle={shell.onTitle}
                  onBusy={shell.onBusy}
                  onAsking={shell.onAsking}
                  onSignIn={shell.signIn}
                  panelWidth={fitPanelWidth(state.panelWidth)}
                  onPanelWidth={onPanelWidth}
                  onShowPanel={shell.onShowPanel}
                  onDocsChange={redraw}
                  onTaskChange={shell.onTaskChange}
                  onAnswerPage={shell.onAnswerPage}
                  onStarted={shell.onStarted}
                />
              ),
          )}
      </div>
      {state.dragging && folder && (
        <div className="veil" aria-hidden="true">
          <p>{front.kind === "session" ? "Drop to send with your next message" : `Drop to add to ${shell.folderName(folder)}'s material`}</p>
        </div>
      )}
      {overlay?.kind === "commands" && <Commands />}
      {overlay?.kind === "paste" && <PasteSheet folder={overlay.folder} />}
    </div>
  );
}

function PageNotes() {
  const { notes } = useShell();
  if (notes.length === 0) return null;
  return (
    <div className="page-notes notices">
      {notes.map((text) => (
        <p key={text} className="record note">
          {text}{" "}
          <button className="plain" onClick={() => change({ notes: notes.filter((each) => each !== text) })}>
            Dismiss
          </button>
        </p>
      ))}
    </div>
  );
}
