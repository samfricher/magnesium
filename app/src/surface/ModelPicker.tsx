import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";

import { api } from "../bridge";
import { useClosing, useStable } from "../stable";
import type { ModelAt, ModelChoice, ModelOption } from "../types";

const EFFORT_WORDS: Record<string, string> = { low: "Low", medium: "Medium", high: "High", xhigh: "Extra high", max: "Max" };

const effortWord = (level: string) => EFFORT_WORDS[level] ?? level.charAt(0).toUpperCase() + level.slice(1);
const withEffort = (name: string, effort?: string | null) => (effort ? `${name}\u00a0·\u00a0${effortWord(effort)}` : name);
const idOf = (row: ModelOption) => row.resolved ?? row.value;

function rowFor(models: ModelOption[], model: string): ModelOption | null {
  const matches = models.filter((row) => idOf(row) === model || row.value === model);
  return matches.find((row) => row.current && row.value !== "default") ?? matches.find((row) => row.value === "default") ?? matches[0] ?? null;
}

function usualName({ models }: ModelChoice): string | null {
  const usual = models.find((row) => row.value === "default");
  return usual ? (rowFor(models, idOf(usual)) ?? usual).name : null;
}

function startsOn(choice: ModelChoice): string {
  const { models, pick } = choice;
  const usual = usualName(choice) ?? "Default model";
  if (!pick) return usual;
  if (choice.not_offered) return `${usual}, for now`;
  return withEffort(rowFor(models, pick.model)?.name ?? pick.name ?? pick.model, pick.effort);
}

function runsOn(choice: ModelChoice): string {
  const { models, on, pick } = choice;
  if (!on) return startsOn(choice);
  return withEffort(rowFor(models, on.model)?.name ?? (pick?.model === on.model ? pick.name : undefined) ?? on.model, on.effort);
}

type Refused = { error: string; name?: string; effort: string | null };

function refusedWords({ error, name, effort }: Refused, now: string): string {
  const said = error.replace(/^Error: /, "");
  const keep = (words: string) => words.replace(/ /g, "\u00a0");
  const stays = keep(now);
  const asked = name ? keep(withEffort(name, effort)) : "That model";
  if (/(did not answer in time|stopped before it answered|did not say which model)/.test(said)) return `Claude Code didn’t answer, so this session stays on ${stays}. Try again.`;
  if (/^Claude Code did not change the effort|^Claude Code runs this session at /.test(said))
    return `${name ? keep(name) : "That model"} doesn’t take ${effortWord(effort ?? "").toLowerCase()} effort here. This session is on ${stays}.`;
  if (/^Claude Code did not change the model|^That model cannot be picked/.test(said)) return `${asked} isn’t available to you. Pick another, or stay on ${stays}.`;
  return `This session couldn’t move to ${asked}. It stays on ${stays}.`;
}

function notesOn(choice: ModelChoice, asking: boolean): string[] {
  const { models, on, pick, waiting } = choice;
  const notes: string[] = [];
  if (models.length === 0) {
    const now = on ? `This session is on ${runsOn(choice)}.` : `↩ starts on ${pick ? startsOn(choice) : "its default"}.`;
    const failed = `Claude Code didn’t send its list of models. ${now} Open this again to ask once more.`;
    notes.push(asking || !choice.failed ? `Asking Claude Code for its models… ${now}` : failed);
  } else if (on && !rowFor(models, on.model)) {
    const name = pick?.model === on.model ? pick.name : null;
    const which = name ? `${name}, which isn’t` : "a model that isn’t";
    notes.push(`This session is on ${which} on Claude Code’s list now. Pick another to go on.`);
  } else if (!on && choice.not_offered && pick) {
    const instead = usualName(choice) ?? "its default";
    notes.push(`${pick.name ?? pick.model} isn’t on Claude Code’s list now, so this session starts on ${instead}. Your pick stays until you choose another.`);
  }
  if (waiting?.length) {
    const names = new Intl.ListFormat("en").format(waiting);
    notes.push(`${names} ${waiting.length > 1 ? "need" : "needs"} a newer Claude Code. Run “claude update” in Terminal, then open this list again.`);
  }
  return notes;
}

