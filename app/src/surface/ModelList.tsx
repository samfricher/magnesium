import { useEffect, useId, useMemo, useRef, useState } from "react";

import { api } from "../bridge";
import { useStable } from "../stable";
import { PROVIDERS, type ModelAt, type ModelChoice, type ModelOption, type Provider } from "../types";
import { useShell } from "../state";
import { openSettings, releaseTutor } from "../shell";
import { providers } from "./Accounts";
import { Popup, toggleMenu } from "./Popup";

const effortWord = (level: string) => (level === "xhigh" ? "Extra high" : level.charAt(0).toUpperCase() + level.slice(1));
const withEffort = (name: string, effort?: string | null) => (effort ? `${name}\u00a0·\u00a0${effortWord(effort)}` : name);

function rowFor(models: ModelOption[], model: string): ModelOption | null {
  const matches = models.filter((row) => row.value === model || row.resolved === model);
  return matches.find((row) => row.current && row.value !== "default") ?? matches[0] ?? null;
}

function current(choice: ModelChoice) {
  return (choice.provider && choice.catalogs[choice.provider]?.models) ?? [];
}

function usualName(choice: ModelChoice): string {
  const models = current(choice);
  const usual = models.find((row) => row.value === "default");
  return (usual && rowFor(models, usual.resolved ?? usual.value)?.name) ?? (choice.provider ? providers[choice.provider].name : "Choose model");
}

function runsOn(choice: ModelChoice): string {
  const { pick, on, not_offered } = choice;
  const models = current(choice);
  const now = on ?? pick;
  if (!now || (!on && not_offered)) return usualName(choice);
  return withEffort(rowFor(models, now.model)?.name ?? (pick?.model === now.model ? pick.name : undefined) ?? now.model, now.effort);
}

function refusedWords(error: string, asked: string, effort: string | null, now: string): string {
  if (/did not answer in time|stopped before it answered|did not say which model/.test(error)) return `The provider didn’t answer, so this session stays on ${now}. Try again.`;
  if (effort && /did not change the effort|runs this session at /.test(error)) return `${asked} doesn’t take ${effortWord(effort).toLowerCase()} effort here. This session is on ${now}.`;
  if (/did not change the model|cannot be picked/.test(error)) return `${withEffort(asked, effort)} isn’t available to you. Pick another, or stay on ${now}.`;
  return `This session couldn’t move to ${withEffort(asked, effort)}. It stays on ${now}.`;
}

export type ModelMenu = { id: string; name: string | null; open: () => void; choice: ModelChoice | null; asking: boolean; changing: boolean; refused: string | null; change: (provider: Provider, to: ModelOption, level: string | null) => void };

export function useModels(at: ModelAt): ModelMenu {
  const id = useId();
  const { setup, active } = useShell();
  const revision = useRef(0);
  const [choice, setChoice] = useState<ModelChoice | null>(null);
  const [asking, setAsking] = useState(false);
  const [changing, setChanging] = useState(false);
  const [refused, setRefused] = useState<string | null>(null);

  const known = useStable(() => api.sessionModels(at));
  const read = async (refresh = false) => {
    if (!setup) return;
    const query = ++revision.current;
    const now = await known().catch(() => null);
    if (!now || query !== revision.current) return;
    setChoice(now);
    const fetch = PROVIDERS.filter((p) => setup.accounts[p]?.signed_in && (refresh || !now.catalogs[p]?.models.length));
    setAsking(!!fetch.length);
    if (!fetch.length) return;
    await Promise.allSettled(fetch.map(api.askModels));
    const next = await known().catch(() => null);
    if (query !== revision.current) return;
    if (next) setChoice(next);
    setAsking(false);
  };
  useEffect(() => void read(), [at.folder, at.session, at.live, setup?.accounts, active]);
  const open = useStable(() => {
    setRefused(null);
    void read(true);
  });
  const change = useStable((provider: Provider, to: ModelOption, level: string | null) => {
    if (changing || !choice) return;
    revision.current++;
    setAsking(false);
    setChanging(true);
    const failed = (error: unknown) => {
      setRefused(refusedWords(String(error), to.name, level, runsOn(choice)));
      void read();
    };
    const changed = (now: ModelChoice) => {
      if (at.live && choice.provider !== provider) releaseTutor();
      setChoice(now);
      setRefused(null);
    };
    void api.setSessionModel(at, provider, to.value, level).then(changed, failed).finally(() => setChanging(false));
  });
  const connected = choice?.provider && setup?.accounts[choice.provider]?.signed_in;
  return useMemo(() => ({ id, name: choice && (connected ? runsOn(choice) : "Choose model"), open, choice, asking, changing, refused, change }), [choice, connected, asking, changing, refused]);
}

