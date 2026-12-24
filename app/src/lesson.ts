import type { Memory } from "./prefs";
import type { AgentEvent, Answer, Mark, NoticeKind, Signals, StepBegun, Struck } from "./types";
import type { PlanDiff } from "./words";

export type Card = Extract<AgentEvent, { type: "permission" | "question" }>;

export type Said = "answer" | "help" | "opening";

export type LessonTurn = {
  ms: number;
  learner: string;
  tutor: string;
  interrupted: boolean;
  signals?: Signals | null;
  said?: Said;
  pick?: boolean;
  question?: string;
  posed?: string;
  marks?: Mark[];
  change?: PlanDiff;
  closing?: string[];
  step?: StepBegun;
  lost?: boolean;
};

export type Live = LessonTurn & {
  status: "idle" | "waiting" | "writing" | "working";
  doing: string | null;
  done: string[];
  streaming: string;
};

export type Notice = { kind: NoticeKind; text: string };

type TaskTold = { task: string | null; check?: boolean; fallback?: boolean };

export type SessionState = {
  open: boolean;
  earlier: LessonTurn[];
  live: Live | null;
  cards: Card[];
  notices: Notice[];
  task?: TaskTold;
  taskUntold?: boolean;
  answersOnly?: boolean;
};

export const emptySession: SessionState = { open: false, earlier: [], live: null, cards: [], notices: [] };

export type Action =
  | { type: "shown"; turns: LessonTurn[]; task?: TaskTold }
  | { type: "older"; turns: LessonTurn[] }
  | { type: "marks"; turns: LessonTurn[] }
  | { type: "struck"; marks: Mark[]; task: Struck["task"] }
  | { type: "opened" }
  | { type: "reopened" }
  | { type: "released" }
  | { type: "sent"; turn: Pick<LessonTurn, "ms" | "learner" | "said" | "question" | "signals"> }
  | { type: "picked"; learner: string; ms: number }
  | { type: "planned"; change: PlanDiff }
  | { type: "event"; event: AgentEvent }
  | { type: "note"; notice: Notice }
  | { type: "dismiss"; text: string }
  | { type: "failed"; error: string }
  | { type: "unsent"; ms: number }
  | { type: "reset" };

export function unanswered(ended: { ok: boolean; interrupted: boolean }, heard: boolean): boolean {
  return !ended.ok && !ended.interrupted && !heard;
}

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

export function joinDiffs(old: PlanDiff | null | undefined, more: PlanDiff): PlanDiff {
  if (!old) return more;
  return { changes: [...old.changes, ...more.changes], moved: { ...old.moved, ...more.moved }, examFrom: old.examFrom ?? more.examFrom };
}

const onLive = (state: SessionState, part: Partial<Live>): SessionState => (state.live ? { ...state, live: { ...state.live, ...part } } : state);

function marked(state: SessionState, mark: Mark, quiet: boolean): SessionState {
  const holds = (turn: LessonTurn | null) => turn?.marks?.some((held) => held.id === mark.id) === true;
  if (state.earlier.some(holds)) return { ...state, earlier: state.earlier.map((turn) => (holds(turn) ? { ...turn, marks: withMark(turn.marks!, mark) } : turn)) };
  if (quiet && !holds(state.live)) return state;
  return onLive(state, { marks: [...(state.live?.marks ?? []).filter((held) => held.id !== mark.id), mark] });
}

