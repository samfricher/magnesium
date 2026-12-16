import type { Memory } from "./prefs";
import type { Answer, AgentEvent, Mark, NoticeKind, Question, Signals, StepBegun, Struck, Turn } from "./types";
import type { PlanDiff } from "./words";

export type Card =
  | { kind: "permission"; id: string; title: string; detail: string; exact: string | null; canAlways: boolean; always: string | null }
  | { kind: "question"; id: string; questions: Question[] };

export type Status = "idle" | "waiting" | "writing" | "working";

export type Said = "answer" | "help" | "opening";

export type LessonTurn = Omit<Turn, "posed"> & {
  pick?: boolean;
  said?: Said;
  marks?: Mark[];
  change?: PlanDiff;
  posed?: string;
  question?: string;
  closing?: string[];
  held?: string;
  lost?: true;
};

export type Live = {
  learner: string;
  done: string[];
  streaming: string;
  status: Status;
  doing: string | null;
  since: number;
  error: string | null;
  interrupted: boolean;
  pick?: boolean;
  said?: Said;
  signals?: Signals;
  marks?: Mark[];
  change?: PlanDiff;
  posed?: string;
  question?: string;
  closing?: string[];
  step?: StepBegun;
  held?: string;
  lost?: true;
};

export type Notice = { kind: NoticeKind; text: string };

export type SessionState = {
  open: boolean;
  earlier: LessonTurn[];
  live: Live | null;
  cards: Card[];
  notices: Notice[];
  startedMs: number | null;
  task?: { text: string | null; fallback?: boolean; check?: boolean };
  taskUntold?: boolean;
  answersOnly?: boolean;
};

export const emptySession: SessionState = {
  open: false,
  earlier: [],
  live: null,
  cards: [],
  notices: [],
  startedMs: null,
};

export type Action =
  | { type: "opened"; turns: Turn[] }
  | { type: "shown"; turns: LessonTurn[]; task?: { text: string | null; check?: boolean } }
  | { type: "marks"; turns: LessonTurn[] }
  | { type: "older"; turns: LessonTurn[] }
  | { type: "struck"; marks: Mark[]; task: Struck["task"] }
  | { type: "reopened" }
  | { type: "released" }
  | { type: "sent"; shown: string; now: number; said?: Said; question?: string; signals?: Signals; held?: string }
  | { type: "planned"; change: PlanDiff }
  | { type: "picked"; shown: string; now: number }
  | { type: "event"; event: AgentEvent }
  | { type: "note"; notice: Notice }
  | { type: "dismiss"; text: string }
  | { type: "failed"; error: string }
  | { type: "unsent"; ms: number }
  | { type: "stopped" }
  | { type: "reset" };

export function plainTurn(turn: Turn): LessonTurn {
  return { session: turn.session, ms: turn.ms, learner: turn.learner, tutor: turn.tutor, interrupted: turn.interrupted, ...(turn.signals ? { signals: turn.signals } : {}) };
}

export function tutorText(live: Live): string {
  return [...live.done, live.streaming].filter((part) => part.trim() !== "").join("\n");
}

export function unanswered(ended: { ok: boolean; interrupted: boolean }, heard: boolean): boolean {
  return !ended.ok && !ended.interrupted && !heard;
}

function blankLive(learner: string, now: number, status: Status): Live {
  return { learner, done: [], streaming: "", status, doing: null, since: now, error: null, interrupted: false };
}

export function turnOf(live: Live): LessonTurn {
  return {
    session: "",
    ms: live.since,
    learner: live.learner,
    tutor: tutorText(live),
    interrupted: live.interrupted,
    ...(live.pick ? { pick: true } : {}),
    ...(live.said ? { said: live.said } : {}),
    ...(live.signals ? { signals: live.signals } : {}),
    ...(live.marks ? { marks: live.marks } : {}),
    ...(live.change ? { change: live.change } : {}),
    ...(live.posed ? { posed: live.posed } : {}),
    ...(live.question ? { question: live.question } : {}),
    ...(live.closing ? { closing: live.closing } : {}),
    ...(live.step ? { step: live.step } : {}),
    ...(live.held ? { held: live.held } : {}),
    ...(live.lost ? { lost: true } : {}),
  };
}

