import { forwardRef, useCallback, useEffect, useImperativeHandle, useLayoutEffect, useMemo, useReducer, useRef, useState } from "react";

import { DRAWN_AT_MOST, FIRST_PAGE, takeTurns } from "../ahead";
import type { Docs } from "../docs";
import { keptAmong, markedSince, marksSoFar, NO_DRAFT, type Draft, type Sent } from "../draft";
import { answerLabel } from "../formats";
import { onStruck, tellStruck } from "../itemMarks";
import { busy as isReplying, CHECKS_WORDS, disputeWords, emptySession, joinDiffs, opening, openingWords, pickedWords, reduce, STUCK, unanswered, withMark, type LessonTurn, type Live, type Said, type SessionState } from "../lesson";
import { openTaskOf, taskText, type OpenTask } from "../openTask";
import { actionOf, keepChange, keepPlace, keyName, movePlace, placeKey, placeOf, type KeyAction, type Prefs } from "../prefs";
import { AT_FOOT, fromFootOf, readingSpot } from "../reading";
import { coverage, hasTask, liftMath, poses } from "../render";
import { onCopyMaths, quotable, selectedWords, selecting } from "../selection";
import { setupReady } from "../setup";
import { useLatest, useMoved, useStable } from "../stable";
import { askInShort, askOf, parkedAsk } from "../taskLine";
import { liftTask, setDown, taskBox } from "../taskRule";
import type { AgentEvent, Core, Home, Mark, Plan, Setup, Signals, Struck } from "../types";
import { visualNews, type News } from "../visual/store";
import { displayName, firstWords, markWords, passDaySpoken, passWords, planDiff, withoutPaths, type PlanDiff } from "../words";
import { pageClock, wordsBatch } from "../wordsBatch";
import { tabId } from "../pages/Tabs";
import { AnswerCard } from "./AnswerCard";
import { Composer, type Sending } from "./Composer";
import { Cards, markArrived, Notices, Turn, Working } from "./Conversation";
import type { LineRow } from "./LineMenu";
import { useModelPicker } from "./ModelPicker";
import { PlanPanel } from "./PlanPanel";
import { SessionRecord } from "./Record";
import { Rest, restingOn, upNext } from "./Rest";
import { Line, Rich } from "./Rich";
import { SidePanel } from "./SidePanel";
import { useAttaching } from "./useAttaching";
import { useBeside } from "./useBeside";
import { useBoxes } from "./useBoxes";
import { useKeptTurns } from "./useKeptTurns";
import { useTurnSizes } from "./useTurnSizes";

export type Pending = { kind: "start" } | { kind: "checks" } | { kind: "paper"; shown: string; sent: string };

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
  checks: () => Promise<boolean>;
  answerPage: () => AnswerPage;
  docs: () => Docs;
  docCovered: () => boolean;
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
  onSignIn: () => void;
  onTaskChange: (key: string, open: boolean) => void;
  onAnswerPage: (key: string, page: AnswerPage) => void;
  onStarted: (key: string) => void;
};

type Beginning = { resume: boolean; shown: string; said?: Said; title: string; sent?: Sent; send?: () => Promise<void> };
type Saying = { said?: Said; question?: string; signals?: Signals; sent?: Sent };

const CARD_SEEN = 64;
const PART_SEEN = 96;
const MARKS_WAIT_MS = 2000;
const NO_MATHS: string[] = [];

const turnsOf = ({ earlier, live }: SessionState): LessonTurn[] => (live ? [...earlier, live] : earlier);

