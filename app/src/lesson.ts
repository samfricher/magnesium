import type { Draft } from "./draft";
import { sentMaths } from "./maths";
import type { AgentEvent, Answer, Mark, NoticeKind, Signals } from "./types";

export type Card = Extract<AgentEvent, { type: "permission" | "question" }>;

export type Said = "answer" | "opening" | "pick";

export type LessonTurn = {
  ms: number;
  learner: string;
  tutor: string;
  interrupted: boolean;
  signals?: Signals | null;
  said?: Said;
  question?: string;
  posed?: string;
  marks?: Mark[];
  closing?: string[];
};

export type Live = LessonTurn & {
  status: "idle" | "waiting" | "writing" | "working";
  doing: string | null;
  done: string[];
  streaming: string;
};

export type Notice = { kind: NoticeKind; text: string };

export type Task = { text: string; check: boolean };

export type SessionState = {
  open: boolean;
  earlier: LessonTurn[];
  live: Live | null;
  cards: Card[];
  notices: Notice[];
  task: Task | null | "not on record";
  told: boolean;
};

export const emptySession: SessionState = { open: false, earlier: [], live: null, cards: [], notices: [], task: "not on record", told: true };

export type Action =
  | { type: "shown"; turns: LessonTurn[]; task: SessionState["task"] }
  | { type: "older"; turns: LessonTurn[] }
  | { type: "marks"; turns: LessonTurn[] }
  | { type: "opened" }
  | { type: "reopened" }
  | { type: "released" }
  | { type: "sent"; turn: Pick<LessonTurn, "ms" | "learner" | "said" | "question" | "signals"> }
  | { type: "event"; event: AgentEvent }
  | { type: "note"; notice: Notice }
  | { type: "dismiss"; text: string }
  | { type: "unsent"; ms: number }
  | { type: "reset" };

export const turnsOf = ({ earlier, live }: SessionState): LessonTurn[] => (live ? [...earlier, live] : earlier);

export const openTask = ({ task }: SessionState): Task | null => (task === "not on record" ? null : task);

export const taskOf = (task: string | null, check?: boolean): Task | null => (task ? { text: task, check: check === true } : null);

export const heardSince = (state: SessionState, ms: number): boolean => turnsOf(state).some((turn) => turn.ms >= ms && turn.tutor.trim() !== "");

const liveFrom = (turn: LessonTurn, status: Live["status"]): Live => ({ ...turn, status, doing: null, done: turn.tutor === "" ? [] : [turn.tutor], streaming: "" });

function wrote(live: Live, done: string[], streaming: string): Live {
  return { ...live, done, streaming, tutor: [...done, streaming].filter((part) => part.trim() !== "").join("\n"), status: "writing", doing: null };
}

function begun(state: SessionState, turn: Omit<LessonTurn, "tutor" | "interrupted">): SessionState {
  const { live, earlier } = state;
  const said = live !== null && (live.tutor !== "" || live.learner.trim() !== "");
  return { ...state, earlier: said ? [...earlier, live] : earlier, live: liveFrom({ ...turn, tutor: "", interrupted: false }, "waiting") };
}

const waitingOut = (notice: Notice) => /waiting to try again/i.test(notice.text);

function limitNotice(old: Notice, next: Notice): Notice {
  if (waitingOut(old)) return next;
  if (waitingOut(next)) return old;
  const resets = (text: string) => /\bresets?\b/i.test(text);
  const base = resets(old.text) ? old : next;
  if (/send your message again/i.test(base.text)) return base;
  return { ...base, text: `${base.text.trim()} Send your message again ${resets(base.text) ? "once it resets" : "later"}.` };
}

const aboutTheTurn = (notice: Notice) => ["turn", "retry", "usage_limit", "model_unavailable"].includes(notice.kind);

function addNotice(notices: Notice[], notice: Notice): Notice[] {
  if (notice.kind === "usage_limit" && notices.some((each) => each.kind === "usage_limit")) {
    return notices.map((each) => (each.kind === "usage_limit" ? limitNotice(each, notice) : each));
  }
  const kept = notices.filter((each) => each.text !== notice.text && !(each.kind === "retry" && notice.kind === "retry"));
  return [...kept, notice].slice(-3);
}

export function withMark(marks: Mark[], mark: Mark): Mark[] {
  return marks.map((held) => (held.id === mark.id ? mark : held));
}

const onLive = (state: SessionState, part: Partial<Live>): SessionState => (state.live ? { ...state, live: { ...state.live, ...part } } : state);

function marked(state: SessionState, mark: Mark, quiet: boolean): SessionState {
  const holds = (turn: LessonTurn | null) => turn?.marks?.some((held) => held.id === mark.id) === true;
  if (state.earlier.some(holds)) return { ...state, earlier: state.earlier.map((turn) => (holds(turn) ? { ...turn, marks: withMark(turn.marks ?? [], mark) } : turn)) };
  if (quiet && !holds(state.live)) return state;
  const before = state.live?.status === "waiting" ? state.earlier.at(-1) : undefined;
  if (before) return { ...state, earlier: [...state.earlier.slice(0, -1), { ...before, marks: [...(before.marks ?? []), mark] }] };
  return onLive(state, { marks: [...(state.live?.marks ?? []).filter((held) => held.id !== mark.id), mark] });
}