function asTurn(live: Live): LessonTurn | null {
  return tutorText(live) === "" && live.learner.trim() === "" ? null : turnOf(live);
}

const waitingOut = (text: string) => /waiting to try again/i.test(text);

function limitNotice(old: Notice, next: Notice): Notice {
  if (waitingOut(old.text)) return next;
  if (waitingOut(next.text)) return old;
  const resets = (text: string) => /\bresets?\b/i.test(text);
  const base = resets(old.text) ? old : next;
  if (/send your message again/i.test(base.text)) return base;
  return { ...base, text: `${base.text.trim()} ${resets(base.text) ? "Send your message again once it resets." : "Send your message again later."}` };
}

const aboutTheTurn = (notice: Notice) => notice.kind === "turn" || notice.kind === "retry" || notice.kind === "usage_limit" || notice.kind === "model_unavailable";

function addNotice(notices: Notice[], notice: Notice): Notice[] {
  if (notice.kind === "usage_limit") {
    const at = notices.findIndex((n) => n.kind === "usage_limit");
    if (at !== -1) return notices.map((n, i) => (i === at ? limitNotice(n, notice) : n));
  }
  const kept = notices.filter((n) => n.text !== notice.text && !(n.kind === "retry" && notice.kind === "retry"));
  return [...kept, notice].slice(-3);
}

export function withMark(marks: Mark[], mark: Mark): Mark[] {
  return marks.some((held) => held.id === mark.id) ? marks.map((held) => (held.id === mark.id ? mark : held)) : marks;
}

