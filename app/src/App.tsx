import { Suspense, useEffect, useSyncExternalStore } from "react";

import { api } from "./bridge";
import { onDocs } from "./docs";
import { loadTheRest, Session, SettingsPage } from "./later";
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

async function reveal() {
  void whenBuilt().then(() => api.firstFrame().catch(() => {}));
  await whenDrawn();
  void api.showWindow().catch(() => {});
  change({ drawn: true });
  loadTheRest();
}

const redraw = () => change();

export function App() {
  const state = useShell();
  const { tabs, active, panel, overlay } = state;
  const docs = useSyncExternalStore(onDocs, docsInFront);
  const front = shell.frontTab();
  const covered = overlay !== null;
  const folder = front.kind === "settings" ? null : front.folder;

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
      <div className="views">
        <div>
          {tabs.map((tab) => {
            const here = tab.key === active;
            if (tab.kind === "session" || !(here || state.drawn)) return null;
            return (
              <TabPage key={tab.key} tab={tab.key} front={here}>
                {tab.kind === "settings" ? (
                  <Suspense>
                    <SettingsPage />
                  </Suspense>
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
        <div>
          <Suspense>{tabs.map((tab) => tab.kind === "session" && <Session key={tab.key} tab={tab} />)}</Suspense>
        </div>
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