export function ModelList({ id, choice, asking, changing, refused, open, change }: ModelMenu) {
  const [query, setQuery] = useState("");
  const { setup } = useShell();
  const connected = PROVIDERS.filter((p) => setup?.accounts[p]?.signed_in);
  const provider = choice?.provider;
  const now = choice?.on ?? choice?.pick;
  const chosen = choice && provider && connected.includes(provider) && now && rowFor(current(choice), now.model);
  const effort = now?.effort ?? null;
  const search = query.trim().toLowerCase();
  const groups = connected.map((p) => {
    const list = choice?.catalogs[p];
    const name = providers[p].name;
    const all = list?.models ?? [];
    const rows = all.filter((row) =>
      (row.value !== "default" || rowFor(all, row.resolved ?? row.value) === row) &&
      `${name} ${row.name} ${row.value} ${row.resolved ?? ""}`.toLowerCase().includes(search)
    );
    if (list?.models.length && !rows.length) return null;
    const more = search ? [] : rows.filter((row, index) => row !== chosen && (!row.current || (connected.length > 1 && index >= 4)));
    const draw = (row: ModelOption) => (
      <button type="button" key={row.value} className={`row model-row${row === chosen ? " on" : ""}`}
        aria-pressed={row === chosen} title={row.description || undefined}
        data-nav data-drive="model-row" data-value={row.value} data-provider={p}
        onClick={() => change(p, row, effort && row.efforts?.includes(effort) ? effort : null)}>
        <span className="row-mark" aria-hidden="true">{row === chosen ? "✓" : ""}</span>
        <span className="row-label">{row.name}</span>
      </button>
    );
    return (
      <div key={p} role="group" aria-label={name}>
        <div className="model-provider">{name}</div>
        {!rows.length && <p className="model-note">{!asking && list?.failed ? "Couldn’t load models. Reopen to retry." : "Loading…"}</p>}
        {rows.filter((row) => !more.includes(row)).map(draw)}
        {more.length > 0 && (
          <details>
            <summary className="row model-fold" data-nav data-drive="model-older">
              <span className="row-mark" aria-hidden="true">›</span>
              <span className="row-label">Show {more.length} more</span>
            </summary>
            {more.map(draw)}
          </details>
        )}
      </div>
    );
  });
  return (
    <Popup id={id} className="model-list" role="dialog" label="Choose a model" busy={changing} onOpen={() => { setQuery(""); open(); }}>
      <input type="search" autoComplete="off" spellCheck={false} placeholder="Search models or providers" aria-label="Search models" value={query} onChange={(event) => setQuery(event.target.value)}
        onKeyDown={(event) => {
          if (event.key === "Enter" && search) document.getElementById(id)?.querySelector<HTMLButtonElement>(".model-row")?.click();
        }} />
      <div className="model-results">
        {groups.some(Boolean) ? groups : <p className="model-note">{connected.length ? "No matching models" : "Connect a subscription in Settings"}</p>}
        {choice?.waiting?.length && connected.includes("claude") ? <p className="model-note">Update Claude Code for {choice.waiting.join(", ")}.</p> : null}
      </div>
      {refused ? <p className="model-note" role="alert">{refused}</p> : choice && !chosen && now && provider && connected.includes(provider) && current(choice).length > 0 && (
        <p className="model-note">{now.model} is unavailable. Choose another model.</p>
      )}
      <div className="model-controls">
        {provider && chosen && !!chosen.efforts?.length && (
          <label>Effort
            <select aria-label={`Effort for ${chosen.name}`} data-drive="model-effort" value={effort ?? ""} onKeyDown={(event) => event.stopPropagation()} onChange={(event) => change(provider,chosen,event.target.value || null)}>
              <option value="">Usual</option>
              {chosen.efforts.map((level) => <option key={level} value={level}>{effortWord(level)}</option>)}
            </select>
          </label>
        )}
        <button type="button" className="plain" onClick={() => { toggleMenu(id); openSettings(); }}>Subscriptions</button>
      </div>
    </Popup>
  );
}