function onEvent(state: SessionState, event: AgentEvent): SessionState {
  const live = state.live ?? blankLive("", Date.now(), "idle");
  switch (event.type) {
    case "ready":
      return {
        ...state,
        notices: event.problems.reduce((all, text) => addNotice(all, { kind: "other", text }), state.notices),
      };
    case "turn_started":
      return { ...state, taskUntold: true, live: { ...live, status: "writing" }, notices: state.notices.filter((n) => n.kind !== "retry") };
    case "text_delta":
      return { ...state, live: { ...live, streaming: live.streaming + event.text, status: "writing", doing: null } };
    case "text_done":
      if (live.done.includes(event.text)) return { ...state, live: { ...live, streaming: "", status: "writing", doing: null } };
      return { ...state, live: { ...live, done: [...live.done, event.text], streaming: "", status: "writing", doing: null } };
    case "working":
      return { ...state, live: { ...live, status: "working", doing: event.doing ?? live.doing } };
    case "permission":
      return {
        ...state,
        cards: [
          ...state.cards.filter((card) => card.id !== event.id),
          {
            kind: "permission",
            id: event.id,
            title: event.title,
            detail: event.detail,
            exact: event.exact ?? null,
            canAlways: event.can_always,
            always: event.always ?? null,
          },
        ],
      };
    case "question":
      return {
        ...state,
        cards: [...state.cards.filter((card) => card.id !== event.id), { kind: "question", id: event.id, questions: event.questions }],
      };
    case "withdrawn":
      return { ...state, cards: state.cards.filter((card) => card.id !== event.id) };
    case "turn_ended": {
      const done = live.streaming.trim() !== "" ? [...live.done, live.streaming] : live.done;
      return {
        ...state,
        cards: [],
        live: { ...live, done, streaming: "", status: "idle", error: event.error, interrupted: event.interrupted, ...(unanswered(event, tutorText(live) !== "") && live.learner.trim() !== "" ? { lost: true as const } : {}) },
        notices: event.error ? addNotice(state.notices.filter((n) => !waitingOut(n.text)), { kind: "turn", text: event.error }) : state.notices.filter((n) => !waitingOut(n.text)),
      };
    }
    case "notice":
      return { ...state, notices: addNotice(state.notices, { kind: event.kind, text: event.text }) };
    case "exited": {
      const ended = { ...state, taskUntold: false, open: false, cards: [], live: state.live ? { ...live, status: "idle" as Status } : null };
      if (event.expected) return ended;
      const text = `The tutor’s program stopped. ${event.detail ?? ""} Send your message again to restart it.`.replace(/\s+/g, " ");
      return { ...ended, notices: addNotice(state.notices, { kind: "turn", text }) };
    }
    case "marked": {
      const held = state.earlier.findIndex((turn) => turn.marks?.some((mark) => mark.id === event.mark.id));
      if (held >= 0) {
        const earlier = state.earlier.map((turn, at) =>
          at === held ? { ...turn, marks: withMark(turn.marks ?? [], event.mark) } : turn,
        );
        return { ...state, earlier };
      }
      if (!state.live || (event.quiet && !state.live.marks?.some((mark) => mark.id === event.mark.id))) return state;
      const marks = [...(state.live.marks ?? []).filter((mark) => mark.id !== event.mark.id), event.mark];
      return { ...state, live: { ...state.live, marks } };
    }
    case "closing":
      return state.live ? { ...state, live: { ...state.live, closing: event.lines } } : state;
    case "step_begun":
      return state.live ? { ...state, live: { ...state.live, step: { n: event.n, of: event.of, name: event.name } } } : state;
    case "plan_changed":
      return state;
    case "settled":
      return state.taskUntold ? { ...state, taskUntold: false } : state;
    case "answers_only":
      return state.answersOnly === event.on ? state : { ...state, answersOnly: event.on };
    case "open_task": {
      const task = event.fallback ? { text: event.task, fallback: true } : event.check && event.task ? { text: event.task, check: true } : { text: event.task };
      if (!event.posed || !event.task || !state.live) return { ...state, taskUntold: false, task };
      return { ...state, taskUntold: false, task, live: { ...state.live, posed: event.task } };
    }
  }
}