function onEvent(state: SessionState, event: AgentEvent): SessionState {
  const live = state.live ?? liveFrom({ ms: Date.now(), learner: "", tutor: "", interrupted: false }, "idle");
  const withoutCard = (id: string) => state.cards.filter((card) => card.id !== id);
  switch (event.type) {
    case "ready":
      return { ...state, notices: event.problems.reduce((all, text) => addNotice(all, { kind: "other", text }), state.notices) };
    case "turn_started":
      return { ...state, taskUntold: true, live: { ...live, status: "writing" }, notices: state.notices.filter((notice) => notice.kind !== "retry") };
    case "text_delta":
      return { ...state, live: wrote(live, live.done, live.streaming + event.text) };
    case "text_done":
      return { ...state, live: wrote(live, live.done.includes(event.text) ? live.done : [...live.done, event.text], "") };
    case "working":
      return { ...state, live: { ...live, status: "working", doing: event.doing ?? live.doing } };
    case "permission":
    case "question":
      return { ...state, cards: [...withoutCard(event.id), event] };
    case "withdrawn":
      return { ...state, cards: withoutCard(event.id) };
    case "turn_ended": {
      const lost = live.lost || (unanswered(event, live.tutor !== "") && live.learner.trim() !== "");
      const notices = state.notices.filter((notice) => !waitingOut(notice));
      return {
        ...state,
        cards: [],
        live: { ...wrote(live, live.streaming.trim() === "" ? live.done : [...live.done, live.streaming], ""), status: "idle", interrupted: event.interrupted, lost },
        notices: event.error ? addNotice(notices, { kind: "turn", text: event.error }) : notices,
      };
    }
    case "notice":
      return { ...state, notices: addNotice(state.notices, { kind: event.kind, text: event.text }) };
    case "exited": {
      const ended = { ...onLive(state, { status: "idle" }), taskUntold: false, open: false, cards: [] };
      if (event.expected) return ended;
      const text = `The tutor’s program stopped. ${event.detail ?? ""} Send your message again to restart it.`.replace(/\s+/g, " ");
      return { ...ended, notices: addNotice(state.notices, { kind: "turn", text }) };
    }
    case "marked":
      return marked(state, event.mark, event.quiet === true);
    case "closing":
      return onLive(state, { closing: event.lines });
    case "step_begun":
      return onLive(state, { step: { n: event.n, of: event.of, name: event.name } });
    case "settled":
      return { ...state, taskUntold: false };
    case "answers_only":
      return { ...state, answersOnly: event.on };
    case "open_task": {
      const known = { ...state, taskUntold: false, task: { task: event.task, check: event.check, fallback: event.fallback } };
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
      if (state.open) return state;
      const found = new Map(action.turns.map((turn) => [turn.ms, turn.marks]));
      const withMarks = <T extends LessonTurn>(turn: T): T => (!turn.marks && found.get(turn.ms) ? { ...turn, marks: found.get(turn.ms) } : turn);
      return { ...state, earlier: state.earlier.map(withMarks), live: state.live?.status === "idle" ? withMarks(state.live) : state.live };
    }
    case "struck": {
      const now = new Map(action.marks.map((mark) => [mark.id, mark]));
      const again = <T extends LessonTurn>(turn: T): T => (turn.marks ? { ...turn, marks: turn.marks.map((mark) => now.get(mark.id) ?? mark) } : turn);
      return { ...state, task: action.task ?? state.task, earlier: state.earlier.map(again), live: state.live && again(state.live) };
    }
    case "opened":
      return { ...state, open: true, earlier: [], live: null, cards: [] };
    case "reopened":
      return { ...state, open: true };
    case "released":
      return { ...onLive(state, { status: "idle" }), open: false, cards: [] };
    case "sent":
      return { ...begun(state, action.turn), cards: [], notices: state.notices.filter((notice) => !aboutTheTurn(notice)) };
    case "picked":
      return begun(state, { ms: action.ms, learner: action.learner, pick: true });
    case "planned":
      return onLive(state, { change: joinDiffs(state.live?.change, action.change) });
    case "event":
      return onEvent(state, action.event);
    case "note":
      return { ...state, notices: addNotice(state.notices, action.notice) };
    case "dismiss":
      return { ...state, notices: state.notices.filter((notice) => notice.text !== action.text) };
    case "failed": {
      const { live } = state;
      const lost = live !== null && (live.lost || (live.tutor === "" && !live.interrupted));
      return { ...onLive(state, { status: "idle", lost }), notices: addNotice(state.notices, { kind: "turn", text: action.error }) };
    }
    case "unsent": {
      if (state.live?.ms === action.ms) return { ...state, live: null };
      const at = state.earlier.findIndex((turn) => turn.ms === action.ms);
      if (at === -1) return state;
      if (state.live?.pick) return { ...state, earlier: state.earlier.slice(0, at), live: null };
      return { ...state, earlier: state.earlier.filter((_, n) => n !== at) };
    }
    case "reset":
      return emptySession;
  }
}

export function busy(state: SessionState): boolean {
  return state.live !== null && state.live.status !== "idle";
}

export function openingWords(last: { stoppedAt: string | null; studiedBefore: boolean; title: string }, skipChecks: boolean): string {
  if (skipChecks) return "No checks right now. Let's continue where I stopped.";
  if (last.stoppedAt) return `I'm back. Let's continue. I stopped at: ${last.stoppedAt}`;
  if (last.studiedBefore) return "I'm back. Let's continue.";
  return `Let's work on ${last.title}.`;
}

export const CHECKS_WORDS = "Just the quick checks.";