function unmarked(state: SessionState, id: string): SessionState {
  const without = <T extends LessonTurn>(turn: T): T => (turn.marks ? { ...turn, marks: turn.marks.filter((held) => held.id !== id) } : turn);
  return { ...state, earlier: state.earlier.map(without), live: state.live && without(state.live) };
}

function onEvent(state: SessionState, event: AgentEvent): SessionState {
  const live = state.live ?? liveFrom({ ms: Date.now(), learner: "", tutor: "", interrupted: false }, "idle");
  const withoutCard = (id: string) => state.cards.filter((card) => card.id !== id);
  switch (event.type) {
    case "ready":
      return { ...state, notices: event.problems.reduce((all, text) => addNotice(all, { kind: "other", text }), state.notices) };
    case "turn_started": {
      const heard = busy(state) ? state : begun(state, { ms: Math.max(Date.now(), live.ms + 1), learner: "" });
      return { ...onLive(heard, { status: "writing" }), open: true, told: false, notices: state.notices.filter((notice) => notice.kind !== "retry") };
    }
    case "text_delta":
      return { ...state, live: wrote(live, live.done, live.streaming + event.text) };
    case "text_done":
      return { ...state, live: wrote(live, live.done.includes(event.text) ? live.done : [...live.done, event.text], "") };
    case "text_dropped":
      return { ...state, live: wrote(live, live.done, "") };
    case "working":
      return { ...state, live: { ...live, status: "working", doing: event.doing ?? live.doing } };
    case "permission":
    case "question":
      return { ...state, cards: [...withoutCard(event.id), event] };
    case "withdrawn":
      return { ...state, cards: withoutCard(event.id) };
    case "turn_ended": {
      const notices = state.notices.filter((notice) => !waitingOut(notice));
      return {
        ...state,
        cards: [],
        live: { ...wrote(live, live.streaming.trim() === "" ? live.done : [...live.done, live.streaming], ""), status: "idle", interrupted: event.interrupted },
        notices: event.error ? addNotice(notices, { kind: "turn", text: event.error }) : notices,
      };
    }
    case "notice":
      return { ...state, notices: addNotice(state.notices, { kind: event.kind, text: event.text }) };
    case "exited": {
      const ended = { ...onLive(state, { status: "idle" }), told: true, open: false, cards: [] };
      const text = `The tutor’s program stopped. ${event.detail} Send your message again to restart it.`.replace(/\s+/g, " ");
      return { ...ended, notices: addNotice(state.notices, { kind: "turn", text }) };
    }
    case "marked":
      return marked(state, event.mark, event.quiet === true);
    case "unmarked":
      return unmarked(state, event.id);
    case "closing":
      return onLive(state, { closing: event.lines });
    case "settled":
      return { ...state, told: true };
    case "open_task": {
      const known = { ...state, told: true, task: taskOf(event.task, event.check) };
      return event.posed && event.task ? onLive(known, { posed: event.task }) : known;
    }
    case "plan_changed":
      return state;
  }
}

export function reduce(state: SessionState, action: Action): SessionState {
  switch (action.type) {
    case "shown": {
      const last = action.turns.at(-1);
      return { ...state, open: false, earlier: action.turns.slice(0, -1), cards: [], task: action.task, live: last ? liveFrom(last, "idle") : null };
    }
    case "older": {
      const first = state.earlier[0]?.ms ?? state.live?.ms ?? Infinity;
      const turns = action.turns.filter((turn) => turn.ms < first);
      return turns.length === 0 ? state : { ...state, earlier: [...turns, ...state.earlier] };
    }
    case "marks": {
      const found = new Map(action.turns.map((turn) => [turn.ms, turn.marks]));
      const withMarks = <T extends LessonTurn>(turn: T): T => (!turn.marks && found.get(turn.ms) ? { ...turn, marks: found.get(turn.ms) } : turn);
      return { ...state, earlier: state.earlier.map(withMarks), live: state.live?.status === "idle" ? withMarks(state.live) : state.live };
    }
    case "opened":
      return { ...state, open: true, earlier: [], live: null, cards: [] };
    case "reopened":
      return { ...state, open: true };
    case "released":
      return { ...onLive(state, { status: "idle" }), told: true, open: false, cards: [] };
    case "sent":
      if (action.turn.said === "pick") return begun(state, action.turn);
      return { ...begun(state, action.turn), cards: [], notices: state.notices.filter((notice) => !aboutTheTurn(notice)) };
    case "event":
      return onEvent(state, action.event);
    case "note":
      return { ...state, notices: addNotice(state.notices, action.notice) };
    case "dismiss":
      return { ...state, notices: state.notices.filter((notice) => notice.text !== action.text) };
    case "unsent": {
      const answers = state.live?.status === "writing" || state.live?.status === "working";
      if (state.live?.ms === action.ms) return { ...state, live: answers ? { ...state.live, learner: "", said: undefined, question: undefined, signals: null } : null };
      const at = state.earlier.findIndex((turn) => turn.ms === action.ms);
      if (at === -1) return state;
      if (state.live?.said === "pick") return { ...state, earlier: state.earlier.slice(0, at), live: null };
      return { ...state, earlier: state.earlier.filter((_, n) => n !== at) };
    }
    case "reset":
      return emptySession;
  }
}