export function reduce(state: SessionState, action: Action): SessionState {
  switch (action.type) {
    case "opened": {
      const turns = action.turns.map(plainTurn);
      const last = turns.length > 0 ? turns[turns.length - 1] : null;
      return {
        ...state,
        open: true,
        earlier: turns.slice(0, -1),
        cards: [],
        live: last
          ? { ...blankLive(last.learner, last.ms, "idle"), done: last.tutor ? [last.tutor] : [], interrupted: last.interrupted, ...(last.signals ? { signals: last.signals } : {}) }
          : null,
      };
    }
    case "marks": {
      if (state.open) return state;
      const byMs = new Map(action.turns.filter((turn) => turn.marks).map((turn) => [turn.ms, turn.marks!]));
      if (byMs.size === 0) return state;
      let changed = false;
      const earlier = state.earlier.map((turn) => {
        const marks = byMs.get(turn.ms);
        if (!marks || turn.marks) return turn;
        changed = true;
        return { ...turn, marks };
      });
      const liveMarks = state.live && state.live.status === "idle" && !state.live.marks ? byMs.get(state.live.since) : undefined;
      if (!changed && !liveMarks) return state;
      return { ...state, earlier: changed ? earlier : state.earlier, live: liveMarks ? { ...state.live!, marks: liveMarks } : state.live };
    }
    case "struck": {
      const byId = new Map(action.marks.map((mark) => [mark.id, mark]));
      const again = (turn: { marks?: Mark[] }) => (turn.marks ? { marks: turn.marks.map((mark) => byId.get(mark.id) ?? mark) } : {});
      const task = action.task === null ? {} : { task: action.task.check && action.task.task ? { text: action.task.task, check: true } : { text: action.task.task } };
      return {
        ...state,
        ...task,
        earlier: state.earlier.map((turn) => (turn.marks ? { ...turn, ...again(turn) } : turn)),
        live: state.live ? { ...state.live, ...again(state.live) } : null,
      };
    }
    case "older": {
      const first = state.earlier[0]?.ms ?? state.live?.since;
      const turns = first === undefined ? action.turns : action.turns.filter((turn) => turn.ms < first);
      if (turns.length === 0) return state;
      return { ...state, earlier: [...turns, ...state.earlier] };
    }
    case "shown": {
      const turns = action.turns;
      const last = turns.length > 0 ? turns[turns.length - 1] : null;
      return {
        ...state,
        open: false,
        earlier: turns.slice(0, -1),
        cards: [],
        ...(action.task ? { task: action.task } : {}),
        live: last
          ? {
              ...blankLive(last.learner, last.ms, "idle"),
              done: last.tutor ? [last.tutor] : [],
              interrupted: last.interrupted,
              ...(last.said ? { said: last.said } : {}),
              ...(last.signals ? { signals: last.signals } : {}),
              ...(last.marks ? { marks: last.marks } : {}),
              ...(last.change ? { change: last.change } : {}),
              ...(last.posed ? { posed: last.posed } : {}),
              ...(last.question ? { question: last.question } : {}),
              ...(last.closing ? { closing: last.closing } : {}),
              ...(last.step ? { step: last.step } : {}),
            }
          : null,
      };
    }
    case "reopened":
      return { ...state, open: true };
    case "released":
      return { ...state, open: false, cards: [], live: state.live && state.live.status !== "idle" ? { ...state.live, status: "idle" } : state.live };
    case "sent": {
      const previous = state.live ? asTurn(state.live) : null;
      return {
        ...state,
        earlier: previous ? [...state.earlier, previous] : state.earlier,
        live: {
          ...blankLive(action.shown, action.now, "waiting"),
          ...(action.said ? { said: action.said } : {}),
          ...(action.signals ? { signals: action.signals } : {}),
          ...(action.question ? { question: action.question } : {}),
          ...(action.held ? { held: action.held } : {}),
        },
        cards: [],
        notices: state.notices.filter((n) => !aboutTheTurn(n)),
        startedMs: state.startedMs ?? action.now,
      };
    }
    case "planned": {
      if (!state.live) return state;
      const changes = [...(state.live.change?.changes ?? []), ...action.change.changes];
      const merged: PlanDiff = {
        changes,
        moved: { ...(state.live.change?.moved ?? {}), ...action.change.moved },
        examFrom: state.live.change?.examFrom ?? action.change.examFrom,
      };
      return { ...state, live: { ...state.live, change: merged } };
    }
    case "picked": {
      const previous = state.live ? asTurn(state.live) : null;
      return {
        ...state,
        earlier: previous ? [...state.earlier, previous] : state.earlier,
        live: { ...blankLive(action.shown, action.now, "waiting"), pick: true },
        startedMs: state.startedMs ?? action.now,
      };
    }
    case "event":
      return onEvent(state, action.event);
    case "note":
      return { ...state, notices: addNotice(state.notices, action.notice) };
    case "dismiss":
      return { ...state, notices: state.notices.filter((n) => n.text !== action.text) };
    case "failed":
      return {
        ...state,
        live: state.live ? { ...state.live, status: "idle", error: action.error, ...(tutorText(state.live) === "" && !state.live.interrupted ? { lost: true as const } : {}) } : null,
        notices: addNotice(state.notices, { kind: "turn", text: action.error }),
      };
    case "unsent": {
      if (state.live?.since === action.ms) return { ...state, live: null };
      const at = state.earlier.findIndex((turn) => turn.ms === action.ms);
      if (at === -1) return state;
      if (state.live?.pick) return { ...state, earlier: state.earlier.slice(0, at), live: null };
      return { ...state, earlier: state.earlier.filter((_, n) => n !== at) };
    }
    case "stopped":
      return { ...emptySession };
    case "reset":
      return { ...emptySession };
  }
}

