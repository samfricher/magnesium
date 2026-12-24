import { useEffect, useRef } from "react";

import type { Docs } from "../docs";
import { keyName } from "../prefs";
import { activate, closeTab, crumb, frontTab, openSettings, run, showSpace, tabTitle } from "../shell";
import { useShell, type Tab } from "../state";
import { Line } from "../surface/Line";

export const tabId = (key: string) => `tab-${key}`;

const byKeys = (event: React.KeyboardEvent) => !event.metaKey && !event.ctrlKey && !event.altKey;

function TabButton({ tab, at, onKeyDown }: { tab: Tab; at: number; onKeyDown: (event: React.KeyboardEvent) => void }) {
  const { active, busy, lessons, prefs } = useShell();
  const here = tab.key === active;
  const title = tabTitle(tab);
  const own = Object.values(prefs.keys).includes(`cmd+${at + 1}`);
  const keys = at < 9 && !own ? `⌘${at + 1}` : tab.kind === "home" && tab.folder === null ? keyName(prefs.keys.home) : "";
  const waits = lessons[tab.key]?.asking ? "ask" : tab.key === busy ? "live" : null;
  const pick = () => (here && tab.kind === "home" && tab.folder ? showSpace(null, tab) : activate(tab.key));
  return (
    <span className={`tab${here ? " here" : ""}${tab.kind === "home" ? " home" : ""}`} data-kind={tab.kind}>
      <button
        type="button"
        role="tab"
        id={tabId(tab.key)}
        aria-selected={here}
        tabIndex={here ? 0 : -1}
        className="tab-button"
        data-drive={`tab-${at + 1}`}
        title={keys ? `${title}   ${keys}` : title}
        onClick={pick}
        onKeyDown={onKeyDown}
        onAuxClick={(event) => event.button === 1 && void closeTab(tab.key)}
      >
        {waits && <span className={`${waits}-dot`} aria-hidden="true" />}
        <span className="tab-name">
          <Line text={title} />
        </span>
        {waits && <span className="visually-hidden">{waits === "ask" ? ", the tutor waits for you" : ", the tutor is writing"}</span>}
      </button>
      {tab.kind !== "home" && (
        <button type="button" className="tab-close" data-drive={`close-tab-${at + 1}`} aria-hidden="true" tabIndex={-1} title="Close   ⌘W" onClick={() => void closeTab(tab.key)}>
          ×
        </button>
      )}
    </span>
  );
}

function flipsTo(docs: Docs | null, panel: boolean): string | null {
  const inSession = frontTab().kind === "session";
  if (!docs?.expanded || !(inSession ? panel : docs.open.length > 0)) return null;
  return docs.lessonFront ? "Document" : inSession ? "Lesson" : "Page";
}

export function Tabs({ docs }: { docs: Docs | null }) {
  const { tabs, active, panel, prefs } = useShell();
  const list = useRef<HTMLDivElement>(null);
  const front = frontTab();
  const back = crumb();
  const flip = flipsTo(docs, panel);
  const shown = tabs.filter((tab) => tab.kind !== "settings");
  const strip = shown.length >= 3 || shown.filter((tab) => tab.kind === "home").length >= 2;

  useEffect(() => {
    if (strip) list.current?.querySelector('[role="tab"][aria-selected="true"]')?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }, [active, tabs.length, strip]);

  const onKeyDown = (at: number) => (event: React.KeyboardEvent) => {
    const to = { ArrowRight: at + 1, ArrowLeft: at - 1, Home: 0, End: shown.length - 1, Delete: at > 0 ? at - 1 : 1, Backspace: at > 0 ? at - 1 : 1 }[event.key];
    if (to === undefined || !byKeys(event)) return;
    event.preventDefault();
    list.current?.querySelectorAll<HTMLElement>('[role="tab"]')[(to + shown.length) % shown.length]?.focus();
    if (event.key === "Delete" || event.key === "Backspace") void closeTab(shown[at].key);
  };

  const toSettings = (event: React.MouseEvent) => {
    const keysOn = document.activeElement === event.currentTarget;
    openSettings();
    if (keysOn) window.requestAnimationFrame(() => document.querySelector<HTMLElement>('[data-page="settings"] button, [data-page="settings"] input')?.focus());
  };

  return (
    <header className={`bar${strip ? " with-strip" : ""}`} data-tauri-drag-region onMouseDown={(event) => event.preventDefault()}>
      {back && (
        <button type="button" className="crumb" data-drive="crumb" title={back.title} onClick={back.run}>
          <span className="crumb-mark" aria-hidden="true">
            ‹
          </span>
          <Line text={back.label} />
        </button>
      )}
      <div className="tabs" role="tablist" aria-label="Open tabs" ref={list} hidden={!strip} data-tauri-drag-region>
        {shown.map((tab, at) => (
          <TabButton key={tab.key} tab={tab} at={at} onKeyDown={onKeyDown(at)} />
        ))}
      </div>
      <div className="bar-end">
        {flip !== null && (
          <button type="button" className="bar-act" data-drive="flip" title={`Switch to the ${flip.toLowerCase()}   ${keyName(prefs.keys["flip-panel"])}`} onClick={() => run("flip-panel")}>
            {flip}
          </button>
        )}
        {front.kind === "session" && (
          <button
            type="button"
            className={panel ? "bar-act on" : "bar-act"}
            data-drive="plan-toggle"
            aria-expanded={panel}
            aria-controls={panel ? "plan-panel" : undefined}
            title={`${panel ? "Hide" : "Show"} the plan, this session’s record and the documents open in it   ${keyName(prefs.keys.plan)}`}
            onClick={() => run("plan")}
          >
            Plan
          </button>
        )}
        {front.kind === "home" && front.folder === null && (
          <button type="button" className="bar-act" data-drive="settings" title={`Settings   ${keyName(prefs.keys.settings)}`} onClick={toSettings}>
            Settings
          </button>
        )}
      </div>
    </header>
  );
}
