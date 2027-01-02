import { useEffect, useId, useMemo, useState } from "react";

import { api } from "../bridge";
import { useStable } from "../stable";
import type { ModelAt, ModelChoice, ModelOption } from "../types";
import { Popup } from "./Popup";

const effortWord = (level: string) => (level === "xhigh" ? "Extra high" : level.charAt(0).toUpperCase() + level.slice(1));
const withEffort = (name: string, effort?: string | null) => (effort ? `${name}\u00a0·\u00a0${effortWord(effort)}` : name);

function rowFor(models: ModelOption[], model: string): ModelOption | null {
  const matches = models.filter((row) => row.value === model || row.resolved === model);
  return matches.find((row) => row.current && row.value !== "default") ?? matches[0] ?? null;
}

function usualName({ models }: ModelChoice): string {
  const usual = models.find((row) => row.value === "default");
  return (usual && rowFor(models, usual.resolved ?? usual.value)?.name) ?? "its default";
}

function runsOn(choice: ModelChoice): string {
  const { models, pick, on, not_offered } = choice;
  const now = on ?? pick;
  if (!now || (!on && not_offered)) return usualName(choice);
  return withEffort(rowFor(models, now.model)?.name ?? (pick?.model === now.model ? pick.name : undefined) ?? now.model, now.effort);
}

function refusedWords(error: string, asked: string, effort: string | null, now: string): string {
  if (/did not answer in time|stopped before it answered|did not say which model/.test(error)) return `Claude Code didn’t answer, so this session stays on ${now}. Try again.`;
  if (effort && /did not change the effort|runs this session at /.test(error)) return `${asked} doesn’t take ${effortWord(effort).toLowerCase()} effort here. This session is on ${now}.`;
  if (/did not change the model|cannot be picked/.test(error)) return `${withEffort(asked, effort)} isn’t available to you. Pick another, or stay on ${now}.`;
  return `This session couldn’t move to ${withEffort(asked, effort)}. It stays on ${now}.`;
}

function notesOn(choice: ModelChoice, asking: boolean): string[] {
  const { models, on, pick, waiting = [], not_offered, failed } = choice;
  const now = on ? `This session is on ${runsOn(choice)}.` : `↩ starts on ${runsOn(choice)}.`;
  const notes: string[] = [];
  if (models.length === 0 && (asking || !failed)) notes.push(`Asking Claude Code for its models… ${now}`);
  else if (models.length === 0) notes.push(`Claude Code didn’t send its list of models. ${now} Open this again to ask once more.`);
  else if (on && !rowFor(models, on.model)) notes.push(`${now} It isn’t on Claude Code’s list now. Pick another to go on.`);
  else if (!on && not_offered && pick) notes.push(`${pick.name ?? pick.model} isn’t on Claude Code’s list now, so this session starts on ${usualName(choice)}. Your pick stays until you choose another.`);
  if (waiting.length > 0) notes.push(`These need a newer Claude Code: ${waiting.join(", ")}. Run “claude update” in Terminal, then open this list again.`);
  if (models.length > 0) notes.push(`Claude Code’s list for your account. ${on ? "A change holds from the tutor’s next reply, and new" : "New"} sessions start on your pick.`);
  return notes;
}

export type ModelMenu = { id: string; name: string | null; open: () => void; choice: ModelChoice | null; asking: boolean; changing: boolean; refused: string | null; change: (to: ModelOption, level: string | null) => void };

export function useModels(at: ModelAt): ModelMenu {
  const id = useId();
  const [choice, setChoice] = useState<ModelChoice | null>(null);
  const [asking, setAsking] = useState(false);
  const [changing, setChanging] = useState(false);
  const [refused, setRefused] = useState<string | null>(null);

  const known = useStable(() => api.sessionModels(at));
  const read = async () => {
    const now = await known().catch(() => null);
    if (!now) return;
    setChoice(now);
    if (now.models.length > 0 || asking) return;
    setAsking(true);
    await api.askModels().then(known).then(setChoice, () => {});
    setAsking(false);
  };
  useEffect(() => void read(), [at.folder, at.session, at.live]);
  const open = useStable(() => {
    setRefused(null);
    void read();
  });
  const change = useStable((to: ModelOption, level: string | null) => {
    if (changing || !choice) return;
    setChanging(true);
    const failed = (error: unknown) => {
      setRefused(refusedWords(String(error), to.name, level, runsOn(choice)));
      void read();
    };
    const changed = (now: ModelChoice) => {
      setChoice(now);
      setRefused(null);
    };
    void api.setSessionModel(at, to.value, level).then(changed, failed).finally(() => setChanging(false));
  });
  return useMemo(() => ({ id, name: choice && runsOn(choice), open, choice, asking, changing, refused, change }), [choice, asking, changing, refused]);
}

type RowProps = { row: ModelOption; chosen: boolean; effort: string | null; onChange: ModelMenu["change"] };

function ModelRow({ row, chosen, effort, onChange }: RowProps) {
  const efforts = row.efforts ?? [];
  return (
    <div>
      <button
        type="button"
        className={`row model-row${chosen ? " on" : ""}`}
        aria-pressed={chosen}
        data-nav
        data-drive="model-row"
        data-value={row.value}
        title={row.description || undefined}
        onClick={() => onChange(row, effort && efforts.includes(effort) ? effort : null)}
      >
        <span className="row-mark" aria-hidden="true">
          {chosen ? "✓" : ""}
        </span>
        <span className="row-label">
          {row.name}
          {row.description && <span className="model-say">{row.description}</span>}
        </span>
      </button>
      {chosen && efforts.length > 0 && (
        <div className="model-effort" role="radiogroup" aria-label={`Effort for ${row.name}`}>
          <span className="model-effort-name">Effort</span>
          {[null, ...efforts].map((level) => (
            <button
              key={level}
              type="button"
              role="radio"
              aria-checked={effort === level}
              className={`segment${effort === level ? " chosen" : ""}`}
              data-drive="model-effort"
              data-level={level ?? "usual"}
              title={level ? undefined : "Claude Code’s own effort for this model"}
              onClick={() => onChange(row, level)}
            >
              {level ? effortWord(level) : "Usual"}
            </button>
          ))}
        </div>
      )}
    </div>
  );
}

export function ModelList({ id, choice, asking, changing, refused, open, change }: ModelMenu) {
  const now = choice && (choice.on ?? choice.pick);
  const chosen = choice && now && rowFor(choice.models, now.model);
  const draw = (row: ModelOption) => <ModelRow key={row.value} row={row} chosen={row === chosen} effort={now?.effort ?? null} onChange={change} />;
  const older = choice?.models.filter((row) => !row.current) ?? [];
  return (
    <Popup id={id} className="model-list" role="dialog" label="The model this session runs on" busy={changing} onOpen={open}>
      {choice?.models.filter((row) => row.current).map(draw)}
      {older.length > 0 && (
        <details>
          <summary className="row model-fold" data-nav data-drive="model-older">
            <span className="row-mark" aria-hidden="true" />
            <span className="row-label">Older models</span>
            <span className="row-hint">{older.length} ›</span>
          </summary>
          {older.map(draw)}
        </details>
      )}
      {choice && notesOn(choice, asking).map((text) => (
        <p key={text} className="model-note">
          {text}
        </p>
      ))}
      {refused && (
        <p className="model-note" role="alert">
          {refused}
        </p>
      )}
    </Popup>
  );
}