export function busy(state: SessionState): boolean {
  return state.live !== null && state.live.status !== "idle";
}

export function taskKindKnown(state: SessionState): boolean {
  return state.taskUntold !== true || (state.task === undefined && !busy(state));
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

function closesTask(turn: LessonTurn): boolean {
  if (turn.marks && turn.marks.length > 0) return turn.marks.some((mark) => !mark.struck);
  return turn.said === "answer";
}

export function taskLeftAt(turns: LessonTurn[], poses: (reply: string) => boolean, noneOnRecord: boolean): number {
  for (let i = turns.length - 1; i >= 0; i--) {
    const turn = turns[i];
    if (poses(turn.tutor)) return turn.interrupted || (noneOnRecord && turn.posed !== undefined) ? -1 : i;
    if (closesTask(turn)) return -1;
    if (turn.said === "opening" || opening(turn.learner)) return -1;
  }
  return -1;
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

const WRITTEN_BEFORE = /(?:^|\n\n)(Confidence: (sure|unsure|guess)|Source: (closed|open|peeked)|Mark disputed: ([^\n]+))(?=\n\n|$)/gi;

export function writtenBefore(text: string): { text: string; signals: Signals } {
  const signals: Signals = {};
  const words = text.replace(WRITTEN_BEFORE, (_whole, _line, sure?: string, seen?: string, mark?: string) => {
    if (sure) signals.confidence = sure.toLowerCase() as Signals["confidence"];
    if (seen) signals.source = seen.toLowerCase() as Signals["source"];
    if (mark) signals.dispute = mark.trim();
    return "";
  });
  return { text: words.trim(), signals };
}

export function asShown(turn: { learner: string; signals?: Signals | null }): { text: string; signals: Signals } {
  return turn.signals ? { text: turn.learner, signals: turn.signals } : writtenBefore(turn.learner);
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

type OpenNow = { text: string; check?: boolean; known?: boolean } | null;

const keptFor = (task: NonNullable<OpenNow>, kept: Memory | null): Memory | null => (kept !== null && kept.task === task.text ? kept : null);

export function fromMemory(task: OpenNow, kept: Memory | null): boolean {
  if (task === null) return false;
  return keptFor(task, kept)?.on ?? task.check === true;
}

export function turnMemory(task: NonNullable<OpenNow>, kept: Memory | null, on: boolean): Memory {
  const was = keptFor(task, kept);
  return { task: task.text, on, seen: was?.seen === true || !on, ...(was?.opened ? { opened: true } : {}) };
}

export function lookedAt(task: NonNullable<OpenNow>, kept: Memory | null): Memory | null {
  if (task.known === false) return kept;
  const was = keptFor(task, kept);
  if (was?.opened) return was;
  return { task: task.text, on: fromMemory(task, kept), seen: was?.seen === true, opened: true };
}

export function keptThrough(kept: Memory | null, task: string | null): Memory | null {
  return kept === null || task === null || kept.task === task ? kept : null;
}

export function sourceOf(task: OpenNow, kept: Memory | null): SourceState | null {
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
  const parts = [line.quote !== null ? withQuote(line.quote, words) : words];
  if (line.files.length > 0) parts.push(attachedWords(line.files, onTask && line.quote === null));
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

const ATTACHED = /(?:^|\n\n)(?:(?:Photos?|Files?) of my working: (.+)|(?:A file|Files) for you to read: (.+?)\. (?:It|They) may be my working or (?:course material|material I’m learning from)\.)\s*$/;

export function splitAttached(text: string): { text: string; files: string[]; working: boolean } {
  const found = ATTACHED.exec(text);
  if (!found) return { text, files: [], working: false };
  const list = (found[1] ?? found[2] ?? "").split(", ").map((each) => each.trim()).filter(Boolean);
  return { text: text.slice(0, found.index).trim(), files: list, working: found[1] !== undefined };
}
