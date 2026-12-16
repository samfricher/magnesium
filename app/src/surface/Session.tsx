import { forwardRef, startTransition, useCallback, useEffect, useImperativeHandle, useLayoutEffect, useMemo, useReducer, useRef, useState } from "react";

import { DRAWN_AT_MOST, FIRST_PAGE, OLDER_PAGE, takeTurns } from "../ahead";
import { holdsWords, keptAmong, markedSince, marksSoFar, NO_DRAFT, sameDraft, together, type Draft, type Sent } from "../draft";
import { sentMaths } from "../maths";
import { NONE_WAITING, nextToGo, reached, waits, type Box } from "../sendQueue";
import { busy as isBusyNow, CHECKS_WORDS, disputeWords, emptySession, fromMemory, keptThrough, linksOpenBeside, lookedAt, openingWords, opening, pickedWords, reduce, sourceOf, STUCK, taskLeftAt, turnMemory, turnOf, tutorText, unanswered, withMark, type LessonTurn, type Said, type SessionState } from "../lesson";
import { drawHeadNow, stillHeld } from "../stepHead";
import { actionOf, flushPlaces, keepChange, keyName, keepPlace, movePlace, placeKey as keyOf, placeOf, type KeyAction, type Memory, type Prefs } from "../prefs";
import { answerLabel } from "../formats";
import { coverage, hasTask, heldAnswerGoes, liftMath, poses, renderMarkdown } from "../render";
import { sentHomeDraft } from "../homeDraft";
import { becameTurn, giveToLine, hold, turnKey, withHeld, type Held, type HomeAnswer } from "../heldAnswer";
import { setupReady } from "../setup";
import type { SourceRef } from "../sources";
import { isVisual, sourceAt, visualNews } from "../visual/known";
import { pictureGoing } from "../visual/going";
import type { AgentEvent, Answer, Core, Decision, Home, LessonPage, Mark, Plan, Setup, Signals, Struck, Turn as SavedTurn } from "../types";
import { displayName, firstWords, goalName, markWords, namedByItsWords, passDaySpoken, passWords, planDiff, withoutPaths, type PlanDiff } from "../words";
import { firstDue } from "../next";
import { AnswerCard } from "./AnswerCard";
import { Composer, type ComposerHandle, type Sending } from "./Composer";
import { Cards, markArrived, Notices, Turn, Working } from "./Conversation";
import { tabId } from "../pages/Tabs";
import { PlanPanel } from "./PlanPanel";
import { SidePanel } from "./SidePanel";
import type { Cited, DocHandle } from "./DocView";
import { docsOf, keepDocs, moveDocs, onLooked, sessionDocsKey, tellLooked, withClosed, withOpened, type Docs } from "../docs";
import { Line, Rich } from "./Rich";
import type { LineRow } from "./LineMenu";
import { useModelPicker } from "./ModelPicker";
import { SessionRecord } from "./Record";
import { pageClock, wordsBatch, type WordsBatch } from "../wordsBatch";
import { onStruck, tellStruck } from "../itemMarks";
import { onCopyMaths, quotable, selectedWords, selecting } from "../selection";
import { readingSpot } from "../reading";
import { rebuild, type PageStart } from "../rebuild";
import { liftTask, setDown, taskBox } from "../taskRule";
import { askInShort, askOf, parkedAsk } from "../taskLine";

export type Pending =
  | { kind: "start" }
  | { kind: "checks"; answer?: HomeAnswer }
  | { kind: "paper"; shown: string; sent: string };

export type { HomeAnswer };

export type SessionTab = { key: string; kind: "session"; folder: string; session: string | null; title: string; pending?: Pending };

export type AnswerPage = "folded" | "open" | null;

export type SessionHandle = {
  event: (event: AgentEvent) => void;
  command: (command: string) => boolean;
  escape: () => boolean;
  drop: (paths: string[]) => void;
  close: () => Promise<void>;
  release: () => void;
  state: () => SessionState;
  say: (text: string, said?: Said) => Promise<void>;
  start: (words?: string) => Promise<boolean>;
  checks: (answer?: HomeAnswer) => Promise<boolean>;
  taskOpen: () => boolean;
  answerPage: () => AnswerPage;
  busy: () => boolean;
  docs: () => Docs;
  docCovered: () => boolean;
  probe: () => { phase: string; line: "end" | "raised" | "away"; task: string | null; open: boolean; busy: boolean; page: AnswerPage };
};

type Props = {
  tab: SessionTab;
  active: boolean;
  live: boolean;
  api: Core;
  setup: Setup | null;
  setupWait: Promise<Setup> | null;
  prefs: Prefs;
  panel: boolean;
  panelWidth: number;
  onPanelWidth: (width: number) => void;
  onShowPanel: () => void;
  onDocsChange: () => void;
  covered: boolean;
  elsewhereBusy: boolean;
  claim: (key: string) => void;
  register: (key: string, handle: SessionHandle | null) => void;
  onSession: (key: string, session: string) => void;
  onTitle: (key: string, title: string) => void;
  onBusy: (key: string, busy: boolean) => void;
  onAsking: (key: string, asking: boolean) => void;
  onEngine: () => void;
  onSignIn: () => void;
  onTaskChange: (key: string, open: boolean) => void;
  onAnswerPage: (key: string, page: AnswerPage) => void;
  onStarted: (key: string) => void;
};

export { setupReady };

const CARD_SEEN = 64;
const PART_SEEN = 96;

export type OpenTask = { text: string; at: number; check?: boolean };

function AnswersOnly() {
  return (
    <p className="answers-only" data-role="answers-only">
      Answers only, until this sitting ends. Say so to practise again.
    </p>
  );
}

export function openTaskOf(session: SessionState, turns: LessonTurn[]): OpenTask | null {
  if (session.task !== undefined && !(session.task.text === null && session.task.fallback)) {
    const text = session.task.text;
    if (!text) return null;
    const check = session.task.check === true ? { check: true } : {};
    for (let i = turns.length - 1; i >= 0; i--) if (turns[i].posed === text || poses(turns[i].tutor, text)) return { text, at: i, ...check };
    return { text, at: -1, ...check };
  }
  const at = taskLeftAt(turns, hasTask, session.task !== undefined);
  return at >= 0 ? { text: taskText(turns[at].tutor), at } : null;
}

export function taskMayBeOpen(session: SessionState): boolean {
  return session.task === undefined || session.task.fallback === true;
}

function taskText(reply: string): string {
  const found = [...reply.matchAll(/\*\*(?:task|check|quick check|question|your turn|try it|try this|redo|paper redo|now you)\b/gi)].pop();
  return found?.index !== undefined ? reply.slice(found.index) : reply;
}

type Loaded = { id: string | null; turns: SavedTurn[]; start: PageStart; marks: Mark[] | null; asking: boolean };

const afterFrame = () =>
  new Promise<void>((done) =>
    requestAnimationFrame(() => {
      const channel = new MessageChannel();
      channel.port1.onmessage = () => done();
      channel.port2.postMessage(0);
    }),
  );

async function warmReplies(turns: SavedTurn[]): Promise<void> {
  const left = turns.filter((turn) => !turn.interrupted && turn.tutor.trim() !== "").map((turn) => turn.tutor);
  while (left.length > 0) {
    await afterFrame();
    const until = performance.now() + 3;
    do renderMarkdown(left.shift() as string, true);
    while (left.length > 0 && performance.now() < until);
  }
}

const freshLoaded = (): Loaded => ({ id: null, turns: [], start: { open: null, beforeMs: null }, marks: null, asking: false });
const startOf = (page: LessonPage): PageStart => ({ open: page.open_task ?? null, beforeMs: page.before_ms ?? null });

type Rest = {
  course: string | null;
  next: string;
  where: string | null;
  line: boolean;
  start: (() => void) | null;
  choices: { label: string; run: () => void }[];
  keys: string;
  skip: (() => void) | null;
};

function Choices({ choices, focus }: { choices: Rest["choices"]; focus: boolean }) {
  const refs = useRef<(HTMLButtonElement | null)[]>([]);
  useEffect(() => {
    if (focus) refs.current[0]?.focus({ preventScroll: true });
  }, [choices.length, focus]);
  return (
    <div className="choices-rest" role="group">
      {choices.map((choice, at) => (
        <button
          key={choice.label}
          ref={(el) => (refs.current[at] = el)}
          className="choice-rest"
          onClick={choice.run}
          onKeyDown={(event) => {
            const step = event.key === "ArrowDown" ? 1 : event.key === "ArrowUp" ? -1 : 0;
            if (step === 0) return;
            event.preventDefault();
            refs.current[(at + step + choices.length) % choices.length]?.focus();
          }}
        >
          {choice.label}
        </button>
      ))}
    </div>
  );
}

function liveTurn(session: SessionState): LessonTurn | null {
  return session.live ? turnOf(session.live) : null;
}

const NO_MATHS: string[] = [];

