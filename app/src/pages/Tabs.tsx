import { memo, useEffect, useRef } from "react";

import { Line } from "../surface/Line";

export type TabView = {
  key: string;
  kind: "home" | "session" | "settings";
  title: string;
  keyName: string;
  busy: boolean;
  asking: boolean;
  folder: string | null;
};

export type Crumb = { label: string; title: string; run: () => void };

export const tabId = (key: string) => `tab-${key}`;

type Props = {
  tabs: TabView[];
  active: string;
  strip: boolean;
  crumb: Crumb | null;
  plan: boolean | null;
  planKey: string;
  flip: string | null;
  flipKey: string;
  onFlip: () => void;
  settings: boolean;
  settingsKey: string;
  onPick: (key: string) => void;
  onClose: (key: string) => void;
  onPlan: () => void;
  onSettings: () => void;
};

export const Tabs = memo(function Tabs(props: Props) {
  const list = useRef<HTMLDivElement>(null);
  const buttons = () => Array.from(list.current?.querySelectorAll<HTMLButtonElement>('[role="tab"]') ?? []);

  useEffect(() => {
    if (!props.strip) return;
    list.current?.querySelector<HTMLElement>('[role="tab"][aria-selected="true"]')?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }, [props.active, props.tabs.length, props.strip]);

  const keysOnSettings = useRef(false);
  useEffect(() => {
    if (props.active !== "settings" || !keysOnSettings.current) return;
    keysOnSettings.current = false;
    document.querySelector<HTMLElement>('[data-page="settings"] button, [data-page="settings"] input')?.focus();
  }, [props.active]);

  const onKeyDown = (event: React.KeyboardEvent<HTMLButtonElement>, at: number) => {
    if (event.metaKey || event.ctrlKey || event.altKey) return;
    const all = buttons();
    const go = (to: number) => {
      event.preventDefault();
      all[(to + all.length) % all.length]?.focus();
    };
    if (event.key === "ArrowRight") go(at + 1);
    else if (event.key === "ArrowLeft") go(at - 1);
    else if (event.key === "Home") go(0);
    else if (event.key === "End") go(all.length - 1);
    else if (event.key === "Delete" || event.key === "Backspace") {
      event.preventDefault();
      all[at > 0 ? at - 1 : 1]?.focus();
      props.onClose(shown[at].key);
    }
  };

  const shown = props.tabs.filter((tab) => tab.kind !== "settings");

  return (
    <header className={`bar${props.strip ? " with-strip" : ""}`} data-tauri-drag-region onMouseDown={(event) => event.preventDefault()}>
      {props.crumb && (
        <button type="button" className="crumb" data-drive="crumb" title={props.crumb.title} onClick={props.crumb.run}>
          <span className="crumb-mark" aria-hidden="true">
            ‹
          </span>
          <Line text={props.crumb.label} />
        </button>
      )}
      <div className="tabs" role="tablist" aria-label="Open tabs" ref={list} hidden={!props.strip} data-tauri-drag-region>
        {shown.map((tab, at) => {
          const here = tab.key === props.active;
          return (
            <span key={tab.key} className={`tab${here ? " here" : ""}${tab.kind === "home" ? " home" : ""}`} data-kind={tab.kind}>
              <button
                type="button"
                role="tab"
                id={tabId(tab.key)}
                aria-selected={here}
                tabIndex={here ? 0 : -1}
                className="tab-button"
                data-drive={`tab-${at + 1}`}
                title={`${tab.title}${tab.keyName ? `   ${tab.keyName}` : ""}`}
                onClick={() => props.onPick(tab.key)}
                onKeyDown={(event) => onKeyDown(event, at)}
                onAuxClick={(event) => event.button === 1 && props.onClose(tab.key)}
              >
                {tab.asking ? <span className="ask-dot" aria-hidden="true" /> : tab.busy && <span className="live-dot" aria-hidden="true" />}
                <span className="tab-name">
                  <Line text={tab.title} />
                </span>
                {tab.asking ? <span className="visually-hidden">, the tutor waits for you</span> : tab.busy && <span className="visually-hidden">, the tutor is writing</span>}
              </button>
              {tab.kind !== "home" && (
                <button type="button" className="tab-close" data-drive={`close-tab-${at + 1}`} aria-hidden="true" tabIndex={-1} title="Close   ⌘W" onClick={() => props.onClose(tab.key)}>
                  ×
                </button>
              )}
            </span>
          );
        })}
      </div>
      <div className="bar-end">
        {props.flip !== null && (
          <button type="button" className="bar-act" data-drive="flip" title={`Switch to the ${props.flip.toLowerCase()}   ${props.flipKey}`} onClick={props.onFlip}>
            {props.flip}
          </button>
        )}
        {props.plan !== null && (
          <button
            type="button"
            className={props.plan ? "bar-act on" : "bar-act"}
            data-drive="plan-toggle"
            aria-expanded={props.plan}
            aria-controls={props.plan ? "plan-panel" : undefined}
            title={`${props.plan ? "Hide" : "Show"} the plan, this session’s record and the documents open in it   ${props.planKey}`}
            onClick={props.onPlan}
          >
            Plan
          </button>
        )}
        {props.settings && (
          <button
            type="button"
            className="bar-act"
            data-drive="settings"
            title={`Settings   ${props.settingsKey}`}
            onClick={(event) => {
              keysOnSettings.current = document.activeElement === event.currentTarget;
              props.onSettings();
            }}
          >
            Settings
          </button>
        )}
      </div>
    </header>
  );
});