const inShort = (task: string) => parkedAsk(task) ?? firstWords(askInShort(task));
const copyOf = (task: string) => (askOf(task) !== task.trim() || /^(?:\*\*|#)/.test(task.trim()) ? inShort(task) : parkedAsk(task));

function asksSomething(live: Live): boolean {
  if (live.said === "help") return true;
  return live.said !== "answer" && (Boolean(live.signals?.dispute) || live.learner.startsWith("> ") || /\?\s*$/.test(live.learner));
}

const keepKeys = (event: React.MouseEvent) => event.preventDefault();

export const Session = forwardRef<HTMLDivElement, Props>(function Session(props, outer) {
  const { tab, api, active, panel, prefs } = props;
  const { folder } = tab;
  const place = placeKey(folder, tab.session, tab.key);
  useMoved(place, movePlace);

  const [phase, setPhase] = useState<"loading" | "rest" | "lesson">("loading");
  const [home, setHome] = useState<Home | null>(null);
  const [plan, setPlan] = useState<Plan | null>(null);
  const [session, dispatch] = useReducer(reduce, emptySession);
  const [title, setTitle] = useState(tab.title);
  const [notes, setNotes] = useState<string[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [changed, setChanged] = useState<PlanDiff | null>(null);
  const [markSaid, setMarkSaid] = useState("");
  const [askedMark, setAskedMark] = useState<string | null>(null);
  const [settling, setSettling] = useState(false);
  const [deciding, setDeciding] = useState(false);
  const [onlyTask, setOnlyTask] = useState(false);
  const [raised, drawRaised] = useState(false);
  const [atEnd, drawAtEnd] = useState(true);
  const [cardSeen, setCardSeen] = useState(true);
  const [scrolled, setScrolled] = useState(false);
  const [painted, setPainted] = useState(false);
  const [acted, setActed] = useState(0);
  const act = () => setActed((n) => n + 1);

  const box = useRef<HTMLDivElement>(null);
  const view = useRef<HTMLElement>(null);
  const section = useRef<HTMLElement>(null);
  useImperativeHandle(outer, () => box.current!);
  const [spot] = useState(() => readingSpot(() => view.current, () => section.current));

  const { live } = session;
  const inLesson = phase === "lesson";
  const replying = isReplying(session);
  const streaming = replying && live?.status === "writing";
  const asking = session.cards.length > 0;
  const settled = inLesson && !settling && !replying && !deciding;
  const turns = useMemo(() => turnsOf(session), [session]);
  const last = turns.at(-1);
  const task = useMemo(() => openTaskOf(session, turns), [session, turns]);
  const asked = task?.text ?? null;
  const taskMaths = useMemo(() => (asked === null ? NO_MATHS : liftMath(asked).math.map((each) => each.tex)), [asked]);
  const label = useMemo(() => (asked === null ? null : answerLabel(asked)), [asked]);

  const cards = prefs.answer === "card";
  const early = useMemo<OpenTask | null>(() => {
    if (!cards || !settling || replying || !last || last.interrupted || !hasTask(last.tutor)) return null;
    return task && poses(last.tutor, task.text) ? null : { text: taskText(last.tutor), at: turns.length - 1, check: false, known: false };
  }, [cards, settling, replying, last?.tutor, task, turns.length]);
  const cardTask = cards ? (early ?? task) : null;
  const cardWas = useRef<{ n: number; text: string | null; early: boolean }>({ n: 0, text: null, early: false });
  if (cardTask && cardTask.text !== cardWas.current.text) {
    const { n, text, early: wasEarly } = cardWas.current;
    const same = wasEarly && text !== null && poses(text, cardTask.text);
    cardWas.current = { n: same ? n : n + 1, text: cardTask.text, early: early !== null };
  }
  const cardNumber = cardTask ? cardWas.current.n : 0;
  const answering = live?.said === "answer" && (replying || deciding || (settling && early === null));
  const cardUp = cardTask !== null && !answering && !asking;
  const busy = replying || deciding || props.elsewhereBusy;
  const paused = props.covered || !active || asking;

  const page: AnswerPage = inLesson && task !== null && !replying && !asking ? (onlyTask ? "folded" : "open") : null;
  const folded = page === "folded";
  const now = useLatest({ phase, session, plan, place, id: tab.session, raised, atEnd });

  const note = useStable((said: string) => {
    const text = withoutPaths(said.replace(/^Error: /, ""));
    if (inLesson) dispatch({ type: "note", notice: { kind: "turn", text } });
    else setNotes((old) => [...old.filter((each) => each !== text), text].slice(-3));
  });
  const toWords = useStable(() => boxes.front()?.focus());

  const onItsWay = useRef<Sent | null>(null);
  const settleSent = (sent: Sent) => {
    if (onItsWay.current?.ms === sent.ms) onItsWay.current = null;
    if (placeOf(now.current.place).sent?.ms === sent.ms) keepPlace(now.current.place, { sent: null });
  };
  const boxes = useBoxes({
    cards,
    cardNumber,
    cardUp,
    place,
    loading: phase === "loading",
    inLesson,
    settled,
    replying,
    paused,
    free: (which) => !busy && (which === "line" || early === null),
    onGivenBack: settleSent,
  });
  const beside = useBeside({
    api,
    folder,
    session: tab.session,
    tab: tab.key,
    place,
    active,
    panel,
    papers: home?.papers ?? [],
    state: session,
    task,
    reply: turns[task?.at ?? -1]?.tutor ?? "",
    inLesson,
    settled,
    box,
    toWords,
    onNote: note,
    onShowPanel: props.onShowPanel,
    onDocsChange: props.onDocsChange,
  });
  const kept = useKeptTurns({ api, folder, session: tab.session, turns, view, reads: inLesson && active && !folded, panel, dispatch });
  const attaching = useAttaching({
    api,
    folder,
    active,
    boxInFront: boxes.boxInFront,
    toWorking: () => boxes.onCard() || (!cards && task !== null),
    onNote: note,
  });
  const picker = useModelPicker({ api, at: { folder, session: tab.session, live: props.live }, onClose: toWords });
  const togglePicker = useStable(() => picker.toggle());
  useTurnSizes(view, section, { inLesson, active, folded, drawn: turns.length > 0, unloaded: kept.unloaded });

  const refreshHome = async (): Promise<Home | null> => {
    try {
      const fresh = await api.home(folder);
      setHome(fresh);
      return fresh;
    } catch (problem) {
      setError(String(problem));
      return null;
    }
  };
  const refreshPlan = async (): Promise<Plan | null> => {
    const fresh = await api.plan(folder).catch(() => null);
    if (fresh) setPlan(fresh);
    return fresh;
  };

  const nameTab = (name: string) => {
    setTitle(name);
    props.onTitle(tab.key, name);
  };

  const setRaised = (up: boolean) => {
    if (now.current.raised !== up) act();
    now.current.raised = up;
    drawRaised(up);
  };
  const raise = () => {
    if (!inLesson || now.current.atEnd || now.current.raised) return;
    const foot = section.current?.querySelector(".foot")?.getBoundingClientRect();
    const seen = view.current?.getBoundingClientRect();
    if (!cardUp || !foot || !seen || foot.top >= seen.bottom - 48) return setRaised(true);
    spot.follow();
    act();
  };
  const onWrite = useStable(() => {
    spot.wrote();
    raise();
  });
  const onEdit = useStable(() => {
    spot.wrote();
    act();
  });
  const onPutAway = useStable(() => setRaised(false));

  const replyOf = (ms: number) => view.current?.querySelector<HTMLElement>(`article.turn[data-ms="${ms}"] .tutor`) ?? null;

  const [heldStep, setHeldStep] = useState<number | null>(null);
  const holdingStep = heldStep !== null && heldStep === live?.ms && !folded;
  useLayoutEffect(() => {
    if (heldStep !== null && !holdingStep) setHeldStep(null);
  }, [heldStep, holdingStep]);
  const holdStep = (ms: number) => {
    const reply = replyOf(ms);
    if (folded || !active || !view.current || view.current.clientHeight === 0) return;
    if (!reply || reply.getBoundingClientRect().top > view.current.getBoundingClientRect().top) setHeldStep(ms);
  };

  const measureEnd = (): boolean | null => {
    const el = view.current;
    if (!el || el.clientHeight === 0 || !inLesson) return null;
    const field = section.current?.querySelector<HTMLElement>(boxes.onCard() ? ".foot .line.for-answer .field-row" : ".foot > .line .field-row");
    const card = section.current?.querySelector(".answer-card");
    const floor = el.getBoundingClientRect().bottom;
    const end = !field || field.getBoundingClientRect().bottom <= floor;
    setCardSeen(card != null && card.getBoundingClientRect().top < floor - CARD_SEEN);
    now.current.atEnd = end;
    drawAtEnd(end);
    return end;
  };
  const lineHasKeys = () => document.activeElement?.closest(".session.in-front .line.lesson") != null;
  const keepLineInView = () => {
    const card = section.current?.querySelector<HTMLElement>(".answer-card");
    const height = view.current?.clientHeight ?? 0;
    if (card && height > 0) card.toggleAttribute("data-tall", !now.current.raised && card.offsetHeight > height * 0.7);
    if (measureEnd() === false && boxes.front()?.holds() && lineHasKeys()) raise();
  };
  const placeSeen = () => {
    const el = view.current;
    if (!el || !inLesson) return;
    setScrolled(el.scrollTop > 4);
    keepPlace(place, { fromFoot: Math.round(Math.max(0, fromFootOf(el))) });
  };
  const onScroll = () => {
    if (!active || !inLesson) return;
    placeSeen();
    kept.olderIfNear();
    if (spot.scrolled()) setCopy(wantedCopy());
    if (now.current.raised && cardUp && view.current && fromFootOf(view.current) < AT_FOOT) setRaised(false);
    if (measureEnd() === false && !now.current.raised && !boxes.front()?.holds() && lineHasKeys()) (document.activeElement as HTMLElement).blur();
  };

  const [copy, setCopy] = useState<string | null>(null);
  const inView = useRef(false);
  const questionInView = (text: string): boolean => {
    const root = view.current;
    const asks = root && taskBox(root, text);
    if (!root || !asks) return (inView.current = false);
    const seen = root.getBoundingClientRect();
    const foot = root.querySelector<HTMLElement>(".foot");
    const pinned = foot?.querySelector<HTMLElement>(".parked")?.offsetHeight ?? 0;
    const fade = foot?.classList.contains("raised") ? 24 : 0;
    const lineTop = (foot?.getBoundingClientRect().top ?? seen.bottom) + pinned - fade;
    if (parkedAsk(text) === null) inView.current = asks.bottom >= seen.top + PART_SEEN && asks.top <= lineTop - PART_SEEN;
    else if (inView.current) inView.current = asks.top >= seen.top + 40 && asks.bottom <= lineTop + 4;
    else inView.current = asks.top >= seen.top + 56 && asks.bottom <= lineTop - 24;
    return inView.current;
  };
  const wantedCopy = useStable((): string | null => {
    if (cards || task === null || folded || (settling && !streaming)) return null;
    if (replying && live && (!asksSomething(live) || replyOf(live.ms)?.querySelector(".prose .task"))) return null;
    return questionInView(task.text) ? null : copyOf(task.text);
  });
  const parkable = task === null ? null : copyOf(task.text);
  const copySpent = copy !== null && copy !== parkable && (parkable === null || Math.min(coverage(copy, parkable), coverage(parkable, copy)) < 0.8);

  const restoring = useRef<number | null>(null);
  useLayoutEffect(() => {
    const at = document.activeElement;
    if (!active && at instanceof HTMLElement && box.current?.contains(at)) at.blur();
  }, [active]);
  useLayoutEffect(() => {
    if (!view.current || !section.current) return;
    if (phase === "rest") view.current.scrollTop = section.current.offsetTop;
    else if (restoring.current !== null) {
      spot.restore(restoring.current);
      restoring.current = null;
    }
  }, [phase, painted]);
  const settle = useStable(() => {
    if (!active) return;
    spot.settle();
    keepLineInView();
    setCopy(wantedCopy());
  });
  useEffect(() => {
    if (!view.current || !section.current || !inLesson) return;
    const watch = new ResizeObserver(settle);
    watch.observe(section.current);
    watch.observe(view.current);
    settle();
    return () => watch.disconnect();
  }, [phase]);
  const [lifted, setLifted] = useState(false);
  const footWas = useRef("");
  useLayoutEffect(() => {
    if (!inLesson || !active) return;
    const foot = `${cardUp} ${cardNumber} ${lifted}`;
    if (foot !== footWas.current) spot.wrote();
    footWas.current = foot;
    spot.settle();
    keepLineInView();
  });
  useEffect(() => {
    if (phase !== "loading" && active && !painted) requestAnimationFrame(() => setPainted(true));
  }, [phase, active, painted]);
  useEffect(() => {
    if (!active) return;
    const frame = requestAnimationFrame(() => measureEnd());
    return () => cancelAnimationFrame(frame);
  }, [active, phase, folded]);
  const wasAway = useRef(false);
  useEffect(() => {
    const back = active && wasAway.current;
    wasAway.current = !active;
    if (!back) return;
    const frame = requestAnimationFrame(placeSeen);
    return () => cancelAnimationFrame(frame);
  }, [active]);
  useEffect(() => {
    const resized = () => active && setCopy(wantedCopy());
    window.addEventListener("resize", resized);
    return () => window.removeEventListener("resize", resized);
  }, [active]);
  const moment = `${acted} ${phase} ${panel} ${active} ${page} ${settling}`;
  const decided = useRef("");
  useLayoutEffect(() => {
    if (!active || (!streaming && decided.current === moment)) return;
    decided.current = moment;
    setCopy(wantedCopy());
  });

  const lift = useRef<{ prose: HTMLElement; task: string; html: string; done: boolean } | null>(null);
  useLayoutEffect(() => {
    const was = lift.current;
    const reply = cardUp && cardTask ? turns[cardTask.at] : undefined;
    const prose = reply && section.current?.querySelector<HTMLElement>(`:scope > article.turn[data-ms="${reply.ms}"] > .tutor > .prose`);
    if (was && (was.prose !== prose || was.task !== cardTask?.text)) setDown(was.prose);
    if (!reply || !prose || !cardTask) {
      lift.current = null;
      return setLifted(false);
    }
    const same = was?.prose === prose && was.task === cardTask.text && was.html === reply.tutor;
    if (same && (!was.done || prose.querySelector("[data-lifted]"))) return;
    const done = liftTask(prose, cardTask.text);
    lift.current = { prose, task: cardTask.text, html: reply.tutor, done };
    setLifted(done);
  });

  useEffect(() => props.onAsking(tab.key, asking), [asking]);
  useEffect(() => props.onTaskChange(tab.key, task !== null), [task !== null, phase]);
  useEffect(() => props.onAnswerPage(tab.key, page), [page]);

  const heard = useRef(false);
  const going = useRef<News | null>(null);
  const sendsFrom = (role: Sent["role"], learner: string, draft: Draft): Sent => {
    const ms = Math.max(Date.now(), (live?.ms ?? 0) + 1);
    const known = [...(kept.marks.current ?? []), ...turns.flatMap((turn) => turn.marks ?? [])];
    return { role, learner, ms, draft, marks: marksSoFar(known, ms) };
  };
  const comesBack = (sent: Sent) => {
    if (onItsWay.current?.ms === sent.ms) onItsWay.current = null;
    dispatch({ type: "unsent", ms: sent.ms });
    boxes.giveBack(sent);
  };
  const markedAlready = (sent: Sent, marks: Mark[] | null): boolean => {
    if ((sent.role !== "answer" && sent.role !== "line") || !marks || !markedSince(sent, marks)) return false;
    settleSent(sent);
    note("The tutor stopped, but it had already marked your answer. The mark is in Your work.");
    return true;
  };
  const reachedNoTutor = async (sent: Sent) => {
    onItsWay.current = null;
    boxes.unqueue();
    if (sent.role === "answer" || sent.role === "line") {
      setDeciding(true);
      const late = new Promise<null>((done) => window.setTimeout(() => done(null), MARKS_WAIT_MS));
      const marks = await Promise.race([api.marks(folder).catch(() => null), late]);
      setDeciding(false);
      if (markedAlready(sent, marks)) return;
    }
    comesBack(sent);
  };

  useEffect(() => {
    let alive = true;
    const { sent, seenMs, fromFoot } = placeOf(place);
    const openKept = async (id: string) => {
      const marking = api.marks(folder).catch(() => null);
      const reading = refreshHome();
      void refreshPlan();
      const first = await takeTurns(api, folder, id);
      if (!alive) return;
      kept.open(id, first);
      restoring.current = seenMs > 0 ? fromFoot : 0;
      setPhase("lesson");
      void api
        .answersOnly(folder)
        .then((on) => on && alive && dispatch({ type: "event", event: { type: "answers_only", on } }))
        .catch(() => {});
      const marks = await marking;
      if (alive && sent) {
        const fresh = keptAmong(sent, first.turns) ? first : await api.lessonPage(folder, id, null, FIRST_PAGE).catch(() => null);
        if (alive && fresh) {
          if (keptAmong(sent, fresh.turns)) settleSent(sent);
          else if (!markedAlready(sent, marks)) comesBack(sent);
        }
      }
      if (alive && marks && marks.length > 0) kept.markAll(id, marks);
      const opened = await reading;
      if (alive && !tab.title && opened?.last?.goal) setTitle(opened.last.goal);
    };
    const rest = async () => {
      await Promise.all([refreshHome(), refreshPlan()]);
      if (!alive) return;
      if (sent) boxes.giveBack(sent);
      setPhase("rest");
    };
    void (tab.session ? openKept(tab.session) : rest());
    return () => {
      alive = false;
    };
  }, []);

  const planChanged = async () => {
    const was = plan;
    const fresh = await refreshPlan();
    if (!fresh) return;
    const change = planDiff(was, fresh);
    if (change.changes.length === 0) return;
    dispatch({ type: "planned", change });
    setChanged((old) => joinDiffs(old, change));
    const { id, session: latest } = now.current;
    if (latest.live && id) keepChange(id, latest.live.learner, latest.live.tutor, joinDiffs(latest.live.change, change));
  };

  const onEvent = useStable((event: AgentEvent) => {
    dispatch({ type: "event", event });
    switch (event.type) {
      case "text_delta":
      case "text_done":
        if (event.text.trim() !== "") heard.current = true;
        return;
      case "step_begun":
        if (live) holdStep(live.ms);
        return;
      case "ready":
        if (event.plugin_missing) void api.interrupt().catch(() => {});
        if (event.session_id && event.session_id !== tab.session) props.onSession(tab.key, event.session_id);
        return;
      case "turn_started":
        props.onBusy(tab.key, true);
        setOnlyTask(false);
        setSettling(true);
        setMarkSaid("");
        return;
      case "open_task":
      case "settled":
        return setSettling(false);
      case "turn_ended":
      case "exited": {
        const sent = onItsWay.current;
        const ended = event.type === "turn_ended";
        const unheard = !ended || unanswered(event, heard.current);
        if (sent && unheard) void reachedNoTutor(sent);
        else if (sent) settleSent(sent);
        if (!unheard) going.current?.told();
        going.current = null;
        if (!ended || session.task === undefined) setSettling(false);
        props.onBusy(tab.key, false);
        if (ended) void refreshHome();
        return;
      }
      case "marked": {
        const { mark } = event;
        kept.setMarks((known) => known && withMark(known, mark));
        if (event.quiet) return;
        markArrived(mark.id);
        const words = [markWords(mark), passDaySpoken(mark), passWords(mark)].filter(Boolean).join(" ");
        return setMarkSaid((said) => (said ? `${said} ${words}` : words));
      }
      case "plan_changed":
        void planChanged();
    }
  });

  const begin = async ({ resume, shown, said, title: name, sent, send = () => api.sendNewLesson(shown) }: Beginning): Promise<boolean> => {
    const titleWas = tab.title;
    const setup = props.setup ?? (await props.setupWait?.catch(() => null)) ?? null;
    if (!setupReady(setup)) {
      setError("This Mac is not set up for lessons yet. Home says what it needs.");
      return false;
    }
    setError(null);
    setNotes([]);
    setChanged(null);
    nameTab(name);
    spot.follow();
    setPhase("lesson");
    keepPlace(now.current.place, { inLesson: true });
    props.claim(tab.key);
    try {
      await api.openSession(resume, { folder, session: resume ? tab.session : null, title: name });
      if (!resume) kept.forget();
      dispatch({ type: resume ? "reopened" : "opened" });
      heard.current = false;
      dispatch({ type: "sent", turn: { ms: sent?.ms ?? Date.now(), learner: shown, said } });
      await send();
      return true;
    } catch (problem) {
      if (phase !== "rest" || resume) {
        dispatch({ type: "failed", error: String(problem) });
        return false;
      }
      dispatch({ type: "reset" });
      nameTab(titleWas);
      setError(String(problem).replace(/^Error: /, ""));
      setPhase("rest");
      keepPlace(now.current.place, { inLesson: false });
      return false;
    }
  };

  const start = async (words = "", skipChecks = false, sent?: Sent): Promise<boolean> => {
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
    const resume = tab.session !== null;
    const topic = upNext(plan)?.title ?? displayName(current.name);
    const typed = words.trim();
    if (typed !== "") return begin({ resume, shown: typed, title: resume ? title : topic, sent });
    const name = resume ? title || current.last?.goal || displayName(current.name) : topic;
    const stoppedAt = resume ? (current.last?.stopped_at ?? null) : null;
    return begin({ resume, shown: openingWords({ stoppedAt, studiedBefore: resume, title: name }, skipChecks), said: "opening", title: name });
  };

  const checks = async () => home !== null && begin({ resume: false, shown: CHECKS_WORDS, said: "opening", title: "Quick checks" });

  const startAgain = async (text: string, atUsualEffort: boolean) => {
    dispatch({ type: "dismiss", text });
    const first = turns[0]?.learner ?? "";
    if (atUsualEffort) {
      try {
        const choice = await api.models();
        if (choice.pick) await api.setPick(choice.pick.model, null);
      } catch (problem) {
        return note(String(problem));
      }
    }
    if (first.trim() !== "") void begin({ resume: false, shown: first, said: "opening", title });
  };

  const say = async (text: string, { said, question, signals, sent }: Saying): Promise<void> => {
    const news = signals ? visualNews(box.current) : null;
    const told = news ? { ...signals, picture: news.line } : signals;
    let shown = false;
    try {
      if (!session.open || !props.live) {
        props.claim(tab.key);
        await api.openSession(true, { folder, session: tab.session });
        dispatch({ type: "reopened" });
      }
      spot.follow();
      heard.current = false;
      dispatch({ type: "sent", turn: { ms: sent?.ms ?? Date.now(), learner: text, said, question, signals: told } });
      shown = true;
      act();
      going.current = news;
      await api.send(text, told);
    } catch (problem) {
      going.current = null;
      if (shown) dispatch({ type: "failed", error: String(problem) });
      else note(String(problem));
      dispatch({ type: "released" });
      if (sent && onItsWay.current === sent) comesBack(sent);
    }
  };

  const onSend = useStable(({ text, role, signals, draft }: Sending) => {
    const sent = text.trim() === "" ? undefined : sendsFrom(role, text, draft);
    if (sent) {
      onItsWay.current = sent;
      keepPlace(place, { sent });
    }
    if (role === "rest" || (tab.session === null && turns.length === 0)) {
      void start(text, false, sent).then((begun) => {
        if (!begun && sent && onItsWay.current === sent) comesBack(sent);
      });
      return;
    }
    setRaised(false);
    void say(text, { said: role === "answer" ? "answer" : undefined, question: asked ?? undefined, signals, sent });
  });
  const askHelp = useStable((words: string, signals: Signals) => void say(words, { said: "help", signals }));
  const interrupt = useStable(() => {
    if (props.live) void api.interrupt().catch((problem) => note(String(problem)));
  });

  const openMark = useStable((mark: Mark) => {
    setAskedMark(mark.id);
    props.onShowPanel();
  });
  const dispute = useStable((mark: Mark) => {
    if (!replying) void say(disputeWords(mark), { signals: { dispute: mark.id } });
  });
  const struck = useStable((after: Struck) => {
    if (!after.marks) return;
    kept.setMarks(after.marks);
    dispatch({ type: "struck", marks: after.marks, task: after.session !== null && after.session === tab.session && !replying ? after.task : null });
  });
  useEffect(() => onStruck(folder, struck), [folder]);
  const striking = useRef(false);
  const strike = useStable(async (marks: Mark[], out: boolean) => {
    if (striking.current) return;
    if (replying) return note("The mark can be changed when the reply ends.");
    const answers = new Set(marks.filter((mark) => mark.record).map((mark) => mark.id.split(":")[0]));
    let after: Struck | null = null;
    striking.current = true;
    try {
      for (const answer of answers) after = await api.strike(folder, tab.session, answer, out);
      setMarkSaid(out ? "Not an answer. The mark no longer counts." : "The mark counts again.");
    } catch (problem) {
      note(String(problem));
    } finally {
      striking.current = false;
    }
    if (!after) return;
    tellStruck(folder, after);
    void refreshHome();
  });

  const started = useRef(false);
  useEffect(() => {
    const { pending } = tab;
    if (!pending || started.current || phase === "loading") return;
    started.current = true;
    props.onStarted(tab.key);
    if (pending.kind === "start") void start();
    else if (pending.kind === "checks") void checks();
    else void begin({ resume: true, shown: pending.shown, title: title || "The paper", send: () => api.sendShown(pending.shown, pending.sent) });
  }, [phase, tab.pending]);

  const close = async () => {
    if (!props.live || !session.open) return;
    await api.stop(task ? firstWords(askInShort(task.text)) : null).catch((problem) => setError(String(problem)));
    keepPlace(now.current.place, { inLesson: false });
  };

  const turnPage = (): boolean => {
    if (page === null) return false;
    beside.lessonToFront();
    setOnlyTask(page === "open");
    setRaised(false);
    spot.follow();
    act();
    requestAnimationFrame(toWords);
    return true;
  };

  const command = (name: string): boolean => {
    switch (name) {
      case "hint":
      case "lost":
      case "unknown":
        if (!inLesson) return false;
        if (!replying) askHelp(STUCK[name], { help: true, ...(beside.source ? { source: beside.source } : {}) });
        return true;
      case "attach":
      case "photo":
        boxes.front()?.pick();
        return true;
      case "symbols":
        boxes.front()?.toggleSymbols();
        return true;
      case "model":
        picker.toggle();
        return true;
      case "stop-reply":
        if (replying) interrupt();
        return true;
      case "look-back":
        return turnPage();
    }
    return beside.command(name);
  };

  const escape = (): boolean => {
    if (beside.lessonToFront() || beside.inPanel()) toWords();
    else if (replying) interrupt();
    else if (raised) setRaised(false);
    else return false;
    return true;
  };

  const release = () => {
    onItsWay.current = null;
    dispatch({ type: "released" });
    setSettling(false);
  };

  const [batch] = useState(() => wordsBatch((text) => onEvent({ type: "text_delta", text }), pageClock));
  useEffect(() => () => batch.drop(), []);
  const hear = (event: AgentEvent) => {
    if (event.type === "text_delta") return batch.add(event.text);
    batch.flush();
    onEvent(event);
  };

  useLayoutEffect(() => {
    props.register(tab.key, {
      event: hear,
      command,
      escape,
      drop: attaching.drop,
      close,
      release,
      state: () => session,
      say: (text, said) => say(text, { said, signals: said === "answer" ? { answer: true } : undefined }),
      start: (words) => start(words),
      checks,
      answerPage: () => page,
      docs: () => beside.docsDrawn,
      docCovered: () => beside.covered,
    });
  });
  useEffect(() => () => props.register(tab.key, null), []);

  const { keys } = prefs;
  const onKey = useStable((event: KeyboardEvent) => {
    if (event.defaultPrevented || props.covered || asking) return;
    const target = event.target instanceof HTMLElement ? event.target : null;
    if (target?.closest("input, textarea, select, [contenteditable], .layer, .card") || actionOf(event, keys)) return;
    const commanded = event.metaKey || event.ctrlKey;
    const paste = commanded && !event.altKey && !event.shiftKey && event.key.toLowerCase() === "v";
    const composing = !commanded && (event.isComposing || event.keyCode === 229 || event.key === "Process" || event.key === "Dead");
    const erase = !commanded && (event.key === "Backspace" || event.key === "Delete") && boxes.front()?.holds() === true;
    const enter = !commanded && event.key === "Enter" && !event.altKey && !event.shiftKey && !target?.closest("button, a, summary, [role='button'], [role='option']");
    const char = !commanded && !composing && event.key.length === 1 && event.key !== " ";
    if (!paste && !composing && !erase && !enter && !char) return;
    const selection = window.getSelection();
    const picked = selection && !selection.isCollapsed && selection.rangeCount > 0 && box.current?.contains(selection.anchorNode);
    const passage = picked && !paste && !erase ? quotable(selectedWords(selection.getRangeAt(0))) : "";
    if (passage !== "") boxes.setSide("chat");
    raise();
    const to = passage === "" ? boxes.front() : boxes.line.current;
    if (paste || erase) return to?.focus();
    if (composing) return to?.write("", passage);
    event.preventDefault();
    to?.write(char ? event.key : "", passage);
  });
  useEffect(() => {
    if (!active || !inLesson) return;
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [active, phase]);

  const backToTask = () => {
    boxes.setSide("answer");
    spot.follow();
    act();
    requestAnimationFrame(() => boxes.card.current?.focus());
  };
  const onFootFocus = (event: React.FocusEvent) => {
    const line = (event.target as HTMLElement).closest(".line.lesson");
    if (line && cardUp) boxes.setSide(line.classList.contains("for-answer") ? "answer" : "chat");
  };

  const keyFor = useCallback((action: KeyAction) => keyName(keys[action]), [keys]);
  const takenKey = useCallback((event: KeyboardEvent) => actionOf(event, keys) !== null, [keys]);
  const onLate = useStable((saved: string[]) => boxes.front()?.add(saved));
  const more = useMemo<LineRow[]>(
    () => [{ id: "model", label: "Model", icon: "model", detail: picker.name ?? undefined, leads: true, group: "session", run: togglePicker }],
    [picker.name],
  );
  const closePicker = useStable(() => {
    if (picker.open) picker.toggle();
  });
  const anyLine = { placeKey: place, keyFor, takenKey, shown: active, onSend, onNote: note, ...attaching.tools };
  const lessonLine = { ...anyLine, source: beside.source, maths: prefs.maths, onLate, onWrite, onEdit, onPutAway, onLeftEmpty: onPutAway };
  const menuLine = { toolBeside: picker.list, more, moreHeld: picker.open, onMenuClosed: closePicker, onMenuOpened: attaching.lookForCamera };
  const links = { linksOpen: beside.linksOpen, opensNow: beside.isPaper, onSource: beside.onSource, onNote: note };

  const resting = phase === "rest" ? restingOn(home, plan) : null;
  const shownFrom = Math.max(0, turns.length - DRAWN_AT_MOST);
  const undrawn = shownFrom > 0 || (kept.unloaded > 0 && turns.length >= DRAWN_AT_MOST);
  const recorded = useMemo(() => {
    const before = [0];
    for (const turn of turns) before.push(before[before.length - 1] + (turn.lost ? 0 : 1));
    return before;
  }, [turns]);
  const placeOfTurn = (at: number) => `${folder}\u0000${tab.session ?? ""}\u0000${kept.unloaded + recorded[at]}`;
  const placeOfTask = ({ at }: OpenTask) => (at >= 0 ? placeOfTurn(at) : undefined);
  const lookKey = keyFor("look-back");
  const expanded = panel && beside.fills;

  const drawTurn = (turn: LessonTurn, at: number) => {
    if (at < shownFrom) return null;
    const before = turns[at - 1];
    const questionShown = before && (before.posed === turn.question || hasTask(before.tutor) || (turn.question !== undefined && poses(before.tutor, turn.question)));
    return (
      <Turn
        key={`${turn.ms}-${kept.unloaded + at}`}
        turn={holdingStep && turn.step && turn.ms === heldStep ? { ...turn, step: undefined } : turn}
        first={at === shownFrom}
        last={at === turns.length - 1}
        open={at === task?.at}
        writing={turn === live && replying}
        divider={at > shownFrom && (turn.said === "opening" || opening(turn.learner) !== null)}
        task={at === task?.at ? task.text : undefined}
        showQuestion={!questionShown}
        onMark={openMark}
        onStrike={strike}
        place={placeOfTurn(at)}
        {...links}
        linksOpen={beside.linksOpen || task === null}
      />
    );
  };

  return (
    <div
      ref={box}
      className={`session${active ? " in-front" : ""}${panel ? " with-panel" : ""}${expanded ? " expanded" : ""}${expanded && beside.docs.lessonFront ? " lesson-front" : ""}`}
      style={panel ? ({ "--side-w": `${props.panelWidth}px` } as React.CSSProperties) : undefined}
      data-phase={phase}
      data-busy={replying ? "yes" : "no"}
      data-tab={tab.key}
      role="tabpanel"
      aria-labelledby={tabId(tab.key)}
      aria-hidden={active ? undefined : true}
      onCopy={onCopyMaths}
    >
      <main className={scrolled ? "surface scrolled" : "surface"} ref={view} onScroll={onScroll}>
        <div className="column">
          <section className={`now ${phase}${page !== null ? " turnable" : ""}${folded ? " folded" : ""}`} ref={section}>
            {resting && (
              <Rest on={resting} focus={active && !props.covered} error={error} notes={notes} onStart={(skip) => void start("", skip)} onLookAgain={() => void refreshHome()}>
                {resting.line && (
                  <Composer
                    key={`rest-${place}`}
                    ref={boxes.line}
                    role="rest"
                    initial={placeOf(place).line}
                    placeholder={resting.begins ? "↩ to start, or say what to work on" : undefined}
                    begins={resting.begins}
                    active
                    busy={false}
                    paused={paused}
                    taskOpen={false}
                    {...menuLine}
                    {...anyLine}
                  />
                )}
              </Rest>
            )}
            {inLesson && (
              <>
                <header className="head bare">
                  <h1 className="visually-hidden">
                    <Line text={title} />
                  </h1>
                  {page !== null && (
                    <button type="button" className="plain page-turn at-head" data-drive="look-back" aria-expanded={!folded} onMouseDown={keepKeys} onClick={turnPage}>
                      {lookKey && <span className="keys">{lookKey}</span>} {folded ? "Show the lesson" : "Hide the lesson"}
                    </button>
                  )}
                </header>
                {undrawn && <p className="record quiet earlier-note">Earlier turns of this session are kept, and not drawn here.</p>}
                {folded && task && !cards && (
                  <div className="answer-task" data-role="answer-task" onClick={(event) => !(event.target as HTMLElement).closest("a, button") && !selecting() && toWords()}>
                    <Rich text={askOf(task.text)} final place={placeOfTask(task)} {...links} />
                  </div>
                )}
                {turns.map(drawTurn)}
                <p className="visually-hidden" role="status" aria-live="polite" data-role="mark-said">
                  {markSaid}
                </p>
                {error && <p className="record note">{withoutPaths(error)}</p>}
                <Notices
                  notices={session.notices}
                  onDismiss={(text) => dispatch({ type: "dismiss", text })}
                  onStartAgain={startAgain}
                  onSignIn={props.onSignIn}
                  onPickModel={togglePicker}
                />
                <Cards
                  cards={session.cards}
                  onDecide={(id, decision) => {
                    void api.decide(id, decision).then(
                      () => dispatch({ type: "event", event: { type: "withdrawn", id } }),
                      (problem) => note(String(problem)),
                    );
                  }}
                  onAnswer={(id, answers) => {
                    dispatch({ type: "picked", learner: pickedWords(answers), ms: Date.now() });
                    void api.answer(id, answers).then(
                      () => dispatch({ type: "event", event: { type: "withdrawn", id } }),
                      (problem) => note(String(problem)),
                    );
                  }}
                />
                <div className={`foot${raised ? " raised" : ""}${asking ? " asking" : ""}${cardUp ? " has-card" : ""}`} data-side={cardUp ? boxes.side : undefined} onFocusCapture={onFootFocus}>
                  {live && !asking && <Working live={live} />}
                  {session.answersOnly && !replying && (
                    <p className="answers-only" data-role="answers-only">
                      Answers only, until this sitting ends. Say so to practise again.
                    </p>
                  )}
                  {copy !== null && (
                    <button className={`parked${copySpent ? " spent" : ""}`} data-drive="open-task" onMouseDown={keepKeys} onClick={toWords}>
                      <Line text={copy} />
                    </button>
                  )}
                  {cardTask && (
                    <AnswerCard
                      task={askOf(cardTask.text)}
                      short={inShort(cardTask.text)}
                      asks={lifted || cardTask.at < 0 || cardTask.at !== turns.length - 1 || folded}
                      hidden={!cardUp}
                      onAsk={boxes.toCard}
                      place={placeOfTask(cardTask)}
                      {...links}
                    >
                      <Composer
                        key={`answer-${tab.key}-${cardNumber}`}
                        ref={boxes.card}
                        role="answer"
                        initial={cardNumber === 1 ? placeOf(place).answer : NO_DRAFT}
                        active={(atEnd || raised) && cardUp && boxes.side === "answer"}
                        busy={busy || early !== null}
                        paused={paused || !cardUp}
                        taskOpen
                        memory={early === null ? beside.memory : null}
                        label={answerLabel(cardTask.text) ?? "Your answer"}
                        taskMaths={taskMaths}
                        onHelp={askHelp}
                        onAcross={boxes.toChat}
                        onGone={boxes.onGone}
                        onQueue={boxes.cardWaits}
                        {...lessonLine}
                      />
                    </AnswerCard>
                  )}
                  <Composer
                    key={`line-${tab.key}`}
                    ref={boxes.line}
                    role={cards ? "chat" : "line"}
                    initial={placeOf(place).line}
                    active={(atEnd || raised) && (!cardUp || boxes.side === "chat")}
                    busy={busy}
                    paused={paused}
                    taskOpen={task !== null && !asking}
                    besideTask={task !== null}
                    memory={cards || asking ? null : beside.memory}
                    label={cards ? null : label}
                    placeholder={cardUp ? "Ask or say anything" : undefined}
                    taskMaths={cards ? NO_MATHS : taskMaths}
                    stopKey={keyFor("stop-reply") || "esc"}
                    onHelp={cardUp ? undefined : askHelp}
                    onStop={replying ? interrupt : undefined}
                    stopWords={asking ? "stop the tutor" : "stop the reply"}
                    cardWaits={asking}
                    onAcross={cardUp ? boxes.toCard : undefined}
                    onQueue={boxes.lineWaits}
                    {...menuLine}
                    {...lessonLine}
                  />
                </div>
                {cardUp && !atEnd && !cardSeen && !raised && (
                  <p className="to-task">
                    <button type="button" data-drive="to-task" onMouseDown={keepKeys} onClick={backToTask}>
                      Back to the task
                    </button>
                  </p>
                )}
              </>
            )}
          </section>
        </div>
      </main>
      {panel && (
        <SidePanel
          plan={
            <PlanPanel plan={plan} changed={changed}>
              <SessionRecord turns={kept.recorded} asked={askedMark} onDispute={dispute} onStrike={strike} />
            </PlanPanel>
          }
          folder={folder}
          width={props.panelWidth}
          onWidth={props.onPanelWidth}
          onNote={note}
          id={active ? "plan-panel" : undefined}
          {...beside.panel}
        />
      )}
    </div>
  );
});