export function busy(state: SessionState): boolean {
  return state.live !== null && state.live.status !== "idle";
}

const OPENING = /^(?:I'm back\. Let's continue\.(?: I stopped at: [\s\S]+)?|No checks right now\. Let's continue where I stopped\.|Let's work on [\s\S]+\.)$/;

export const opening = (text: string): boolean => OPENING.test(text.trim());

export function withQuote(quote: string, words: string): string {
  return `> ${quote}\n\n${words}`;
}

export function splitQuote(text: string): { quote: string | null; text: string } {
  const found = /^> ([^\n]+)\n\n/.exec(text);
  return found ? { quote: found[1] ?? "", text: text.slice(found[0].length) } : { quote: null, text };
}

export function disputeWords(mark: { label: string }): string {
  return `I think this mark is wrong: ${mark.label.trim()}.`;
}

export function pickedWords(answers: Answer[]): string {
  return answers
    .map((answer) => answer.chosen.join(", "))
    .filter((line) => line.trim() !== "")
    .join("\n");
}

export type Memory = { task: string; on: boolean; seen: boolean; opened: boolean };

export type SourceState = "closed" | "peeked" | "open";

export type Role = "rest" | "answer" | "chat";

export const bareLine = (text: string) => /^[\s$]*$/.test(text);

const keptFor = (task: Task, kept: Memory | null): Memory | null => (kept?.task === task.text ? kept : null);

export const fromMemory = (task: Task | null, kept: Memory | null): boolean => task !== null && (keptFor(task, kept)?.on ?? task.check);

export function turnMemory(task: Task, kept: Memory | null, on: boolean): Memory {
  const was = keptFor(task, kept);
  return { task: task.text, on, seen: was?.seen === true || !on, opened: was?.opened === true };
}

export function lookedAt(task: Task, kept: Memory | null): Memory {
  const was = keptFor(task, kept);
  return was?.opened ? was : { task: task.text, on: fromMemory(task, kept), seen: was?.seen === true, opened: true };
}

export function sourceOf(task: Task | null, kept: Memory | null): SourceState | null {
  if (task === null) return null;
  const own = keptFor(task, kept);
  if (own?.opened) return "peeked";
  if (own === null) return task.check ? "closed" : null;
  return own.on ? (own.seen ? "peeked" : "closed") : "open";
}

export const linksOpenBeside = (state: Pick<SessionState, "task" | "told">, memory: boolean): boolean => (state.task === "not on record" ? state.told : !memory);

const COMMAND = /^\/[a-z][\w:-]*(?:\s|$)/i;

export function sentWords(role: Role, { text: typed, asTyped, files, quote }: Draft, source: SourceState | null, besideTask: boolean): { text: string; signals?: Signals } {
  const words = (role === "rest" || asTyped ? typed : sentMaths(typed)).trim();
  const answers = role === "answer";
  const parts = [quote === null ? words : withQuote(quote, words), files.length > 0 ? attachedWords(files, answers) : ""];
  const text = parts.filter((part) => part !== "").join("\n\n");
  if (role === "rest" || (!answers && quote === null && COMMAND.test(words))) return { text };
  return { text, signals: { ...(source && { source }), ...(answers ? { answer: true } : besideTask && { line: true }) } };
}

function attachedWords(paths: string[], working: boolean): string {
  const list = paths.join(", ");
  const photos = paths.every((path) => !/\.pdf$/i.test(path));
  if (working) return `${paths.length === 1 ? (photos ? "Photo" : "File") : photos ? "Photos" : "Files"} of my working: ${list}`;
  return paths.length === 1
    ? `A file for you to read: ${list}. It may be my working or material I’m learning from.`
    : `Files for you to read: ${list}. They may be my working or material I’m learning from.`;
}

const ATTACHED = /(?:^|\n\n)(?:(?:Photos?|Files?) of my working: (.+)|(?:A file|Files) for you to read: (.+?)\. (?:It|They) may be my working or material I’m learning from\.)\s*$/;

export function splitAttached(text: string): { text: string; files: string[]; working: boolean } {
  const found = ATTACHED.exec(text);
  if (!found) return { text, files: [], working: false };
  const list = (found[1] ?? found[2] ?? "").split(", ").map((each) => each.trim()).filter(Boolean);
  return { text: text.slice(0, found.index).trim(), files: list, working: found[1] !== undefined };
}