function footing({ on }: ModelChoice): string {
  if (!on) return "Claude Code’s list for your account. Your pick is kept for the next session.";
  if (on.live) return "Claude Code’s list for your account. A change holds from the tutor’s next reply, and new sessions start on it.";
  return "Claude Code’s list for your account. This session goes on with your pick when you next write, and new sessions start on it.";
}

type Room = { below: boolean; height: number; scrolls: boolean; top: number | null; shift: number };

function roomFor(list: HTMLElement, line: HTMLElement): Room {
  const box = line.getBoundingClientRect();
  const top = document.querySelector(".bar")?.getBoundingClientRect().bottom ?? 0;
  const above = box.top - top - 40;
  const under = window.innerHeight - box.bottom - 16;
  const wanted = list.scrollHeight + list.offsetHeight - list.clientHeight;
  const menu = line.querySelector(":scope > .plus-menu");
  const below = menu ? menu.classList.contains("below") : line.classList.contains("first") || (above < wanted && under > above);
  const frame = ((list.offsetParent as HTMLElement | null) ?? line).getBoundingClientRect();
  const shift = Math.max(0, 8 - (frame.left + list.offsetLeft));
  const floor = top + 8;
  const ceiling = window.innerHeight - 16;
  const beside = below ? under : above;
  const over = wanted > beside && ceiling - floor > Math.max(under, above);
  const from = Math.max(floor, ceiling - wanted);
  const height = over ? ceiling - from : Math.max(160, beside);
  return { below, height, scrolls: wanted > height + 1, top: over ? from - frame.top : null, shift };
}

const placed = ({ height, top, shift }: Room) => ({
  maxHeight: height,
  ...(top === null ? {} : { top, bottom: "auto" }),
  ...(shift > 0 ? { translate: `${shift}px 0` } : {}),
});

type Props = { at: ModelAt; onClose: () => void };

export type ModelPicker = { name: string | null; list: ReactNode; open: boolean; toggle: () => void };