const inShort = (task: string) => parkedAsk(task) ?? firstWords(askInShort(task));
const copyOf = (task: string) => (askOf(task) !== task.trim() || /^(?:\*\*|#)/.test(task.trim()) ? inShort(task) : parkedAsk(task));

function asksSomething(live: NonNullable<SessionState["live"]>): boolean {
  return live.said === "help" || (live.said !== "answer" && (Boolean(live.signals?.dispute) || live.learner.startsWith("> ") || /\?\s*$/.test(live.learner)));
}

const SIZING_MS = 6;

function sizeBefore(turns: HTMLElement[], end: number, room: number) {
  const sized: HTMLElement[] = [];
  let height = 0;
  for (let n = end - 1; n >= 0 && height < room; n--) {
    turns[n].dataset.sizing = "";
    height += turns[n].offsetHeight;
    sized.push(turns[n]);
  }
  if (sized.length > 0) requestAnimationFrame(() => requestAnimationFrame(() => sized.forEach((turn) => delete turn.dataset.sizing)));
}

export const Session = forwardRef<HTMLDivElement, Props>(function Session(props, outer) {
  const { tab, api } = props;
  const folder = tab.folder;
  const [phase, setPhase] = useState<"loading" | "rest" | "lesson">("loading");
  const [home, setHome] = useState<Home | null>(null);
  const [plan, setPlan] = useState<Plan | null>(null);
  const [session, dispatch] = useReducer(reduce, emptySession);
  const [sittingStart, setSittingStart] = useState(0);
  const [unloaded, setUnloaded] = useState(0);
  const [recordPage, setRecordPage] = useState<{ id: string; turns: SavedTurn[]; start: PageStart } | null>(null);
  const [knownMarks, setKnownMarks] = useState<Mark[] | null>(null);
  const loaded = useRef<Loaded>(freshLoaded());
  const [sittingTitle, setSittingTitle] = useState<string>(tab.title);
  const [raised, setRaisedState] = useState(false);
  const [atEnd, setAtEnd] = useState(true);
  const [cardSeen, setCardSeen] = useState(true);
  const [notes, setNotes] = useState<string[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [changed, setChanged] = useState<PlanDiff | null>(null);
  const [painted, setPainted] = useState(false);
  const [scrolled, setScrolled] = useState(false);
  const [markSaid, setMarkSaid] = useState("");
  const [onlyTask, setOnlyTask] = useState(false);
  const [memoryKept, setMemoryKept] = useState<Memory | null>(() => placeOf(keyOf(folder, tab.session, tab.key)).memory);
  const [settling, setSettling] = useState(false);
  const [acted, setActed] = useState(0);
  const act = useCallback(() => setActed((n) => n + 1), []);
  const [copy, setCopy] = useState<string | null>(null);
  const decided = useRef("");
  const wantedCopy = useRef<() => string | null>(() => null);
  const surface = useRef<HTMLElement>(null);
  const [heldStep, setHeldStep] = useState<number | null>(null);
  const nowRef = useRef<HTMLElement>(null);
  const box = useRef<HTMLDivElement>(null);
  const lineRef = useRef<ComposerHandle>(null);
  const cardRef = useRef<ComposerHandle>(null);
  const waiting = useRef(NONE_WAITING);
  const cardWaits = useCallback((on: boolean) => void (waiting.current = waits(waiting.current, "card", on)), []);
  const lineWaits = useCallback((on: boolean) => void (waiting.current = waits(waiting.current, "line", on)), []);
  const [side, setSideState] = useState<"answer" | "chat">("answer");
  const sideNow = useRef(side);
  const setSide = useCallback((next: "answer" | "chat") => {
    if (sideNow.current === next) return;
    sideNow.current = next;
    setSideState(next);
  }, []);
  const cardUpNow = useRef(false);
  const onCard = () => cardUpNow.current && sideNow.current === "answer" && cardRef.current !== null;
  const front = () => (onCard() ? cardRef.current : lineRef.current);
  const boxInFront = () => {
    const card = onCard();
    return () => (card ? cardRef.current : null) ?? lineRef.current;
  };
  const left = useRef<{ draft: Draft; card: number } | null>(null);
  const onItsWay = useRef<Sent | null>(null);
  const heard = useRef(false);
  const comingBack = useRef<Sent | null>(null);
  const [, setReturns] = useState(0);
  const [deciding, setDeciding] = useState(false);
  const [going] = useState(pictureGoing);
  const modelAt = useMemo(() => ({ folder, session: props.tab.session, live: props.live }), [folder, props.tab.session, props.live]);
  const picker = useModelPicker({ api, at: modelAt, onClose: () => front()?.focus() });
  const spot = useRef(readingSpot(() => surface.current, () => nowRef.current)).current;
  const inFront = useRef(props.active);
  inFront.current = props.active;
  const restoring = useRef<number | null>(null);
  const started = useRef(false);
  const [homeAnswer, setHomeAnswerState] = useState<Held | null>(null);
  const [otherCheck, setOtherCheck] = useState<string | null>(null);
  const homeAnswerNow = useRef<typeof homeAnswer>(null);
  const setHomeAnswer = useCallback((next: typeof homeAnswer | ((old: typeof homeAnswer) => typeof homeAnswer)) => {
    const value = typeof next === "function" ? next(homeAnswerNow.current) : next;
    homeAnswerNow.current = value;
    setHomeAnswerState(value);
  }, []);
  const withdrawHomeAnswer = useCallback((another = false) => {
    const held = homeAnswerNow.current;
    if (!held || held.sending || held.back) return;
    setHomeAnswer({ ...held, back: true });
    withdrawn.current = held;
    if (another) setOtherCheck(held.question);
  }, [setHomeAnswer]);
  const backWaited = useRef(0);
  const backTimer = useRef<number | null>(null);
  const giveBack = useCallback(() => {
    const held = homeAnswerNow.current;
    if (!held || !held.back) return;
    const went = giveToLine(held, front(), backWaited.current, 20);
    if (went === "given") {
      backWaited.current = 0;
      setHomeAnswer(null);
    } else if (went === "wait" && backTimer.current === null) {
      backTimer.current = window.setTimeout(() => {
        backTimer.current = null;
        if (!homeAnswerNow.current?.back) return;
        backWaited.current += 1;
        giveBack();
      }, 50);
    }
  }, [setHomeAnswer]);
  useLayoutEffect(giveBack);
  useEffect(
    () => () => {
      if (backTimer.current !== null) window.clearTimeout(backTimer.current);
      backTimer.current = null;
    },
    [],
  );

  const withdrawn = useRef<HomeAnswer | null>(null);

  const provisionalTitle = useRef(false);
  const typedAtStart = useRef<string>("");

  const place = keyOf(folder, tab.session, tab.key);
  const placeWas = useRef(place);
  useLayoutEffect(() => {
    if (placeWas.current === place) return;
    movePlace(placeWas.current, place);
    placeWas.current = place;
  }, [place]);

  const docsKey = sessionDocsKey(folder, tab.session, tab.key);
  const [docs, setDocsState] = useState<Docs>(() => docsOf(docsKey));
  const [goTo, setGoTo] = useState(0);
  const [cited, setCited] = useState<Cited | null>(null);
  const [picking, setPicking] = useState(false);
  useEffect(() => {
    if (!props.active) setPicking(false);
  }, [props.active]);
  const docView = useRef<DocHandle | null>(null);
  const keptDocsKey = useRef(docsKey);
  useEffect(() => {
    if (keptDocsKey.current !== docsKey) moveDocs(keptDocsKey.current, docsKey);
    keptDocsKey.current = docsKey;
  }, [docsKey]);
  const setDocs = useCallback((next: Docs) => {
    setDocsState(next);
    docsNow.current = next;
    keepDocs(keptDocsKey.current, next);
    now.current.props.onDocsChange();
  }, []);
  const docsNow = useRef(docs);
  docsNow.current = docs;

  const now = useRef({ props, phase, home, plan, session, raised, atEnd, place, task: null as OpenTask | null, page: null as AnswerPage });
  now.current = { props, phase, home, plan, session, raised, atEnd, place, task: now.current?.task ?? null, page: now.current?.page ?? null };

  useImperativeHandle(outer, () => box.current!);

  const note = useCallback((said: string) => {
    const text = withoutPaths(said.replace(/^Error: /, ""));
    if (now.current.phase === "lesson") dispatch({ type: "note", notice: { kind: "turn", text } });
    else setNotes((old) => [...old.filter((n) => n !== text), text].slice(-3));
  }, []);

  const setRaised = useCallback(
    (up: boolean) => {
      if (now.current.raised !== up) act();
      now.current.raised = up;
      setRaisedState(up);
    },
    [act],
  );
  const raise = useCallback(() => {
    if (now.current.phase !== "lesson" || now.current.atEnd || now.current.raised) return;
    const foot = nowRef.current?.querySelector(".foot")?.getBoundingClientRect();
    const view = surface.current?.getBoundingClientRect();
    if (cardUpNow.current && foot && view && foot.top < view.bottom - 48) {
      spot.follow();
      return act();
    }
    setRaised(true);
  }, [act, setRaised, spot]);

  const wrote = useCallback(() => {
    spot.wrote();
    raise();
  }, [raise, spot]);
  const beganOrCleared = useCallback(() => {
    spot.wrote();
    act();
  }, [act, spot]);

  const refreshHome = useCallback(async (): Promise<Home | null> => {
    try {
      const fresh = await api.home(folder);
      now.current.home = fresh;
      setHome(fresh);
      return fresh;
    } catch (problem) {
      setError(String(problem));
      return null;
    }
  }, [api, folder]);

  const refreshPlan = useCallback(async (): Promise<Plan | null> => {
    try {
      const fresh = await api.plan(folder);
      now.current.plan = fresh;
      setPlan(fresh);
      return fresh;
    } catch {
      return null;
    }
  }, [api, folder]);

  useEffect(() => {
    let alive = true;
    void (async () => {
      const kept = placeOf(place);
      if (tab.session) {
        const id = tab.session;
        const marking = api.marks(folder).catch(() => null);
        const opening = refreshHome();
        const planning = refreshPlan();
        const page = await takeTurns(api, folder, id);
        if (!alive) return;
        const held: Loaded = { id, turns: page.turns, start: startOf(page), marks: null, asking: false };
        loaded.current = held;
        setUnloaded(page.from);
        dispatch({ type: "shown", turns: rebuild(page.turns, null, id, held.start), ...(page.last_noted ? { task: { text: page.last_noted.task, check: page.last_noted.check } } : {}) });
        setSittingStart(0);
        restoring.current = kept.seenMs > 0 ? kept.fromFoot : 0;
        setPhase("lesson");
        void api
          .answersOnly(folder)
          .then((on) => on && alive && dispatch({ type: "event", event: { type: "answers_only", on } }))
          .catch(() => {});
        const marks = await marking;
        if (alive && kept.sent) {
          const fresh = keptAmong(kept.sent, page.turns) ? page.turns : (await api.lessonPage(folder, id, null, FIRST_PAGE).catch(() => null))?.turns;
          if (alive && fresh) leftOnItsWay(kept.sent, fresh, marks);
        }
        if (alive && marks && marks.length > 0) {
          held.marks = marks;
          setKnownMarks(marks);
          dispatch({ type: "marks", turns: rebuild(held.turns, marks, id, held.start) });
        }
        const opened = await opening;
        if (alive && !tab.title && opened?.last?.goal) setSittingTitle(opened.last.goal);
        void planning;
      } else {
        const known = now.current.home;
        const [opened] = await Promise.all([known ? Promise.resolve(known) : refreshHome(), refreshPlan()]);
        if (known) void refreshHome();
        if (!alive) return;
        void opened;
        comingBack.current = kept.sent;
        setPhase("rest");
      }
    })();
    return () => {
      alive = false;
    };
  }, []);

  const placeHead = (ms: number) => {
    const reply = replyOf(ms);
    const view = surface.current;
    const folded = now.current.page === "folded";
    const shown = !folded && now.current.props.active && view !== null && view.clientHeight > 0;
    const place = { folded, shown, replyTop: shown && reply ? reply.getBoundingClientRect().top : null, viewTop: shown && view ? view.getBoundingClientRect().top : 0 };
    if (!drawHeadNow(place)) setHeldStep(ms);
  };
  const replyOf = (ms: number) => surface.current?.querySelector<HTMLElement>(`article.turn[data-ms="${ms}"] .tutor`) ?? null;

  const marksKnown = (): Mark[] => {
    const { earlier, live } = now.current.session;
    return [...(loaded.current.marks ?? []), ...earlier.flatMap((turn) => turn.marks ?? []), ...(live?.marks ?? [])];
  };
  const sendsFrom = (role: Sent["role"], learner: string, draft: Draft): Sent => {
    const ms = Math.max(Date.now(), (now.current.session.live?.since ?? 0) + 1);
    return { role, learner, ms, draft, marks: marksSoFar(marksKnown(), ms) };
  };
  const settleSent = (sent: Sent) => {
    if (onItsWay.current?.ms === sent.ms) onItsWay.current = null;
    if (placeOf(now.current.place).sent?.ms === sent.ms) keepPlace(now.current.place, { sent: null });
  };
  const comesBack = (sent: Sent) => {
    if (onItsWay.current?.ms === sent.ms) onItsWay.current = null;
    cardRef.current?.unqueue();
    lineRef.current?.unqueue();
    waiting.current = NONE_WAITING;
    comingBack.current = sent;
    dispatch({ type: "unsent", ms: sent.ms });
    setReturns((n) => n + 1);
  };
  const markedAlready = (sent: Sent, marks: Mark[] | null) => {
    if ((sent.role !== "answer" && sent.role !== "line") || !marks || !markedSince(sent, marks)) return false;
    settleSent(sent);
    note("The tutor stopped, but it had already marked your answer. The mark is in Your work.");
    return true;
  };
  const reachedNoTutor = async (sent: Sent) => {
    onItsWay.current = null;
    cardRef.current?.unqueue();
    lineRef.current?.unqueue();
    waiting.current = NONE_WAITING;
    if (sent.role === "answer" || sent.role === "line") {
      setDeciding(true);
      const marks = await Promise.race([api.marks(folder).catch(() => null), new Promise<null>((done) => window.setTimeout(() => done(null), 2000))]);
      setDeciding(false);
      if (markedAlready(sent, marks)) return;
    }
    comesBack(sent);
  };
  const leftOnItsWay = (sent: Sent, turns: SavedTurn[], marks: Mark[] | null) => {
    if (keptAmong(sent, turns)) settleSent(sent);
    else if (!markedAlready(sent, marks)) comesBack(sent);
  };

  const onEvent = (event: AgentEvent) => {
    const before = now.current.session.live;
    if (event.type === "step_begun" && before) placeHead(before.since);
    if ((event.type === "text_delta" || event.type === "text_done") && event.text.trim() !== "") heard.current = true;
    const unheard = event.type === "exited" || (event.type === "turn_ended" && unanswered(event, heard.current));
    const sent = onItsWay.current;
    dispatch({ type: "event", event });
    const { props } = now.current;
    if (sent && unheard) void reachedNoTutor(sent);
    else if (sent && event.type === "turn_ended") settleSent(sent);
    if (event.type === "turn_ended" || event.type === "exited") going.ended(event.type === "turn_ended" && !unheard);
    if (event.type === "ready") {
      if (event.plugin_missing) void api.interrupt().catch(() => {});
      if (event.session_id && event.session_id !== props.tab.session) props.onSession(props.tab.key, event.session_id);
    }
    if (event.type === "turn_started") {
      props.onBusy(props.tab.key, true);
      setOnlyTask(false);
      setSettling(true);
    }
    if (event.type === "open_task" || event.type === "settled" || event.type === "exited") setSettling(false);
    if (event.type === "turn_ended" && now.current.session.task === undefined) setSettling(false);
    const held = homeAnswerNow.current;
    if (held && !held.ended && !held.sending && (event.type === "turn_ended" || event.type === "exited")) {
      if (unheard || (event.type === "turn_ended" && event.interrupted)) withdrawHomeAnswer();
      else setHomeAnswer({ ...held, ended: true });
    }
    if (event.type === "turn_ended" || event.type === "exited") props.onBusy(props.tab.key, false);
    if (event.type === "turn_ended") void refreshHome();
    if (event.type === "turn_started") setMarkSaid("");
    if (event.type === "marked") {
      const { mark } = event;
      if (loaded.current.marks) loaded.current.marks = withMark(loaded.current.marks, mark);
      setKnownMarks((known) => known && withMark(known, mark));
      if (event.quiet) return;
      markArrived(mark.id);
      const words = [markWords(mark), passDaySpoken(mark), passWords(mark)].filter(Boolean).join(" ");
      setMarkSaid((said) => (said ? `${said} ${words}` : words));
    }
    if (event.type === "turn_ended" && provisionalTitle.current) void nameByOwnGoal();
    if (event.type === "plan_changed") {
      const was = now.current.plan;
      void refreshPlan().then((fresh) => {
        if (!fresh) return;
        const diff = planDiff(was, fresh);
        if (diff.changes.length === 0) return;
        dispatch({ type: "planned", change: diff });
        const live = now.current.session.live;
        const sessionId = now.current.props.tab.session;
        if (live && sessionId) keepChange(sessionId, live.learner, tutorText(live), { ...(live.change ?? {}), ...diff, changes: [...(live.change?.changes ?? []), ...diff.changes] });
        setChanged((old) => ({
          changes: [...(old?.changes ?? []), ...diff.changes],
          moved: { ...(old?.moved ?? {}), ...diff.moved },
          examFrom: old?.examFrom ?? diff.examFrom,
        }));
      });
    }
  };

  const begin = async (resume: boolean, shown: string, said: Said | undefined, title: string, send: (api: Core) => Promise<void>, sent?: Sent): Promise<boolean> => {
    const { props, phase: from } = now.current;
    const titleWas = props.tab.title;
    let setup = props.setup;
    if (!setup && props.setupWait) setup = await props.setupWait.catch(() => null);
    if (!setupReady(setup)) {
      setError("This Mac is not set up for lessons yet. Home says what it needs.");
      return false;
    }
    setError(null);
    setNotes([]);
    setSittingTitle(title);
    props.onTitle(props.tab.key, title);
    setChanged(null);
    spot.follow();
    setPhase("lesson");
    keepPlace(now.current.place, { inLesson: true });
    props.claim(props.tab.key);
    try {
      const opened = await api.openSession(resume, { folder, session: resume ? props.tab.session : null, title });
      if (!resume) {
        loaded.current = freshLoaded();
        setUnloaded(0);
        setRecordPage(null);
        dispatch({ type: "opened", turns: opened.turns });
      } else dispatch({ type: "reopened" });
      setSittingStart(0);
      heard.current = false;
      dispatch({ type: "sent", shown, now: sent?.ms ?? Date.now(), ...(said ? { said } : {}) });
      await send(api);
      props.onEngine();
      return true;
    } catch (problem) {
      if (from !== "rest" || resume) {
        dispatch({ type: "failed", error: String(problem) });
        return false;
      }
      provisionalTitle.current = false;
      dispatch({ type: "reset" });
      setSittingTitle(titleWas);
      props.onTitle(props.tab.key, titleWas);
      setError(String(problem).replace(/^Error: /, ""));
      setPhase("rest");
      keepPlace(now.current.place, { inLesson: false });
      return false;
    }
  };

  const start = async (words?: string, skipChecks = false, sent?: Sent): Promise<boolean> => {
    const { home, plan, props } = now.current;
    if (!home) return false;
    let current = home;
    if (home.state === "not_set_up") {
      try {
        current = await api.setUp(folder);
        setHome(current);
      } catch (problem) {
        setError(String(problem));
        return false;
      }
    }
    const continuing = props.tab.session !== null;
    const typed = words?.trim() ?? "";
    const item = plan?.items.find((each) => each.status === "doing") ?? plan?.items.find((each) => each.status === "todo") ?? null;
    if (typed !== "") {
      if (!continuing) {
        provisionalTitle.current = true;
        typedAtStart.current = typed;
      }
      return begin(continuing, typed, undefined, continuing ? sittingTitle : (item?.title ?? displayName(current.name)), (api) => api.sendNewLesson(typed), sent);
    }
    const title = continuing ? sittingTitle || current.last?.goal || displayName(current.name) : (item?.title ?? displayName(current.name));
    const shown = openingWords(
      { stoppedAt: continuing ? (current.last?.stopped_at ?? null) : null, studiedBefore: continuing, title: continuing ? title : (item?.title ?? displayName(current.name)) },
      skipChecks,
    );
    return begin(continuing, shown, "opening", title, (api) => api.sendNewLesson(shown));
  };

  const checks = async (answer?: HomeAnswer): Promise<boolean> => {
    if (answer && answer.words.trim() !== "") setHomeAnswer(hold(answer, Date.now()));
    const begun = now.current.home !== null && (await begin(false, CHECKS_WORDS, "opening", "Quick checks", (api) => api.sendNewLesson(CHECKS_WORDS)));
    if (!begun) withdrawHomeAnswer();
    return begun;
  };

  const say = async (text: string, said?: Said, question?: string, held?: Held, signals?: Signals, sent?: Sent): Promise<boolean> => {
    const { session, props } = now.current;
    const picture = signals ? visualNews(box.current) : null;
    if (picture) signals = { ...signals, picture: picture.line };
    if (!held) withdrawHomeAnswer();
    setOtherCheck(null);
    const fromHome = held ?? (withdrawn.current && [withdrawn.current.words, sentMaths(withdrawn.current.words).text].includes(text.trim()) ? withdrawn.current : null);
    let shown = false;
    try {
      if (!session.open || !props.live) {
        props.claim(props.tab.key);
        await api.openSession(true, { folder, session: props.tab.session });
        dispatch({ type: "reopened" });
        props.onEngine();
      }
      spot.follow();
      heard.current = false;
      dispatch({ type: "sent", shown: text, now: sent?.ms ?? Date.now(), ...(said ? { said } : {}), ...(question ? { question } : {}), ...(signals ? { signals } : {}), ...(held ? { held: held.key } : {}) });
      shown = true;
      act();
      going.with(picture);
      await api.send(text, signals);
      if (fromHome) {
        sentHomeDraft(folder, fromHome.question, fromHome.words);
        if (fromHome === withdrawn.current) withdrawn.current = null;
      }
    } catch (problem) {
      going.with(null);
      if (shown) dispatch({ type: "failed", error: String(problem) });
      else note(String(problem));
      dispatch({ type: "released" });
      if (sent && !shown && held) settleSent(sent);
      else if (sent && onItsWay.current === sent) {
        if (held) withdrawn.current = held;
        comesBack(sent);
      }
    }
    return shown;
  };

  const onSend = useCallback((sending: Sending) => {
    const { session, props } = now.current;
    const { text, role, signals, draft } = sending;
    const sent = text.trim() === "" ? null : sendsFromRef.current(role, text, draft);
    if (sent) {
      onItsWay.current = sent;
      keepPlace(now.current.place, { sent });
    }
    if (role === "rest" || (props.tab.session === null && session.live === null && session.earlier.length === 0)) {
      void startRef.current(text, false, sent ?? undefined).then((begun) => {
        if (!begun && sent && onItsWay.current === sent) comesBackRef.current(sent);
      });
      return;
    }
    setRaised(false);
    void sayRef.current(text, role === "answer" ? "answer" : undefined, now.current.task?.text, undefined, signals, sent ?? undefined);
  }, [setRaised]);
  const sendsFromRef = useRef(sendsFrom);
  sendsFromRef.current = sendsFrom;
  const comesBackRef = useRef(comesBack);
  comesBackRef.current = comesBack;
  const startRef = useRef(start);
  startRef.current = start;
  const sayRef = useRef(say);
  sayRef.current = say;

  const askHelp = useCallback((words: string, signals: Signals) => void sayRef.current(words, "help", undefined, undefined, signals), []);
  const [askedMark, setAskedMark] = useState<string | null>(null);
  const openMark = useCallback((mark: Mark) => {
    setAskedMark(mark.id);
    now.current.props.onShowPanel();
  }, []);
  const dispute = useCallback((mark: Mark) => {
    if (isBusyNow(now.current.session)) return;
    void sayRef.current(disputeWords(mark), undefined, undefined, undefined, { dispute: mark.id });
  }, []);
  useEffect(
    () =>
      onStruck(folder, (after) => {
        if (!after.marks) return;
        loaded.current.marks = after.marks;
        setKnownMarks(after.marks);
        dispatch({ type: "struck", marks: after.marks, task: after.session !== null && after.session === now.current.props.tab.session && !isBusyNow(now.current.session) ? after.task : null });
      }),
    [folder],
  );
  const striking = useRef(false);
  const strike = useCallback(
    async (marks: Mark[], struck: boolean) => {
      if (striking.current) return;
      if (isBusyNow(now.current.session)) return note("The mark can be changed when the reply ends.");
      const answers = [...new Set(marks.filter((mark) => mark.record).map((mark) => mark.id.split(":")[0]))];
      const session = now.current.props.tab.session;
      const after: Struck[] = [];
      striking.current = true;
      try {
        for (const answer of answers) after.push(await api.strike(folder, session, answer, struck));
        setMarkSaid(struck ? "Not an answer. The mark no longer counts." : "The mark counts again.");
      } catch (problem) {
        note(String(problem));
      } finally {
        striking.current = false;
      }
      if (after.length === 0) return;
      tellStruck(folder, after[after.length - 1]);
      void refreshHome();
    },
    [api, folder, note, refreshHome],
  );

  const stop = async () => {
    const { session, props } = now.current;
    if (!props.live || !session.open) return;
    const turns = [...session.earlier, ...(liveTurn(session) ? [liveTurn(session)!] : [])];
    const open = openTaskOf(session, turns);
    const line = open ? firstWords(askInShort(open.text)) : null;
    try {
      await api.stop(line);
    } catch (problem) {
      setError(String(problem));
    }
    keepPlace(now.current.place, { inLesson: false });
  };

  const interrupt = useCallback(() => {
    if (now.current.props.live) void api.interrupt().catch((problem) => note(String(problem)));
  }, [api, note]);

  useEffect(() => {
    const pending = tab.pending;
    if (!pending || started.current || phase === "loading") return;
    started.current = true;
    props.onStarted(tab.key);
    if (pending.kind === "start") void start();
    else if (pending.kind === "checks") void checks(pending.answer);
    else if (pending.kind === "paper") void begin(true, pending.shown, undefined, sittingTitle || "The paper", (api) => api.sendShown(pending.shown, pending.sent));
  }, [phase, tab.pending]);

  const onPick = useCallback(() => api.pickFiles(), [api]);
  const onAttach = useCallback(
    async (paths: string[], working: boolean) => {
      const saved: string[] = [];
      for (const path of paths) {
        try {
          saved.push(await api.attach(path, working ? "working" : "attached", folder));
        } catch (problem) {
          note(`${path.split("/").pop()}: ${String(problem).replace(/^Error: /, "")}`);
        }
      }
      return saved;
    },
    [api, folder, note],
  );
  const [camera, setCamera] = useState(false);
  const lookForCamera = useCallback(() => {
    void api.cameraDevices().then(
      (devices) => setCamera(devices.length > 0),
      () => setCamera(false),
    );
  }, [api]);
  useEffect(() => {
    if (!props.active) return;
    const later = window.setTimeout(lookForCamera, 1500);
    return () => window.clearTimeout(later);
  }, [props.active, lookForCamera]);
  useEffect(() => {
    let stop: (() => void) | null = null;
    let alive = true;
    void api.onPhotos((arrived) => {
      if (arrived.tab !== tab.key) return;
      if (arrived.error) note(arrived.error);
      if (arrived.paths.length > 0) front()?.add(arrived.paths);
    }).then((off) => (alive ? (stop = off) : off()));
    return () => {
      alive = false;
      stop?.();
    };
  }, [api, note, tab.key]);
  const onTakePhoto = useCallback(
    (at: { x: number; y: number }, working: boolean) => {
      const to = boxInFront();
      void api.takePhoto(at, working ? "working" : "attached", folder, undefined, tab.key).then(
        (paths) => to()?.add(paths),
        (problem) => note(String(problem).replace(/^Error: /, "")),
      );
    },
    [api, folder, note, tab.key],
  );
  const onPasteImage = useCallback((name: string, bytes: Uint8Array, working: boolean) => api.attachBytes(name, bytes, working ? "working" : "attached", folder), [api, folder]);

  const drop = (paths: string[]) => {
    const kinds = /\.(jpe?g|png|heic|heif|tiff?|webp|bmp|pdf)$/i;
    const attach = paths.filter((path) => kinds.test(path));
    const other = paths.filter((path) => !kinds.test(path));
    if (attach.length > 0) {
      const to = boxInFront();
      void onAttach(attach, onCard() || (now.current.props.prefs.answer === "line" && now.current.task !== null)).then((saved) => to()?.add(saved));
    }
    if (other.length > 0) {
      void api.addMaterial(other, folder).then(
        (added) => added.lines.forEach(note),
        (problem) => note(String(problem)),
      );
    }
  };

  const turnPage = (): boolean => {
    const { page } = now.current;
    if (page === null) return false;
    const docs = docsNow.current;
    if (now.current.props.panel && docs.expanded && !docs.lessonFront && !coveredNow.current) setDocs({ ...docs, lessonFront: true });
    setOnlyTask(page === "open");
    setRaised(false);
    spot.follow();
    act();
    requestAnimationFrame(() => front()?.focus());
    return true;
  };

  const panelCommand = (command: string): boolean => {
    const docs = docsNow.current;
    const { props } = now.current;
    const besideNow = coveredNow.current && !docs.lessonFront;
    const focusDoc = () => {
      if (!coveredNow.current) docView.current?.focus();
    };
    switch (command) {
      case "expand-panel": {
        if (!props.panel) props.onShowPanel();
        if (checkHolds.current) return true;
        const filling = !docs.expanded || docs.lessonFront;
        setDocs({ ...docs, expanded: filling, lessonFront: false });
        window.setTimeout(() => (filling ? focusDoc() : front()?.focus()), 80);
        return true;
      }
      case "flip-panel": {
        if (!props.panel) {
          props.onShowPanel();
          setDocs({ ...docs, lessonFront: false });
          for (const ms of [80, 400, 1200]) window.setTimeout(focusDoc, ms);
          return true;
        }
        if (docs.expanded && !besideNow) {
          const toLesson = !docs.lessonFront;
          setDocs({ ...docs, lessonFront: toLesson });
          window.setTimeout(() => (toLesson ? front()?.focus() : focusDoc()), 60);
          return true;
        }
        const inPanel = box.current?.querySelector(".panel.side")?.contains(document.activeElement);
        if (inPanel) front()?.focus();
        else focusDoc();
        return true;
      }
      case "close-document": {
        if (!docs.shown) return false;
        const hadKeys = (document.activeElement as HTMLElement | null)?.closest(".panel.side") !== null;
        const left = withClosed(docs, docs.shown);
        setDocs(left);
        if (hadKeys) window.setTimeout(() => (left.shown ? focusDoc() : front()?.focus()), 120);
        return true;
      }
      case "share-document":
        box.current?.querySelector<HTMLElement>('[data-drive="share-document"]')?.click();
        return true;
      case "open-document":
        if (!props.panel) props.onShowPanel();
        if (docs.expanded && docs.lessonFront) setDocs({ ...docs, lessonFront: false });
        setPicking(true);
        return true;
      case "zoom-in-document":
      case "zoom-out-document":
      case "zoom-fit-document":
        if (coveredNow.current) return true;
        docView.current?.zoom(command === "zoom-in-document" ? 1 : command === "zoom-out-document" ? -1 : 0);
        return docView.current !== null;
    }
    return false;
  };

  const deliverWords = useRef((text: string) => onEvent({ type: "text_delta", text }));
  deliverWords.current = (text: string) => onEvent({ type: "text_delta", text });
  const words = useRef<WordsBatch | null>(null);
  words.current ??= wordsBatch((text) => deliverWords.current(text), pageClock);
  useEffect(() => () => words.current?.drop(), []);

  const handle: SessionHandle = {
    event: (event) => {
      if (event.type === "text_delta") return words.current?.add(event.text);
      words.current?.flush();
      onEvent(event);
    },
    command: (command) => {
      const { phase } = now.current;
      if (command === "hint" || command === "lost" || command === "unknown") {
        if (phase !== "lesson") return false;
        if (!isBusyNow(now.current.session)) {
          const source = sourceOf(now.current.task, memoryNow.current);
          askHelp(STUCK[command], { help: true, ...(source ? { source } : {}) });
        }
        return true;
      }
      if (command === "attach" || command === "photo") {
        front()?.pick();
        return true;
      }
      if (command === "symbols") {
        front()?.toggleSymbols();
        return true;
      }
      if (command === "model") {
        pickerRef.current.toggle();
        return true;
      }
      if (command === "stop-reply") {
        if (isBusyNow(now.current.session)) interrupt();
        return true;
      }
      if (command === "look-back") return turnPage();
      return panelCommand(command);
    },
    escape: () => {
      const fills = docsNow.current.expanded && !docsNow.current.lessonFront && !coveredNow.current;
      if ((now.current.props.panel && fills) || box.current?.querySelector(".panel.side")?.contains(document.activeElement)) {
        if (fills) setDocs({ ...docsNow.current, lessonFront: true });
        front()?.focus();
        return true;
      }
      const { session, raised } = now.current;
      if (isBusyNow(session)) {
        interrupt();
        return true;
      }
      if (raised) {
        setRaised(false);
        return true;
      }
      return false;
    },
    drop,
    close: stop,
    release: () => {
      onItsWay.current = null;
      dispatch({ type: "released" });
      setSettling(false);
    },
    state: () => now.current.session,
    say: async (text, said) => void (await say(text, said, undefined, undefined, said === "answer" ? { answer: true } : undefined)),
    start: (words) => start(words),
    checks: (answer) => checks(answer),
    taskOpen: () => now.current.task !== null,
    answerPage: () => now.current.page,
    busy: () => isBusyNow(now.current.session),
    docs: () => docsDrawn.current,
    docCovered: () => coveredNow.current,
    probe: () => {
      const { phase, raised, atEnd, task, session, page } = now.current;
      return { phase, line: raised ? "raised" : atEnd ? "end" : "away", task: task?.text ?? null, open: session.open, busy: isBusyNow(session) || deciding, page };
    },
  };
  const pickerRef = useRef(picker);
  pickerRef.current = picker;
  const handleRef = useRef(handle);
  handleRef.current = handle;
  useEffect(() => {
    const stable: SessionHandle = {
      event: (e) => handleRef.current.event(e),
      command: (c) => handleRef.current.command(c),
      escape: () => handleRef.current.escape(),
      drop: (p) => handleRef.current.drop(p),
      close: () => handleRef.current.close(),
      release: () => handleRef.current.release(),
      state: () => handleRef.current.state(),
      say: (t, s) => handleRef.current.say(t, s),
      start: (w) => handleRef.current.start(w),
      checks: (a) => handleRef.current.checks(a),
      taskOpen: () => handleRef.current.taskOpen(),
      answerPage: () => handleRef.current.answerPage(),
      busy: () => handleRef.current.busy(),
      docs: () => handleRef.current.docs(),
      docCovered: () => handleRef.current.docCovered(),
      probe: () => handleRef.current.probe(),
    };
    props.register(tab.key, stable);
    return () => props.register(tab.key, null);
  }, [tab.key]);

  useLayoutEffect(() => {
    const at = document.activeElement;
    if (!props.active && at instanceof HTMLElement && box.current?.contains(at)) at.blur();
  }, [props.active]);

  useLayoutEffect(() => {
    const el = surface.current;
    const section = nowRef.current;
    if (!el || !section) return;
    if (phase === "rest") {
      el.scrollTop = section.offsetTop;
      return;
    }
    if (restoring.current !== null) {
      spot.restore(restoring.current);
      restoring.current = null;
    }
  }, [phase, painted]);

  useEffect(() => {
    const el = surface.current;
    const section = nowRef.current;
    if (!el || !section || phase !== "lesson") return;
    const settle = () => {
      if (!inFront.current) return;
      spot.settle();
      keepLineInView();
      setCopy(wantedCopy.current());
    };
    const watch = new ResizeObserver(settle);
    watch.observe(section);
    watch.observe(el);
    settle();
    return () => watch.disconnect();
  }, [phase]);

  const firstDrawnMs = useRef<string | null>(null);
  useLayoutEffect(() => {
    const section = nowRef.current;
    const view = surface.current;
    if (!section || !view) return;
    const drawnTurns = Array.from(section.querySelectorAll<HTMLElement>(":scope > article.turn"));
    const first = drawnTurns[0]?.dataset.ms ?? null;
    const was = firstDrawnMs.current;
    firstDrawnMs.current = first;
    if (was === null || first === was || phase !== "lesson" || !props.active || section.classList.contains("folded") || view.scrollTop > view.clientHeight * 1.5) return;
    sizeBefore(drawnTurns, drawnTurns.findIndex((turn) => turn.dataset.ms === was), view.clientHeight * 1.5);
  });

  const wasFolded = useRef(false);
  useLayoutEffect(() => {
    const unfolded = wasFolded.current && now.current.page !== "folded";
    wasFolded.current = now.current.page === "folded";
    const view = surface.current;
    if (!unfolded || !view || !nowRef.current) return;
    const drawnTurns = Array.from(nowRef.current.querySelectorAll<HTMLElement>(":scope > article.turn"));
    sizeBefore(drawnTurns, drawnTurns.length, view.clientHeight * 1.5);
  });

  const footWas = useRef("");
  useLayoutEffect(() => {
    if (phase !== "lesson" || !props.active) return;
    const foot = `${cardUp} ${cardKey} ${lifted}`;
    if (foot !== footWas.current) spot.wrote();
    footWas.current = foot;
    spot.settle();
    keepLineInView();
  });

  useEffect(() => {
    if (phase !== "loading" && props.active && !painted) requestAnimationFrame(() => setPainted(true));
  }, [phase, props.active, painted]);

  const asking = session.cards.length > 0;
  useEffect(() => {
    props.onAsking(tab.key, asking);
  }, [asking]);

  const placeSeen = () => {
    const el = surface.current;
    if (!el || now.current.phase !== "lesson") return;
    const fromFoot = Math.max(0, el.scrollHeight - el.clientHeight - el.scrollTop);
    setScrolled(el.scrollTop > 4);
    keepPlace(now.current.place, { fromFoot: Math.round(fromFoot) });
  };
  const onScroll = () => {
    if (!inFront.current || now.current.phase !== "lesson") return;
    placeSeen();
    olderIfNear.current();
    if (spot.scrolled()) setCopy(wantedCopy.current());
    const view = surface.current;
    if (now.current.raised && cardUpNow.current && view && view.scrollHeight - view.clientHeight - view.scrollTop < 2) setRaised(false);
    const end = measureEnd();
    if (end === false && !now.current.raised && !front()?.holds() && document.activeElement?.closest(".session.in-front .line.lesson")) {
      (document.activeElement as HTMLElement).blur();
    }
  };

  const measureEnd = (): boolean | null => {
    const el = surface.current;
    if (!el || el.clientHeight === 0 || now.current.phase !== "lesson") return null;
    const field = nowRef.current?.querySelector<HTMLElement>(onCard() ? ".foot .line.for-answer .field-row" : ".foot > .line .field-row");
    const floor = el.getBoundingClientRect().bottom;
    const end = !field || field.getBoundingClientRect().bottom <= floor;
    const card = nowRef.current?.querySelector(".answer-card");
    setCardSeen(card != null && card.getBoundingClientRect().top < floor - CARD_SEEN);
    if (end !== now.current.atEnd) {
      now.current.atEnd = end;
      setAtEnd(end);
    }
    return end;
  };
  const sizeCard = () => {
    const card = nowRef.current?.querySelector<HTMLElement>(".answer-card");
    const view = surface.current;
    if (card && view && view.clientHeight > 0) card.toggleAttribute("data-tall", !now.current.raised && card.offsetHeight > view.clientHeight * 0.7);
  };
  const keepLineInView = () => {
    sizeCard();
    if (measureEnd() === false && front()?.holds() && document.activeElement?.closest(".session.in-front .line.lesson")) raise();
  };
  useEffect(() => {
    if (!props.active) return;
    const frame = requestAnimationFrame(() => measureEnd());
    return () => cancelAnimationFrame(frame);
  }, [props.active, phase]);
  const wasAway = useRef(false);
  useEffect(() => {
    if (!props.active) {
      wasAway.current = true;
      return;
    }
    if (!wasAway.current) return;
    wasAway.current = false;
    const frame = requestAnimationFrame(placeSeen);
    return () => cancelAnimationFrame(frame);
  }, [props.active]);

  const turns: LessonTurn[] = useMemo(() => {
    const live = liveTurn(session);
    return live ? [...session.earlier, live] : session.earlier;
  }, [session]);
  const task = useMemo(() => openTaskOf(session, turns), [session, turns]);
  const taskMaths = useMemo(() => (task ? liftMath(task.text).math.map((each) => each.tex) : NO_MATHS), [task?.text]);
  const label = useMemo(() => (task ? answerLabel(task.text) : null), [task?.text]);
  const openAt = task?.at ?? -1;
  now.current.task = task;
  const homeAnswerSent = homeAnswer !== null && becameTurn(homeAnswer, session);
  useEffect(() => {
    const held = homeAnswerNow.current;
    if (!held) return;
    if (becameTurn(held, session)) return setHomeAnswer(null);
    if (held.back || !held.ended || held.sending || held.reading || settling || isBusyNow(session)) return;
    if (held.id && held.posed === undefined) {
      setHomeAnswer({ ...held, reading: true });
      void (async () => {
        let posed: string | null = null;
        for (let tries = 0; tries < 8 && posed === null; tries++) {
          if (tries > 0) await new Promise((done) => window.setTimeout(done, 400));
          posed = (await api.home(folder).catch(() => null))?.posed_check ?? null;
        }
        const still = homeAnswerNow.current;
        if (still && still.key === held.key) setHomeAnswer({ ...still, reading: false, posed });
      })();
      return;
    }
    const goes = heldAnswerGoes(held, { posed: held.id ? held.posed : undefined, task: task?.text ?? null, taskUnseen: task === null && taskMayBeOpen(session), reply: turns[turns.length - 1]?.tutor ?? "" });
    if (goes === "line") return withdrawHomeAnswer(true);
    const sending = { ...held, sending: true };
    const drawn = props.prefs.maths === "built" ? sentMaths(held.words) : { text: held.words, expr: null };
    const expr = drawn.expr !== null && new TextEncoder().encode(drawn.expr).length <= 400 ? { expr: drawn.expr } : {};
    const source = sourceOf(task, memoryNow.current);
    setHomeAnswer(sending);
    const sent = sendsFrom(goes === "answer" ? "answer" : "line", drawn.text, { ...NO_DRAFT, text: held.words });
    onItsWay.current = sent;
    keepPlace(now.current.place, { sent });
    void sayRef.current(drawn.text, goes === "answer" ? "answer" : undefined, task?.text, sending, goes === "answer" ? { answer: true, ...(source ? { source } : {}), ...expr } : {}, sent).then((shown) => {
      const still = homeAnswerNow.current;
      if (still?.key !== sending.key) return;
      if (shown) return setHomeAnswer(null);
      withdrawn.current = still;
      setHomeAnswer({ ...still, sending: false, back: true });
    });
  }, [homeAnswer, homeAnswerSent, settling, task, session, turns, setHomeAnswer, withdrawHomeAnswer]);
  const taskText_ = task?.text ?? null;
  useEffect(() => {
    props.onTaskChange(tab.key, taskText_ !== null);
  }, [taskText_, phase]);
  const inView = useRef(false);
  const questionInView = (): boolean => {
    const root = surface.current;
    const box = root && task !== null ? taskBox(root, task.text) : null;
    if (!root || !box) return (inView.current = false);
    const foot = root.querySelector<HTMLElement>(".foot");
    const pinned = foot?.querySelector<HTMLElement>(".parked");
    const view = root.getBoundingClientRect();
    const fade = foot?.classList.contains("raised") ? 24 : 0;
    const lineTop = (foot?.getBoundingClientRect().top ?? view.bottom) + (pinned?.offsetHeight ?? 0) - fade;
    if (task !== null && parkedAsk(task.text) === null) return (inView.current = box.bottom >= view.top + PART_SEEN && box.top <= lineTop - PART_SEEN);
    const was = inView.current;
    return (inView.current = was ? box.top >= view.top + 40 && box.bottom <= lineTop + 4 : box.top >= view.top + 56 && box.bottom <= lineTop - 24);
  };
  useEffect(() => {
    const resized = () => inFront.current && setCopy(wantedCopy.current());
    window.addEventListener("resize", resized);
    return () => window.removeEventListener("resize", resized);
  }, []);
  const ownBusy = isBusyNow(session);
  const cards = props.prefs.answer === "card";
  const lastTurn = turns[turns.length - 1];
  const comes = useMemo(
    () => (cards && settling && !ownBusy && lastTurn && !lastTurn.interrupted && hasTask(lastTurn.tutor) && !(task && poses(lastTurn.tutor, task.text)) ? { text: taskText(lastTurn.tutor), at: turns.length - 1 } : null),
    [cards, settling, ownBusy, lastTurn?.tutor, task, turns.length],
  );
  const cardTask: OpenTask | null = cards ? (comes ?? task) : null;
  const cardWas = useRef<{ n: number; text: string | null; early: boolean }>({ n: 0, text: null, early: false });
  if (cardTask && cardTask.text !== cardWas.current.text) {
    const { n, text, early } = cardWas.current;
    cardWas.current = { n: early && text !== null && poses(text, cardTask.text) ? n : n + 1, text: cardTask.text, early: comes !== null };
  }
  const answering = session.live?.said === "answer" && (ownBusy || deciding || (settling && comes === null));
  const cardUp = cardTask !== null && !answering && session.cards.length === 0;
  cardUpNow.current = cardUp;
  const isBusy = ownBusy || deciding || props.elsewhereBusy;
  useEffect(() => {
    if (ownBusy) {
      waiting.current = reached(waiting.current);
      return;
    }
    const free = (box: Box) => !isBusy && (box === "line" || comes === null);
    for (;;) {
      const { waiting: next, box } = nextToGo(waiting.current, free);
      waiting.current = next;
      if (box === null || (box === "card" ? cardRef : lineRef).current?.go()) return;
      waiting.current = reached(waiting.current);
    }
  });
  const page: AnswerPage = phase === "lesson" && task !== null && !ownBusy && session.cards.length === 0 ? (onlyTask ? "folded" : "open") : null;
  const folded = page === "folded";
  now.current.page = page;
  const live = session.live;
  const streaming = ownBusy && live?.status === "writing";
  const moment = `${acted} ${phase} ${props.panel} ${props.active} ${page} ${settling}`;
  wantedCopy.current = () => {
    const settingTask = ownBusy && live !== null && replyOf(live.since)?.querySelector(".prose .task") != null;
    const hidden = cards || task === null || folded || (ownBusy && live !== null && !asksSomething(live)) || (settling && !streaming) || settingTask;
    return hidden || questionInView() ? null : copyOf(task.text);
  };
  useLayoutEffect(() => {
    if (!props.active || (!streaming && decided.current === moment)) return;
    decided.current = moment;
    setCopy(wantedCopy.current());
  });
  const parkable = task === null ? null : copyOf(task.text);
  const copySpent = copy !== null && (parkable === null || (copy !== parkable && Math.min(coverage(copy, parkable), coverage(parkable, copy)) < 0.8));
  const turnsDrawn = turns.length > 0;
  const foldedNow = useRef(folded);
  foldedNow.current = folded;
  const wake = useRef<() => void>(() => {});
  const sizeAway = useRef<() => void>(() => {});
  useEffect(() => {
    const section = nowRef.current;
    if (!section) return;
    let frame = 0;
    let waiting: HTMLElement[] = [];
    let sizing: HTMLElement[] = [];
    let owed: "all" | "away" | null = null;
    let unchecked = false;
    const halt = () => {
      cancelAnimationFrame(frame);
      frame = 0;
      for (const turn of sizing) delete turn.dataset.sizing;
      sizing = [];
      waiting = [];
    };
    const sizeNext = () => {
      for (const turn of sizing) delete turn.dataset.sizing;
      sizing = [];
      frame = 0;
      if (!inFront.current || foldedNow.current) {
        waiting = [];
        owed = owed ?? "away";
        return;
      }
      const until = performance.now() + SIZING_MS;
      while (waiting.length > 0 && (sizing.length === 0 || performance.now() < until)) {
        const turn = waiting.shift()!;
        turn.dataset.sizing = "";
        void turn.offsetHeight;
        sizing.push(turn);
      }
      frame = sizing.length > 0 ? requestAnimationFrame(sizeNext) : 0;
    };
    const sizeAway = () => {
      const view = surface.current?.getBoundingClientRect();
      if (!view) return;
      const turns = Array.from(section.querySelectorAll<HTMLElement>(":scope > article.turn"));
      const boxes = turns.map((turn) => turn.getBoundingClientRect());
      const reading = Math.max(0, boxes.findIndex((box) => box.bottom > view.top));
      waiting = turns
        .map((turn, n) => ({ turn, n, shown: boxes[n].bottom > view.top && boxes[n].top < view.bottom }))
        .filter((each) => !each.shown)
        .sort((a, b) => Math.abs(a.n - reading) - Math.abs(b.n - reading))
        .map((each) => each.turn);
      frame = requestAnimationFrame(sizeNext);
    };
    const measure = () => {
      if (owed === null) return;
      if (foldedNow.current && turnsDrawn) {
        halt();
        section.dataset.measured = "";
        owed = "away";
        return;
      }
      const whole = owed === "all" || !("measured" in section.dataset);
      if (!inFront.current && !whole) return;
      owed = null;
      halt();
      if (!turnsDrawn) return;
      if (!whole) return sizeAway();
      delete section.dataset.measured;
      frame = requestAnimationFrame(() => {
        frame = requestAnimationFrame(() => {
          frame = 0;
          section.dataset.measured = "";
        });
      });
    };
    const at = () => `${section.clientWidth} ${getComputedStyle(section).fontSize} ${document.documentElement.style.cssText}`;
    delete section.dataset.measured;
    let measuredAt = at();
    const check = () => {
      if (!inFront.current) {
        unchecked = true;
        return;
      }
      const now = at();
      if (now === measuredAt) return;
      measuredAt = now;
      owed = owed ?? "away";
      measure();
    };
    wake.current = () => {
      if (foldedNow.current) {
        if (frame !== 0) owed = owed ?? "away";
        return measure();
      }
      if (!inFront.current) return;
      if (unchecked) {
        unchecked = false;
        check();
      }
      measure();
    };
    const sized = new ResizeObserver(check);
    sized.observe(section);
    const styled = new MutationObserver(check);
    styled.observe(document.documentElement, { attributes: true, attributeFilter: ["style", "class"] });
    sizeAway.current = () => {
      owed = owed ?? "away";
      measure();
    };
    owed = "all";
    measure();
    return () => {
      halt();
      sized.disconnect();
      styled.disconnect();
    };
  }, [turnsDrawn]);
  useEffect(() => {
    if (props.active || folded) wake.current();
  }, [props.active, folded]);
  useEffect(() => {
    props.onAnswerPage(tab.key, page);
  }, [page]);
  useEffect(() => {
    if (!props.active) return;
    const frame = requestAnimationFrame(() => measureEnd());
    return () => cancelAnimationFrame(frame);
  }, [folded]);

  const [lifted, setLifted] = useState(false);
  const liftedIn = useRef<{ prose: HTMLElement; task: string; html: string; done: boolean } | null>(null);
  const cardLast = cardTask !== null && cardTask.at >= 0 && cardTask.at === turns.length - 1;
  const cardAsks = lifted || !cardLast || folded;
  const cardShort = cardTask ? inShort(cardTask.text) : null;
  useLayoutEffect(() => {
    const was = liftedIn.current;
    const prose = cardUp && cardTask && cardTask.at >= 0 ? (nowRef.current?.querySelector<HTMLElement>(`:scope > article.turn[data-ms="${turns[cardTask.at].ms}"] > .tutor > .prose`) ?? null) : null;
    if (was && (was.prose !== prose || was.task !== cardTask?.text)) setDown(was.prose);
    if (!prose || !cardTask) {
      liftedIn.current = null;
      return setLifted(false);
    }
    const html = turns[cardTask.at].tutor;
    const same = was !== null && was.prose === prose && was.task === cardTask.text && was.html === html;
    if (same && (!was.done || prose.querySelector("[data-lifted]"))) return;
    const done = liftTask(prose, cardTask.text);
    liftedIn.current = { prose, task: cardTask.text, html, done };
    setLifted(done);
  });

  const rest = restView();
  const holdingStep = stillHeld(heldStep, session.live?.since ?? null, folded);
  useLayoutEffect(() => {
    if (heldStep !== null && !holdingStep) setHeldStep(null);
  }, [heldStep, holdingStep]);
  const restVerb = rest?.start ? (/^↩ ([a-z]+(?: on)?)/.exec(rest.keys)?.[1] ?? "start") : null;
  const restOthers = rest ? (rest.start ? rest.keys.replace(/^↩ [a-z]+(?: on)?\s*/, "") : rest.keys) : "";

  function restView(): Rest | null {
    if (phase !== "rest") return null;
    const course = home ? displayName(home.name) : null;
    const base = { course, line: false, start: null, choices: [], keys: "", skip: null };
    if (!home) return { ...base, next: "Reading this space…", where: null };
    if (home.sitting) {
      const startedAt = new Date(home.sitting.started_ms);
      const clock = (when: Date) => `${String(when.getHours()).padStart(2, "0")}:${String(when.getMinutes()).padStart(2, "0")}`;
      const ends = new Date(home.sitting.started_ms + home.sitting.minutes * 60_000);
      return {
        ...base,
        next: home.sitting.name,
        where: `Started at ${clock(startedAt)}, for ${home.sitting.minutes} minutes, until ${clock(ends)}. Write ? where you are stuck, and S, U or G after each answer for sure, unsure or a guess. Hand it in from the space’s page.`,
      };
    }
    if (home.state === "needs_upgrade") return { ...base, next: "This space needs an upgrade", where: withoutPaths(`${home.message ?? ""} Its page on Home has the upgrade.`.trim()) };
    if (home.state === "no_runtime" || home.state === "unreadable") {
      return { ...base, next: displayName(home.name), where: home.message ? withoutPaths(home.message) : null, choices: [{ label: "Check again", run: () => void refreshHome() }], keys: "" };
    }
    const item = plan?.items.find((each) => each.status === "doing") ?? plan?.items.find((each) => each.status === "todo") ?? null;
    const due = (home.checks_due ?? 0) > 0;
    const skip = due ? () => void start(undefined, true) : null;
    if (item) {
      return {
        ...base,
        next: item.title,
        where: due ? `First: ${firstDue(home) ?? "a question from earlier"}.` : item.note,
        line: true,
        start: () => void start(),
        keys: "↩ start",
        skip,
      };
    }
    return {
      ...base,
      next: "A new session",
      where: "Say what it is about. The tutor takes it as the goal, or drop files on this window.",
      line: true,
      keys: "↩ start",
      skip,
    };
  }

  const restSend = (sending: Sending) => {
    if (sending.text.trim() !== "" || rest?.start) onSend(sending);
  };

  const putAway = useCallback(() => setRaised(false), [setRaised]);
  const toCard = useCallback(() => {
    setSide("answer");
    cardRef.current?.focus();
  }, [setSide]);
  const toChat = useCallback(() => {
    setSide("chat");
    lineRef.current?.focus();
  }, [setSide]);
  const backToTask = () => {
    setSide("answer");
    spot.follow();
    act();
    requestAnimationFrame(() => cardRef.current?.focus());
  };
  const onFootFocus = (event: React.FocusEvent) => {
    const line = (event.target as HTMLElement).closest(".line.lesson");
    if (line && cardUpNow.current) setSide(line.classList.contains("for-answer") ? "answer" : "chat");
  };
  const takeLate = useCallback((saved: string[]) => front()?.add(saved), []);
  const cardNumber = cardWas.current.n;
  const leaveWords = useCallback((draft: Draft) => (left.current = { draft, card: cardNumber }), [cardNumber]);
  const cardKey = cardTask ? cardNumber : 0;
  const paused = props.covered || !props.active || session.cards.length > 0;
  useLayoutEffect(() => {
    if (cardUp && !lineRef.current?.holds()) setSide("answer");
  }, [cardUp, cardKey, setSide]);
  const designWas = useRef(cards);
  const apart = useRef<{ both: Draft; answer: Draft; chat: Draft } | null>(null);
  useLayoutEffect(() => {
    if (designWas.current === cards) return;
    designWas.current = cards;
    const line = lineRef.current;
    const card = cardRef.current;
    if (phase !== "lesson" || !line) return;
    const there = line.draft();
    const at = document.activeElement;
    const take = !paused && (at === null || at === document.body || at.closest(".line.lesson") !== null);
    if (!cards) {
      const answer = left.current?.draft;
      left.current = null;
      if (!answer) return;
      line.put(together(answer, there), take);
      apart.current = { both: line.draft(), answer, chat: there };
      return keepPlace(place, { answer: NO_DRAFT });
    }
    const was = apart.current;
    apart.current = null;
    if (!holdsWords(there)) return;
    if (card && was && sameDraft(was.both, there)) {
      line.put(was.chat, false);
      card.put(was.answer, take);
    } else if (card && there.quote === null) {
      line.put(NO_DRAFT, false);
      card.put(together(card.draft(), there), take);
    } else line.put({ ...there, confidence: null }, false);
  }, [cards]);
  useLayoutEffect(() => {
    const gone = left.current;
    const card = cardRef.current;
    if (!gone || !card || gone.card !== cardKey) return;
    left.current = null;
    if (!sameDraft(card.draft(), gone.draft)) card.put(together(gone.draft, card.draft()), false);
  });
  useLayoutEffect(() => {
    const sent = comingBack.current;
    const line = lineRef.current;
    if (!sent || phase === "loading") return;
    const card = cards && sent.draft.quote === null && (sent.role === "answer" || sent.role === "line") ? cardRef.current : null;
    const to = card ?? line;
    if (!to) return;
    comingBack.current = null;
    const other = card ? line : cardRef.current;
    const writing = document.activeElement?.closest(".line.lesson") ?? null;
    const writingElsewhere = other?.holds() === true && writing !== null && writing.classList.contains("for-answer") !== (card !== null);
    const take = !paused && !writingElsewhere;
    if (card && take) setSide("answer");
    to.put(together(card || !cards || sent.role === "chat" ? sent.draft : { ...sent.draft, confidence: null }, to.draft()), take);
    settleSent(sent);
  });
  useEffect(() => {
    if (phase !== "lesson" || settling || ownBusy || deciding || !lineRef.current) return;
    const words = left.current?.draft ?? (cardTask === null ? placeOf(place).answer : null);
    left.current = null;
    if (words === null || !holdsWords(words)) return;
    lineRef.current.put(together(lineRef.current.draft(), cards ? { ...words, confidence: null } : words), !paused && !cardUp);
    keepPlace(place, { answer: cardRef.current?.draft() ?? NO_DRAFT });
  }, [phase, settling, ownBusy, deciding, cardKey, place]);

  useEffect(() => {
    if (!props.active || phase !== "lesson") return;
    const onKey = (event: KeyboardEvent) => {
      if (event.defaultPrevented) return;
      const { props: current, session: shown } = now.current;
      if (current.covered || shown.cards.length > 0) return;
      const target = event.target instanceof HTMLElement ? event.target : null;
      if (target?.closest("input, textarea, select, [contenteditable], .layer, .card")) return;
      if (actionOf(event, current.prefs.keys)) return;
      const command = event.metaKey || event.ctrlKey;
      const paste = command && !event.altKey && !event.shiftKey && event.key.toLowerCase() === "v";
      const composing = !command && (event.isComposing || event.keyCode === 229 || event.key === "Process" || event.key === "Dead");
      const erase = !command && (event.key === "Backspace" || event.key === "Delete") && front()?.holds() === true;
      const enter = !command && event.key === "Enter" && !event.altKey && !event.shiftKey && !target?.closest("button, a, summary, [role='button'], [role='option']");
      const char = !command && !composing && event.key.length === 1 && event.key !== " ";
      if (!paste && !composing && !erase && !enter && !char) return;
      const selection = window.getSelection();
      const range = selection && !selection.isCollapsed && selection.rangeCount > 0 && box.current?.contains(selection.anchorNode) ? selection.getRangeAt(0) : null;
      const selected = range && !paste && !erase ? quotable(selectedWords(range)) : "";
      if (selected !== "") setSide("chat");
      raise();
      const to = selected !== "" ? lineRef.current : front();
      if (paste || erase) return to?.focus();
      if (composing) return to?.write("", selected);
      event.preventDefault();
      to?.write(char ? event.key : "", selected);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [props.active, phase, raise]);

  const onDismiss = useCallback((text: string) => dispatch({ type: "dismiss", text }), []);
  const again = useRef({ turns, sittingStart, sittingTitle });
  again.current = { turns, sittingStart, sittingTitle };
  const startAgain = useCallback(
    async (text: string, atUsualEffort: boolean) => {
      dispatch({ type: "dismiss", text });
      const { turns: shownTurns, sittingStart: from, sittingTitle: title } = again.current;
      const first = shownTurns[from]?.learner ?? "";
      if (atUsualEffort) {
        try {
          const choice = await api.models();
          if (choice.pick) await api.setPick(choice.pick.model, null);
        } catch (problem) {
          note(String(problem));
          return;
        }
      }
      if (first.trim() === "") return;
      void begin(false, first, "opening", title, (core) => core.sendNewLesson(first));
    },
    [api, note],
  );
  const onDecide = useCallback(
    (id: string, decision: Decision) => {
      void api.decide(id, decision).then(
        () => dispatch({ type: "event", event: { type: "withdrawn", id } }),
        (problem) => note(String(problem)),
      );
    },
    [api, note],
  );
  const onAnswer = useCallback(
    (id: string, answers: Answer[]) => {
      dispatch({ type: "picked", shown: pickedWords(answers), now: Date.now() });
      void api.answer(id, answers).then(
        () => dispatch({ type: "event", event: { type: "withdrawn", id } }),
        (problem) => note(String(problem)),
      );
    },
    [api, note],
  );
  const nameSession = (name: string) => {
    setSittingTitle(name);
    props.onTitle(props.tab.key, name);
    const id = now.current.props.tab.session;
    if (id) void api.renameSession(folder, id, name).catch(() => {});
  };
  const ownGoal = async (): Promise<{ goal: string | null; opening: string; title: string | null } | null> => {
    const id = now.current.props.tab.session;
    if (!id) return null;
    const info = (await api.lessons(folder).catch(() => [])).find((each) => each.session === id);
    return info ? { goal: info.goal ?? null, opening: info.opening, title: info.title } : null;
  };
  const nameByOwnGoal = async () => {
    const own = await ownGoal();
    const name = own ? goalName(own.goal, typedAtStart.current) : null;
    if (!provisionalTitle.current || !name || name === sittingTitle) return;
    provisionalTitle.current = false;
    nameSession(name);
  };

  const renamedOnce = useRef(false);
  useEffect(() => {
    if (renamedOnce.current || !props.tab.session) return;
    renamedOnce.current = true;
    void ownGoal().then((own) => {
      if (!own || !namedByItsWords(own)) return;
      const name = goalName(own.goal, own.opening);
      if (name && name !== own.title) nameSession(name);
    });
  }, [props.tab.session]);

  const paperList = (home?.papers ?? []).map((paper) => paper.path).join("\0");
  const paperPaths = useMemo(() => new Set(paperList === "" ? [] : paperList.split("\0")), [paperList]);
  const isPaper = useCallback((path: string) => paperPaths.has(path) || /(^|\/)papers?\//i.test(path), [paperPaths]);
  const memoryNow = useRef(memoryKept);
  const keepMemory = (next: Memory | null) => {
    memoryNow.current = next;
    setMemoryKept(next);
    keepPlace(now.current.place, { memory: next });
    flushPlaces();
  };
  useEffect(() => {
    if (phase === "lesson" && !ownBusy && !settling && keptThrough(memoryKept, taskText_) !== memoryKept) keepMemory(null);
  }, [phase, ownBusy, settling, memoryKept, taskText_]);
  const looked = useRef(() => {});
  looked.current = () => {
    const open = now.current.task;
    if (!open) return;
    const kept = memoryNow.current;
    const next = lookedAt(open, kept);
    if (next !== kept) keepMemory(next);
  };
  useEffect(() => onLooked(folder, () => looked.current()), [folder]);
  const memoryOn = fromMemory(task, memoryKept);
  const memory = task === null ? null : { on: memoryOn, practice: task.check === true && !memoryOn, turn: (on: boolean) => keepMemory(turnMemory(task, memoryNow.current, on)) };
  const linksBeside = linksOpenBeside(session, memoryOn);
  const docBeside = phase === "lesson" && docs.shown !== null && !isPaper(docs.shown) && !(isVisual(docs.shown) && (turns[openAt]?.tutor ?? "").includes(sourceAt(docs.shown) ?? docs.shown));
  const checkHoldsDoc = memoryOn && docBeside;
  const looking = docBeside && !memoryOn && props.panel && props.active;
  useEffect(() => {
    if (looking) tellLooked(folder);
  }, [looking, taskText_, folder]);
  const checkHolds = useRef(checkHoldsDoc);
  checkHolds.current = checkHoldsDoc;
  const checkCovers = checkHoldsDoc && props.panel;
  const coveredNow = useRef(checkCovers);
  coveredNow.current = checkCovers;
  const docsDrawn = useRef(docs);
  docsDrawn.current = checkCovers && !docs.lessonFront ? { ...docs, expanded: false } : docs;
  const fillsNow = docsDrawn.current.expanded;
  useEffect(() => props.onDocsChange(), [fillsNow, checkCovers]);

  const onSource = useCallback(
    (source: SourceRef) => {
      if (isVisual(source.path)) {
        const others = docsNow.current.open.filter((doc) => !isVisual(doc.path));
        setDocs(withOpened({ ...docsNow.current, open: others }, source.path, null));
        return now.current.props.onShowPanel();
      }
      void api.source(source.path, folder).then(
        () => {
          setDocs(withOpened(docsNow.current, source.path, source.page));
          setCited(source.find ? { path: source.path, text: source.find } : null);
          setGoTo((n) => n + 1);
          now.current.props.onShowPanel();
        },
        (problem) => note(String(problem)),
      );
    },
    [api, folder, note, setDocs],
  );
  const stopReply = useCallback(() => {
    withdrawHomeAnswer();
    interrupt();
  }, [interrupt, withdrawHomeAnswer]);
  const firstMs = turns[0]?.ms;
  const recordBefore = useMemo(() => {
    if (!recordPage || recordPage.id !== tab.session) return [];
    const kept = firstMs === undefined ? recordPage.turns : recordPage.turns.filter((turn) => turn.ms < firstMs);
    return kept.length > 0 ? rebuild(kept, knownMarks, recordPage.id, recordPage.start) : [];
  }, [recordPage, knownMarks, firstMs, tab.session]);
  const recordTurns = useMemo(() => (recordBefore.length > 0 ? [...recordBefore, ...turns.slice(sittingStart)] : turns.slice(sittingStart)), [recordBefore, turns, sittingStart]);
  const shownFrom = Math.max(sittingStart, turns.length - DRAWN_AT_MOST);
  const drawFrom = shownFrom;
  const sittingTurns = phase === "lesson" ? turns.slice(drawFrom) : [];
  const firstIndex = unloaded;
  const recorded = useMemo(() => {
    const before = [0];
    for (const turn of turns) before.push(before[before.length - 1] + (turn.lost ? 0 : 1));
    return before;
  }, [turns]);
  const placeOfTurn = (at: number) => `${folder}\u0000${tab.session ?? ""}\u0000${firstIndex + recorded[at]}`;
  const placeOfTask = (at: number) => (at >= 0 ? placeOfTurn(at) : undefined);
  const olderIfNear = useRef<() => void>(() => {});
  olderIfNear.current = () => {
    const held = loaded.current;
    const el = surface.current;
    if (held.asking || unloaded === 0 || !held.id || held.id !== tab.session || phase !== "lesson" || folded || !inFront.current) return;
    if (turns.length >= DRAWN_AT_MOST || !el || el.clientHeight === 0 || el.scrollTop > el.clientHeight * 2) return;
    const first = held.turns[0]?.ms;
    if (first === undefined) return;
    held.asking = true;
    const id = held.id;
    void api.lessonPage(folder, id, first, OLDER_PAGE).then(
      (page) => {
        if (loaded.current !== held || page.turns.length === 0) {
          held.asking = false;
          return;
        }
        void warmReplies(page.turns).then(() => {
          if (loaded.current !== held) {
            held.asking = false;
            return;
          }
          const start = startOf(page);
          held.turns = [...page.turns, ...held.turns];
          held.start = start;
          const older = rebuild(page.turns, held.marks, id, start);
          startTransition(() => {
            dispatch({ type: "older", turns: older });
            setUnloaded(page.from);
          });
        });
      },
      () => {
        held.asking = false;
      },
    );
  };
  useEffect(() => {
    if (phase !== "lesson" || !props.active || unloaded === 0) return;
    const frame = requestAnimationFrame(() => olderIfNear.current());
    return () => cancelAnimationFrame(frame);
  }, [phase, props.active, unloaded, folded, turns.length]);
  const olderDrawn = useRef(0);
  useLayoutEffect(() => {
    loaded.current.asking = false;
  }, [unloaded]);
  useEffect(() => {
    if (unloaded === olderDrawn.current) return;
    const grew = olderDrawn.current !== 0 && unloaded < olderDrawn.current;
    olderDrawn.current = unloaded;
    if (grew) sizeAway.current();
  }, [unloaded]);
  useEffect(() => {
    const held = loaded.current;
    const first = held.turns[0]?.ms;
    if (!props.panel || unloaded === 0 || !held.id || first === undefined || recordPage?.id === held.id) return;
    const id = held.id;
    let gone = false;
    void api.lessonPage(folder, id, first, DRAWN_AT_MOST * 3).then(
      (page) => {
        if (!gone && loaded.current === held) startTransition(() => setRecordPage({ id, turns: page.turns, start: startOf(page) }));
      },
      () => {},
    );
    return () => {
      gone = true;
    };
  }, [props.panel, unloaded, recordPage?.id]);
  const stopKey = keyName(props.prefs.keys["stop-reply"]) || "esc";
  const keys = props.prefs.keys;
  const keyFor = useCallback((action: KeyAction) => keyName(keys[action]), [keys]);
  const takenKey = useCallback((event: KeyboardEvent) => actionOf(event, keys) !== null, [keys]);
  const moreRows = useMemo<LineRow[]>(
    () => [{ id: "model", label: "Model", icon: "model", detail: picker.name ?? undefined, leads: true, group: "session", run: () => pickerRef.current.toggle() }],
    [picker.name],
  );
  const closePicker = useCallback(() => {
    if (pickerRef.current.open) pickerRef.current.toggle();
  }, []);
  const lineProps = { keyFor, takenKey, shown: props.active, onSend, onLate: takeLate, onNote: note, onAttach, onPasteImage, onPick, onWrite: wrote, onEdit: beganOrCleared, onPutAway: putAway, onLeftEmpty: putAway };
  const lookKey = keyName(props.prefs.keys["look-back"]);
  const turnLine =
    page === null ? null : (
      <button type="button" className="plain page-turn at-head" data-drive="look-back" aria-expanded={!folded} onMouseDown={(event) => event.preventDefault()} onClick={() => turnPage()}>
        {lookKey && <span className="keys">{lookKey}</span>} {folded ? "Show the lesson" : "Hide the lesson"}
      </button>
    );

  return (
    <div
      ref={box}
      className={`session${props.active ? " in-front" : ""}${props.panel ? " with-panel" : ""}${props.panel && fillsNow ? " expanded" : ""}${props.panel && fillsNow && docs.lessonFront ? " lesson-front" : ""}`}
      style={props.panel ? ({ "--side-w": `${props.panelWidth}px` } as React.CSSProperties) : undefined}
      data-phase={phase}
      data-busy={ownBusy ? "yes" : "no"}
      data-tab={tab.key}
      role="tabpanel"
      aria-labelledby={tabId(tab.key)}
      aria-hidden={props.active ? undefined : true}
      onCopy={onCopyMaths}
    >
      <main className={scrolled ? "surface scrolled" : "surface"} ref={surface} onScroll={onScroll}>
        <div className="column">
          <section className={`now ${phase}${page !== null ? " turnable" : ""}${folded ? " folded" : ""}`} ref={nowRef}>
            {phase === "loading" ? null : rest ? (
              <>
                <header className="head">
                  {rest.start ? (
                    <button className="next" data-drive="start-session" onClick={rest.start}>
                      <Line text={rest.next} />
                    </button>
                  ) : (
                    <h1 className="next">
                      <Line text={rest.next} />
                    </h1>
                  )}
                  {rest.where && (
                    <p className="where">
                      <Line text={rest.where} />
                    </p>
                  )}
                </header>
                {rest.line && home && (
                  <Composer
                    key={`rest-${place}`}
                    ref={lineRef}
                    role="rest"
                    placeKey={place}
                    initial={placeOf(place).line}
                    placeholder={rest.start ? "↩ to start, or say what to work on" : undefined}
                    end={restVerb ? { keys: "↩", what: restVerb } : null}
                    toolBeside={picker.list}
                    more={moreRows}
                    moreHeld={picker.open}
                    onMenuClosed={closePicker}
                    onMenuOpened={lookForCamera}
                    onTakePhoto={camera ? onTakePhoto : undefined}
                    keyFor={keyFor}
                    takenKey={takenKey}
                    shown={props.active}
                    active
                    busy={false}
                    paused={paused}
                    taskOpen={false}
                    onSend={restSend}
                    onNote={note}
                    onAttach={onAttach}
                    onPasteImage={onPasteImage}
                    onPick={onPick}
                  />
                )}
                {rest.choices.length > 0 && <Choices choices={rest.choices} focus={props.active && !props.covered} />}
                {(error || notes.length > 0) && (
                  <div className="notices">
                    {error && <p className="record note">{withoutPaths(error)}</p>}
                    {notes.map((text) => (
                      <p key={text} className="record note">
                        {text}
                      </p>
                    ))}
                  </div>
                )}
                {(restOthers || rest.skip) && (
                  <p className="keys">
                    {restOthers}
                    {rest.skip && (
                      <>
                        {restOthers ? "   " : ""}
                        <button className="plain skip" onClick={rest.skip}>
                          start without the questions from earlier
                        </button>
                      </>
                    )}
                  </p>
                )}
              </>
            ) : (
              <>
                <header className="head bare">
                  <h1 className="visually-hidden">
                    <Line text={sittingTitle} />
                  </h1>
                  {turnLine}
                </header>
                {(shownFrom > 0 || (unloaded > 0 && turns.length >= DRAWN_AT_MOST)) && <p className="record quiet earlier-note">Earlier turns of this session are kept, and not drawn here.</p>}
                {folded && task && !cards && (
                  <div className="answer-task" data-role="answer-task" onClick={(event) => !(event.target as HTMLElement).closest("a, button") && !selecting() && front()?.focus()}>
                    <Rich text={askOf(task.text)} final linksOpen={linksBeside} opensNow={isPaper} onSource={onSource} onNote={note} place={placeOfTask(openAt)} />
                  </div>
                )}
                {withHeld(sittingTurns, homeAnswer && props.prefs.maths === "built" ? { ...homeAnswer, words: sentMaths(homeAnswer.words).text } : homeAnswer, session).map((turn, at, drawn) => {
                  const index = drawFrom + at;
                  const live = index === turns.length - 1 && session.live !== null;
                  const before = index > 0 ? turns[index - 1] : null;
                  return (
                    <Turn
                      key={turnKey(turn, firstIndex + index)}
                      turn={holdingStep && turn.step && turn.ms === heldStep ? { ...turn, step: undefined } : turn}
                      first={index === shownFrom}
                      last={at === drawn.length - 1}
                      open={index === openAt}
                      linksOpen={linksBeside || task === null}
                      opensNow={isPaper}
                      writing={live && session.live!.status !== "idle"}
                      divider={at > 0 && (turn.said === "opening" || opening(turn.learner) !== null)}
                      task={index === openAt ? task?.text : undefined}
                      showQuestion={!before || !(before.posed === turn.question || hasTask(before.tutor) || (turn.question !== undefined && poses(before.tutor, turn.question)))}
                      onSource={onSource}
                      onNote={note}
                      onMark={openMark}
                      onStrike={strike}
                      waiting={homeAnswer !== null && !homeAnswerSent && turn.held === homeAnswer.key}
                      place={placeOfTurn(index)}
                    />
                  );
                })}
                {otherCheck !== null && !isBusyNow(session) && (
                  <p className="record quiet other-check" data-role="other-check">
                    Your answer from Home was not sent: this may not be the check Home asked. It is on the line, to send for this one or to change.
                  </p>
                )}
                <p className="visually-hidden" role="status" aria-live="polite" data-role="mark-said">
                  {markSaid}
                </p>
                {error && <p className="record note">{withoutPaths(error)}</p>}
                <Notices notices={session.notices} onDismiss={onDismiss} onStartAgain={startAgain} onSignIn={props.onSignIn} onPickModel={() => pickerRef.current.toggle()} />
                <Cards cards={session.cards} onDecide={onDecide} onAnswer={onAnswer} />
                {(
                  <div className={`foot${raised ? " raised" : ""}${session.cards.length > 0 ? " asking" : ""}${cardUp ? " has-card" : ""}`} data-side={cardUp ? side : undefined} onFocusCapture={onFootFocus}>
                    {session.live && session.cards.length === 0 && <Working live={session.live} />}
                    {session.answersOnly && !isBusyNow(session) && <AnswersOnly />}
                    {copy !== null && (
                      <button className={`parked${copySpent ? " spent" : ""}`} data-drive="open-task" onMouseDown={(event) => event.preventDefault()} onClick={() => front()?.focus()}>
                        <Line text={copy} />
                      </button>
                    )}
                    {cardTask && (
                      <AnswerCard
                        task={askOf(cardTask.text)}
                        short={cardShort}
                        asks={cardAsks}
                        hidden={!cardUp}
                        linksOpen={linksBeside}
                        opensNow={isPaper}
                        onSource={onSource}
                        onNote={note}
                        onAsk={toCard}
                        place={placeOfTask(cardTask.at)}
                      >
                        <Composer
                          key={`answer-${tab.key}-${cardWas.current.n}`}
                          ref={cardRef}
                          role="answer"
                          placeKey={place}
                          initial={cardNumber === 1 ? placeOf(place).answer : NO_DRAFT}
                          active={(atEnd || raised) && cardUp && side === "answer"}
                          busy={isBusy || comes !== null}
                          paused={paused || !cardUp}
                          taskOpen
                          memory={comes === null ? memory : null}
                          source={sourceOf(task, memoryKept)}
                          label={answerLabel(cardTask.text) ?? "Your answer"}
                          maths={props.prefs.maths}
                          taskMaths={taskMaths}
                          onHelp={askHelp}
                          onAcross={toChat}
                          onGone={leaveWords}
                          onQueue={cardWaits}
                          onTakePhoto={camera ? onTakePhoto : undefined}
                          {...lineProps}
                        />
                      </AnswerCard>
                    )}
                    <Composer
                      key={`line-${tab.key}`}
                      ref={lineRef}
                      role={cards ? "chat" : "line"}
                      placeKey={place}
                      initial={placeOf(place).line}
                      active={(atEnd || raised) && (!cardUp || side === "chat")}
                      busy={isBusy}
                      paused={paused}
                      taskOpen={task !== null && session.cards.length === 0}
                      besideTask={task !== null}
                      memory={cards || session.cards.length > 0 ? null : memory}
                      source={sourceOf(task, memoryKept)}
                      label={cards ? null : label}
                      placeholder={cardUp ? "Ask or say anything" : undefined}
                      maths={props.prefs.maths}
                      taskMaths={cards ? NO_MATHS : taskMaths}
                      stopKey={stopKey}
                      toolBeside={picker.list}
                      more={moreRows}
                      moreHeld={picker.open}
                      onMenuClosed={closePicker}
                      onMenuOpened={lookForCamera}
                      onTakePhoto={camera ? onTakePhoto : undefined}
                      onHelp={cardUp ? undefined : askHelp}
                      onStop={ownBusy ? stopReply : undefined}
                      stopWords={session.cards.length > 0 ? "stop the tutor" : "stop the reply"}
                      cardWaits={session.cards.length > 0}
                      onAcross={cardUp ? toCard : undefined}
                      onQueue={lineWaits}
                      {...lineProps}
                    />
                  </div>
                )}
                {cardUp && !atEnd && !cardSeen && !raised && (
                  <p className="to-task">
                    <button type="button" data-drive="to-task" onMouseDown={(event) => event.preventDefault()} onClick={backToTask}>
                      Back to the task
                    </button>
                  </p>
                )}
              </>
            )}
          </section>
        </div>
      </main>
      {props.panel && (
        <SidePanel
          plan={
            <PlanPanel plan={plan} changed={changed}>
              <SessionRecord turns={recordTurns} asked={askedMark} onDispute={dispute} onStrike={strike} />
            </PlanPanel>
          }
          docs={docs}
          folder={folder}
          goTo={goTo}
          find={cited}
          width={props.panelWidth}
          expanded={fillsNow}
          onDocs={setDocs}
          onWidth={props.onPanelWidth}
          onExpand={(expanded) => {
            setDocs({ ...docsNow.current, expanded, lessonFront: false });
            window.setTimeout(() => (expanded ? docView.current?.focus() : front()?.focus()), 80);
          }}
          onNote={note}
          handle={(found) => (docView.current = found)}
          picking={picking && props.active}
          onPicking={setPicking}
          memory={checkCovers ? memory : null}
          id={props.active ? "plan-panel" : undefined}
        />
      )}
    </div>
  );
});