const OPENING = /^(?:I'm back\. Let's continue\.(?: I stopped at: ([\s\S]+))?|No checks right now\. Let's continue where I stopped\.|Just the quick checks\.|Let's work on ([\s\S]+)\.)$/;

export function opening(text: string): { stoppedAt: string | null; topic: string | null } | null {
  const found = OPENING.exec(text.trim());
  return found ? { stoppedAt: found[1]?.trim() || null, topic: found[2]?.trim() || null } : null;
}

const HANDED_IN = /^Mark my /;

export function saidByTheWindow(text: string): boolean {
  return opening(text) !== null || HANDED_IN.test(text.trim());
}

export const STUCK = { hint: "Can I have a hint?", unknown: "I don't know", lost: "I'm lost" } as const;

export function withQuote(quote: string, words: string): string {
  return `> ${quote}\n\n${words}`;
}

export function splitQuote(text: string): { quote: string | null; text: string } {
  const found = /^> ([^\n]+)\n\n/.exec(text);
  return found ? { quote: found[1], text: text.slice(found[0].length) } : { quote: null, text };
}

export function disputeWords(mark: { label: string }): string {
  const what = mark.label.trim();
  return what === "" ? "I think this mark is wrong." : `I think this mark is wrong: ${what}.`;
}

export function pickedWords(answers: Answer[]): string {
  return answers
    .map((answer) => answer.chosen.join(", "))
    .filter((line) => line.trim() !== "")
    .join("\n");
}

export type SourceState = "closed" | "peeked" | "open";

export type Role = "rest" | "line" | "answer" | "chat";

export type Line = {
  role: Role;
  text: string;
  files: string[];
  quote: string | null;
  confidence: string | null;
  source: SourceState | null;
  expr?: string | null;
  taskOpen: boolean;
  besideTask?: boolean;
  help?: boolean;
};

export const bareLine = (text: string) => /^[\s$]*$/.test(text);

type OpenNow = { text: string; check?: boolean; known?: boolean };

const keptFor = (task: OpenNow, kept: Memory | null): Memory | null => (kept?.task === task.text ? kept : null);

export function fromMemory(task: OpenNow | null, kept: Memory | null): boolean {
  if (task === null) return false;
  return keptFor(task, kept)?.on ?? task.check === true;
}

export function turnMemory(task: OpenNow, kept: Memory | null, on: boolean): Memory {
  const was = keptFor(task, kept);
  return { task: task.text, on, seen: was?.seen === true || !on, ...(was?.opened ? { opened: true } : {}) };
}

export function lookedAt(task: OpenNow, kept: Memory | null): Memory | null {
  if (task.known === false) return kept;
  const was = keptFor(task, kept);
  if (was?.opened) return was;
  return { task: task.text, on: fromMemory(task, kept), seen: was?.seen === true, opened: true };
}

export function sourceOf(task: OpenNow | null, kept: Memory | null): SourceState | null {
  if (task === null) return null;
  const own = keptFor(task, kept);
  if (own?.opened) return "peeked";
  if (own === null) return task.check === true ? "closed" : null;
  return own.on ? (own.seen ? "peeked" : "closed") : "open";
}

export function linksOpenBeside(state: Pick<SessionState, "task" | "taskUntold">, memory: boolean): boolean {
  return state.task === undefined ? state.taskUntold !== true : !memory;
}

const EXPR_BYTES = 400;
const COMMAND = /^\/[a-z][\w:-]*(?:\s|$)/i;

export function sentWords(line: Line): { text: string; signals?: Signals } {
  const words = line.text.trim();
  const onTask = (line.role === "answer" || line.role === "line") && line.taskOpen;
  const parts = [line.quote !== null ? withQuote(line.quote, words) : words, line.files.length > 0 ? attachedWords(line.files, onTask && line.quote === null) : ""];
  const text = parts.filter((part) => part !== "").join("\n\n");
  if (line.role === "rest" || (line.role !== "answer" && line.quote === null && COMMAND.test(words))) return { text };
  const signals: Signals = {};
  if (line.source) signals.source = line.source;
  if (line.besideTask && line.role !== "answer") signals.line = true;
  if (line.help) return { text, signals: { help: true, ...signals } };
  if (line.role === "answer") signals.answer = true;
  if ((onTask || (line.role === "chat" && line.besideTask)) && line.confidence) signals.confidence = line.confidence as Signals["confidence"];
  if (onTask && line.expr && line.files.length === 0 && new TextEncoder().encode(line.expr).length <= EXPR_BYTES) signals.expr = line.expr;
  return { text, signals };
}

export function attachedWords(paths: string[], working: boolean): string {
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