export function useModelPicker({ at, onClose }: Props): ModelPicker {
  const [choice, setChoice] = useState<ModelChoice | null>(null);
  const [open, setOpen] = useState(false);
  const [older, setOlder] = useState(false);
  const [refused, setRefused] = useState<Refused | null>(null);
  const [changing, setChanging] = useState(false);
  const [asking, setAsking] = useState(false);
  const [room, setRoom] = useState<Room | null>(null);
  const [atEnd, setAtEnd] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  const asked = useRef(false);

  const known = useStable(() => api.sessionModels(at));
  const read = async () => {
    try {
      const now = await known();
      setChoice(now);
      if (now.models.length > 0 || asked.current) return;
    } catch {
      return setChoice(null);
    }
    asked.current = true;
    setAsking(true);
    await api
      .askModels()
      .then(known)
      .then(setChoice)
      .catch(() => {});
    setAsking(false);
  };
  useEffect(() => void read(), [at.folder, at.session, at.live]);

  const close = (back: boolean) => {
    setOpen(false);
    setOlder(false);
    setRefused(null);
    if (back) onClose();
  };
  const toggle = () => {
    if (open) return close(true);
    if (!asking) asked.current = false;
    void read();
    setOpen(true);
  };
  useClosing(open, (target) => box.current?.contains(target), close);

  useLayoutEffect(() => {
    if (open) (box.current?.querySelector<HTMLElement>("[data-nav].on") ?? box.current?.querySelector<HTMLElement>("[data-nav]"))?.focus();
  }, [open, older, choice === null, choice?.models.length]);
  useLayoutEffect(() => {
    const line = box.current?.parentElement;
    if (!open || !box.current || !line) return setRoom(null);
    setRoom(roomFor(box.current, line));
    setAtEnd(false);
  }, [open, older, choice]);

  if (!choice) return { name: null, list: null, open, toggle };
  const { models, on, pick } = choice;
  if (!open) return { name: runsOn(choice), list: null, open, toggle };

  const model = on?.model ?? pick?.model ?? null;
  const effort = (on ? on.effort : pick?.effort) ?? null;
  const chosen = model ? rowFor(models, model) : null;
  const change = async (to: string, level: string | null) => {
    if (changing) return;
    setChanging(true);
    try {
      setChoice(await api.setSessionModel(at, to, level));
      setRefused(null);
    } catch (error) {
      setRefused({ error: String(error), name: rowFor(models, to)?.name, effort: level });
      void read();
    } finally {
      setChanging(false);
    }
  };

  const onKeyDown = (event: React.KeyboardEvent) => {
    if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
    const stops = [...(box.current?.querySelectorAll<HTMLElement>("[data-nav]") ?? [])];
    const at = document.activeElement;
    const here = stops.indexOf((at?.closest(".model-effort")?.previousElementSibling ?? at) as HTMLElement);
    const next = stops[Math.min(stops.length - 1, Math.max(0, here + (event.key === "ArrowDown" ? 1 : -1)))];
    if (!next) return;
    event.preventDefault();
    next.focus();
  };

  const modelRow = (row: ModelOption) => (
    <div key={row.value}>
      <button
        type="button"
        className={`row model-row${row === chosen ? " on" : ""}`}
        aria-pressed={row === chosen}
        data-nav
        data-drive="model-row"
        data-value={row.value}
        title={row.description || undefined}
        onClick={() => void change(row.value, effort && row.efforts?.includes(effort) ? effort : null)}
      >
        <span className="row-mark" aria-hidden="true">
          {row === chosen ? "✓" : ""}
        </span>
        <span className="row-label">
          {row.name}
          {row.description && <span className="model-say">{row.description}</span>}
        </span>
      </button>
      {model && row === chosen && row.efforts && row.efforts.length > 0 && (
        <div className="model-effort" role="radiogroup" aria-label={`Effort for ${row.name}`}>
          <span className="model-effort-name">Effort</span>
          {[null, ...row.efforts].map((level) => (
            <button
              key={level ?? "usual"}
              type="button"
              role="radio"
              aria-checked={effort === level}
              className={`segment${effort === level ? " chosen" : ""}`}
              data-drive="model-effort"
              data-level={level ?? "usual"}
              title={level ? undefined : "Claude Code’s own effort for this model"}
              onClick={() => void change(model, level)}
            >
              {level ? effortWord(level) : "Usual"}
            </button>
          ))}
        </div>
      )}
    </div>
  );

  const current = models.filter((row) => row.current);
  const earlier = models.filter((row) => !row.current);
  const list = (
    <div
      className={`model-list${room?.below ? " below" : ""}${room?.scrolls && !atEnd ? " scrolls" : ""}`}
      ref={box}
      onScroll={({ currentTarget: el }) => setAtEnd(el.scrollTop + el.clientHeight >= el.scrollHeight - 1)}
      style={room ? placed(room) : undefined}
      role="dialog"
      aria-label={on ? "The model this session runs on" : "The model this session starts on"}
      aria-busy={changing}
      onKeyDown={onKeyDown}
    >
      {older && (
        <button type="button" className="row model-back" data-nav data-drive="model-current" onClick={() => setOlder(false)}>
          <span className="row-mark" aria-hidden="true">
            ‹
          </span>
          <span className="row-label">Current models</span>
        </button>
      )}
      {(older || current.length > 0) && (
        <div role="group" aria-label={older ? "Older models" : "Models"}>
          {(older ? earlier : current).map(modelRow)}
        </div>
      )}
      {!older && earlier.length > 0 && (
        <button type="button" className="row model-fold" data-nav data-drive="model-older" onClick={() => setOlder(true)}>
          <span className="row-mark" aria-hidden="true" />
          <span className="row-label">Older models</span>
          <span className="row-hint">{earlier.length} ›</span>
        </button>
      )}
      {notesOn(choice, asking).map((text) => (
        <p key={text} className="model-note">
          {text}
        </p>
      ))}
      {refused && (
        <p className="model-note" role="alert">
          {refusedWords(refused, runsOn(choice))}
        </p>
      )}
      {models.length > 0 && !older && <p className="model-note">{footing(choice)}</p>}
    </div>
  );
  return { name: runsOn(choice), list, open, toggle };
}
