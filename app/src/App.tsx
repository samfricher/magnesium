import { useEffect, useSyncExternalStore } from "react";

import { api } from "./bridge";
import { onDocs } from "./docs";
import { loadSession, loadSettings, useKit } from "./later";
import { docsInFront, keepWindowTold, onKey } from "./menu";
import { HomePage } from "./pages/Home";
import { PageNotes } from "./pages/PageNotes";
import { TabPage } from "./pages/TabPage";
import { Tabs } from "./pages/Tabs";
import { WorkspacePage } from "./pages/Workspace";
import { whenBuilt, whenDrawn } from "./reveal";
import * as shell from "./shell";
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
}

const redraw = () => change();

export function App() {
  const state = useShell();
  const { tabs, active, panel, overlay } = state;
  const docs = useSyncExternalStore(onDocs, docsInFront);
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
      <Tabs docs={docs} />
      <div className="views" aria-hidden={covered || undefined}>
        <div>
          {tabs.map((tab) => {
            const here = tab.key === active;
            if (tab.kind === "session" || !(here || state.drawn)) return null;
            return (
              <TabPage key={tab.key} tab={tab.key} front={here}>
                {tab.kind === "settings" ? (
                  settings && <settings.SettingsPage />
                ) : tab.folder ? (
                  <WorkspacePage key={tab.folder} folder={tab.folder} front={here} focus={here && !covered} />
                ) : (
                  <HomePage focus={here && !covered} />
                )}
                <PageNotes />
              </TabPage>
            );
          })}
        </div>
        <div>{lesson && tabs.map((tab) => tab.kind === "session" && <lesson.Session key={tab.key} tab={tab} />)}</div>
      </div>
      {state.dragging && folder && (
        <div className="veil" aria-hidden="true">
          <p>{front.kind === "session" ? "Drop to send with your next message" : `Drop to add to ${shell.folderName(folder)}'s material`}</p>
        </div>
      )}
      <div id="over">
        {overlay?.kind === "commands" && <Commands />}
        {overlay?.kind === "paste" && <PasteSheet folder={overlay.folder} />}
      </div>
    </div>
  );
}
