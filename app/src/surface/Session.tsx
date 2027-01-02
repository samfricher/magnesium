import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";

import { askInShort, askOf } from "../ask";
import { api } from "../bridge";
import { fitPanelWidth, sessionDocsKey, useDocs } from "../docs";
import { holdsWords, keptAmong, markedSince, marksSoFar, NO_ANSWER, NO_DRAFT, together, type Draft, type Sent } from "../draft";
import { answerLabel } from "../formats";
import { busy as isReplying, disputeWords, emptySession, heardSince, openTask, pickedWords, reduce, sentWords, turnsOf, type Action, type LessonTurn, type Role } from "../lesson";
import { actionOf, flushPlaces, keepPlace, placeKey, placeOf, usePlaced } from "../prefs";
import { liftMath } from "../render";
import { onCopyMaths, passageIn, selectedRange } from "../selection";
import { claim, folderName, handles, onBusy, onSession, onShowPanel, onTitle, setupWait, signIn, tabTitle, tellLesson } from "../shell";
import type { SourceRef } from "../sources";
import { closest, composing, leaveFocus, useStable } from "../stable";
import { useShell } from "../state";
import type { AgentEvent, Answer, Decision, Home, Mark, Plan } from "../types";
import { displayName, firstWords, markWords, passDaySpoken, passWords, planDiff } from "../words";
import { wordsBatch } from "../wordsBatch";
import { tabId } from "../pages/Tabs";
import { Composer, type ComposerHandle } from "./Composer";
import { Cards, Notices, Turn, Working } from "./Conversation";
import { Line } from "./Line";
import { keepKeys } from "./MemorySwitch";
import { ModelList, useModels } from "./ModelList";
import { PlanPanel } from "./PlanPanel";
import { toggleMenu } from "./Popup";
import { markArrived, SessionRecord } from "./Record";
import { Rest, restingOn, upNext } from "./Rest";
import { Rich } from "./Rich";
import { SidePanel } from "./SidePanel";
import { useAttaching } from "./useAttaching";
import { useDocsBeside } from "./useDocsBeside";
import { useKeptTurns } from "./useKeptTurns";
import { useMemory } from "./useMemory";
import { useReading } from "./useReading";

export type SessionTab = { key: string; kind: "session"; folder: string; session: string | null; title: string };

export type SessionHandle = {
  event: (event: AgentEvent) => void;
  command: (command: string) => void;
  note: (said: string) => void;
  escape: () => boolean;
  drop: (paths: string[]) => void;
  close: () => Promise<void>;
  release: () => void;
};

type Going = Pick<LessonTurn, "ms" | "learner" | "said" | "question" | "signals">;

const FIRST_PAGE = 6;
const MARKS_WAIT_MS = 2000;

const said = (problem: unknown) => String(problem).replace(/^Error: /, "");

export function Session({ tab }: { tab: SessionTab }) {
  const shell = useShell();
  const { panel, setup } = shell;
  const { folder } = tab;
  const active = shell.active === tab.key;
  const hasTutor = shell.live === tab.key;
  const covered = shell.overlay !== null;
  const place = placeKey(folder, tab.session, tab.key);
  const sent = usePlaced(place, "sent");

  const [phase, setPhase] = useState<"loading" | "rest" | "lesson">("loading");
  const [home, setHome] = useState<Home | null>(null);
  const [plans, setPlans] = useState<{ first: Plan; now: Plan } | null>(null);
  const [session, draw] = useState(emptySession);
  const [queue, setQueue] = useState<Role[]>([]);
  const [side, setSide] = useState<Role>("answer");
  const [markSaid, setMarkSaid] = useState("");
  const [askedMark, setAskedMark] = useState<{ id: string } | null>(null);

  const now = useRef(session);
  const dispatch = useStable((action: Action) => draw((now.current = reduce(now.current, action))));
  const note = useStable((text: string) => dispatch({ type: "note", notice: { kind: "turn", text: said(text) } }));

  const box = useRef<HTMLDivElement>(null);
  const view = useRef<HTMLElement>(null);
  const section = useRef<HTMLElement>(null);
  const answerBox = useRef<ComposerHandle>(null);
  const lineBox = useRef<ComposerHandle>(null);

  const { live, told } = session;
  const inLesson = phase === "lesson";
  const replying = isReplying(session);
  const asking = session.cards.length > 0;
  const busy = replying || sent !== null || (shell.busy !== null && shell.busy !== tab.key);
  const settled = inLesson && told && !replying && sent === null;
  const turns = useMemo(() => turnsOf(session), [session]);
  const task = openTask(session);
  const askedAt = turns.findLastIndex((turn) => task !== null && turn.posed === task.text);
  const taskMaths = useMemo(() => liftMath(task?.text ?? "").math.map((each) => each.tex), [task?.text]);
  const answering = sent?.role === "answer" || (live?.said === "answer" && (replying || !told));
  const cardUp = inLesson && task !== null && !answering && !asking;
  const front: Role = !inLesson ? "rest" : cardUp && side === "answer" ? "answer" : "chat";
  const frontDraft = () => placeOf(place)[front === "answer" ? "answer" : "line"];
  const frontBox = () => (front === "answer" ? answerBox : lineBox).current;
  const toFront = useStable(() => frontBox()?.focus());

  const reading = useReading({ view, section, place, active, inLesson, earlier: session.earlier });
  const kept = useKeptTurns(folder, inLesson && active, dispatch);
  const models = useModels({ folder, session: tab.session, live: hasTutor });
  const docsKey = sessionDocsKey(folder, tab.session, tab.key);
  const memory = useMemory(folder, place, session, useDocs(docsKey).shown, panel && active);
  const hidden = memory.covers && panel;
  const beside = useDocsBeside({ docsKey, root: box, active, visible: panel, covered: hidden, show: onShowPanel, toPage: toFront });
  const expanded = panel && beside.docs.expanded && (beside.docs.lessonFront || !hidden);

  const refreshHome = () => api.home(folder).then(setHome, (problem: unknown) => note(String(problem)));
  const refreshPlan = useStable(() => api.plan(folder).then((fresh) => setPlans((was) => ({ first: was?.first ?? fresh, now: fresh })), () => {}));
  const plan = plans?.now ?? null;
  const changed = useMemo(() => plans && planDiff(plans.first, plans.now), [plans]);

  const edit = useStable((role: Role, change: Partial<Draft>) => {
    const { line, answer } = placeOf(place);
    if (role === "answer" && task) keepPlace(place, { answer: { ...answer, ...change, task: task.text } });
    else keepPlace(place, { line: { ...line, ...change } });
  });
  const unqueue = useStable((role: Role) => setQueue((waiting) => waiting.filter((each) => each !== role)));
  const { files, drop } = useAttaching({
    folder,
    tab: tab.key,
    front,
    onSaved: (role, saved) => {
      const { line, answer } = placeOf(place);
      const had = (role === "answer" && task ? answer : line).files;
      edit(role, { files: [...had, ...saved.filter((path) => !had.includes(path))] });
    },
    onMissed: unqueue,
    onNote: note,
  });

  const forgetSent = () => keepPlace(place, { sent: null });
  const comesBack = useStable((back: Sent) => {
    const { line, answer } = placeOf(place);
    dispatch({ type: "unsent", ms: back.ms });
    const open = openTask(now.current);
    if (back.role === "answer" && back.draft.quote === null && open) keepPlace(place, { sent: null, answer: { ...together(back.draft, answer), task: open.text } });
    else keepPlace(place, { sent: null, line: together(back.draft, line) });
    setQueue([]);
  });
  const markedAlready = (back: Sent, marks: Mark[]): boolean => {
    if (back.role !== "answer" || !markedSince(back, marks)) return false;
    forgetSent();
    note("The tutor stopped, but it had already marked your answer. The mark is in Your work.");
    return true;
  };
  const reachedNoTutor = async (back: Sent) => {
    setQueue([]);
    if (back.role === "answer") {
      const late = new Promise<null>((done) => window.setTimeout(() => done(null), MARKS_WAIT_MS));
      const marks = await Promise.race([api.marks(folder).catch(() => null), late]);
      if (markedAlready(back, marks ?? [])) return;
    }
    comesBack(back);
  };

  useEffect(() => {
    let alive = true;
    const here = () => alive;
    const before = placeOf(place).sent;
    const openKept = async (id: string) => {
      const marking = api.marks(folder).catch(() => null);
      void refreshHome();
      void refreshPlan();
      const page = await api.lessonPage(folder, id, null, FIRST_PAGE).catch(() => ({ from: 0, turns: [] }));
      if (!here()) return;
      kept.open(id, page);
      setPhase("lesson");
      const marks = (await marking) ?? [];
      if (!here()) return;
      if (before && keptAmong(before, page.turns)) forgetSent();
      else if (before && !markedAlready(before, marks)) comesBack(before);
      kept.markAll(marks);
    };
    const rest = async () => {
      await Promise.all([refreshHome(), refreshPlan()]);
      if (!here()) return;
      if (before) comesBack(before);
      setPhase("rest");
    };
    void (tab.session ? openKept(tab.session) : rest());
    return () => {
      alive = false;
    };
  }, []);

  const openTutor = async (...lesson: Parameters<typeof api.openSession>) => {
    const ready = setup ?? (await setupWait.catch(() => null));
    const provider = (await api.sessionModels({folder,session: lesson[1].session,live:false})).provider;
    if (ready?.runtime.state !== "ready" || !provider || !ready.accounts[provider]?.signed_in) throw "Choose a connected model or sign in from Settings before sending a message.";
    claim(tab.key);
    await api.openSession(...lesson);
    if (shell.live !== tab.key) throw "Another session took the tutor before this was sent.";
  };
  const begin = async (going: Going, title: string): Promise<void> => {
    if (home?.state === "not_set_up") setHome(await api.setUp(folder));
    onTitle(tab.key, title);
    const show = () => {
      kept.forget();
      dispatch({ type: "opened" });
      dispatch({ type: "sent", turn: going });
      setPhase("lesson");
      reading.follow();
    };
    if (!inLesson) show();
    await openTutor(false, { folder, session: null, title });
    if (inLesson) show();
    await api.sendNewLesson(going.learner);
  };
  const say = async (going: Going): Promise<void> => {
    if (!session.open || !hasTutor) {
      await openTutor(true, { folder, session: tab.session });
      dispatch({ type: "reopened" });
    }
    dispatch({ type: "sent", turn: going });
    reading.follow();
    await api.send(going.learner, going.signals ?? undefined);
  };
  const failed = useStable((problem: unknown, back: Sent | null, atRest: boolean) => {
    if (atRest) {
      setPhase("rest");
      onTitle(tab.key, "");
      dispatch({ type: "reset" });
    }
    note(String(problem));
    if (shell.busy !== tab.key) dispatch({ type: "released" });
    if (back && placeOf(place).sent?.ms === back.ms) comesBack(back);
    if (atRest && tab.session) onSession(tab.key, null);
  });
  const went = (sending: Promise<void>, back: Sent | null) => sending.catch((problem: unknown) => failed(problem, back, !inLesson));

  const topic = () => upNext(plan)?.title ?? displayName(home?.name ?? folderName(folder));
  const unlessBusy = (start: () => Promise<void>) => (busy ? note("The tutor is still answering. Start again when it finishes.") : void went(start(), null));
  const startOnNext = () => unlessBusy(() => begin({ ms: Date.now(), learner: `Let's work on ${topic()}.`, said: "opening" }, topic()));
  const startAgain = async (text: string, atUsualEffort: boolean) => {
    dispatch({ type: "dismiss", text });
    const first = turns[0]?.learner ?? "";
    if (first.trim() === "") return;
    const at = { folder, session: null, live: false };
    const choice = atUsualEffort && await api.sessionModels(at);
    if (choice && choice.pick && choice.provider) await api.setSessionModel(at, choice.provider, choice.pick.model, null);
    await begin({ ms: Date.now(), learner: first, said: "opening" }, tab.title);
  };

  const send = (role: Role) => {
    unqueue(role);
    const { line, answer } = placeOf(place);
    const draft: Draft = role === "answer" ? answer : line;
    if (!holdsWords({ ...draft, quote: null })) return role === "rest" ? startOnNext() : undefined;
    const { text, signals } = sentWords(role, draft, memory.source, task !== null);
    const ms = Math.max(Date.now(), (live?.ms ?? 0) + 1);
    const known = [...kept.marks.current, ...turns.flatMap((turn) => turn.marks ?? [])];
    const going: Sent = { role, learner: text, ms, draft, marks: marksSoFar(known, ms) };
    keepPlace(place, { sent: going, ...(role === "answer" ? { answer: NO_ANSWER } : { line: NO_DRAFT }) });
    flushPlaces();
    const turn: Going = { ms, learner: text, signals, ...(role === "answer" && { said: "answer" }), ...(task && { question: task.text }) };
    void went(role === "rest" ? begin(turn, topic()) : say(turn), going);
  };
  const onSend = useStable((role: Role) => {
    if (busy || files.saving.includes(role)) setQueue((waiting) => (waiting.includes(role) ? waiting : [...waiting, role]));
    else send(role);
  });
  useEffect(() => {
    const { answer, line } = placeOf(place);
    if (!settled || !holdsWords(answer) || answer.task === task?.text) return;
    keepPlace(place, { line: together(line, answer), answer: NO_ANSWER });
    unqueue("answer");
  });
  useEffect(() => {
    const [next] = queue;
    if (next && !busy && !files.saving.includes(next) && (next !== "answer" || settled)) send(next);
  });

  useLayoutEffect(() => {
    if (cardUp && !holdsWords(placeOf(place).line)) setSide("answer");
  }, [cardUp, task?.text]);
  useLayoutEffect(() => {
    if (!active) leaveFocus(box.current);
  }, [active]);

  const { open } = session;
  const begun = live !== null;
  useEffect(() => tellLesson(tab.key, { open, begun, asking, covered: hidden }), [open, begun, asking, hidden]);

  const onEvent = useStable((event: AgentEvent) => {
    dispatch({ type: "event", event });
    switch (event.type) {
      case "ready":
        if (event.plugin_missing) void api.interrupt().catch(() => {});
        if (event.session_id && event.session_id !== tab.session) onSession(tab.key, event.session_id);
        return;
      case "turn_started":
        onBusy(tab.key, true);
        return setMarkSaid("");
      case "turn_ended":
      case "exited": {
        const back = placeOf(place).sent;
        const unheard = event.type === "exited" || (!event.ok && !event.interrupted && back !== null && !heardSince(now.current, back.ms));
        if (back && unheard) void reachedNoTutor(back);
        else if (back) forgetSent();
        return onBusy(tab.key, false);
      }
      case "marked": {
        const { mark, quiet } = event;
        kept.mark(mark);
        if (quiet) return;
        markArrived(mark.id);
        const words = [markWords(mark), passDaySpoken(mark), passWords(mark)].filter(Boolean).join(" ");
        return setMarkSaid((before) => `${before} ${words}`.trim());
      }
      case "unmarked":
        return kept.mark(event.id);
      case "plan_changed":
        return void refreshPlan();
      case "text_delta":
      case "text_done":
      case "text_dropped":
      case "working":
      case "permission":
      case "question":
      case "withdrawn":
      case "notice":
      case "open_task":
      case "closing":
      case "settled":
        return;
    }
  });
  const [batch] = useState(() => wordsBatch((text) => onEvent({ type: "text_delta", text })));

  const interrupt = useStable(() => {
    if (hasTutor) void api.interrupt().catch((problem: unknown) => note(String(problem)));
  });
  const onMark = useStable((mark: Mark) => {
    setAskedMark({ id: mark.id });
    beside.set({ shown: null, lessonFront: false });
    onShowPanel();
  });
  const onDispute = useStable((mark: Mark) => {
    if (!busy) void went(say({ ms: Date.now(), learner: disputeWords(mark), signals: { dispute: mark.id } }), null);
  });
  const answered = (id: string, doing: Promise<void>) =>
    doing.then(
      () => (dispatch({ type: "event", event: { type: "withdrawn", id } }), true),
      (problem: unknown) => (note(String(problem)), false),
    );
  const onDecide = (id: string, decision: Decision) => void answered(id, api.decide(id, decision));
  const onAnswer = (id: string, answers: Answer[]) => {
    dispatch({ type: "sent", turn: { ms: Date.now(), learner: pickedWords(answers), said: "pick" } });
    return answered(id, api.answer(id, answers));
  };

  const command = (name: string): void => {
    switch (name) {
      case "attach":
        return files.pick(front);
      case "symbols":
        return frontBox()?.symbols();
      case "model":
        return toggleMenu(models.id);
      case "stop-reply":
        return replying ? interrupt() : undefined;
      default:
        return beside.command(name);
    }
  };
  const escape = (): boolean => {
    if (panel && beside.toLesson()) return true;
    if (!replying) return inLesson && leaveFocus(box.current, ".line");
    interrupt();
    return true;
  };
  useLayoutEffect(() => {
    handles[tab.key] = {
      event: (event) => {
        if (event.type === "text_delta") return batch.add(event.text);
        batch.flush();
        onEvent(event);
      },
      command,
      note,
      escape,
      drop,
      close: async () => {
        if (hasTutor && session.open) await api.stop().catch((problem: unknown) => note(String(problem)));
      },
      release: () => {
        dispatch({ type: "released" });
        if (sent) comesBack(sent);
      },
    };
  });
  useEffect(
    () => () => {
      batch.drop();
      delete handles[tab.key];
    },
    [],
  );

  const onKey = useStable((event: KeyboardEvent) => {
    const { key, metaKey, ctrlKey, altKey, shiftKey } = event;
    const pressed = metaKey || ctrlKey;
    if (event.defaultPrevented || covered || asking || actionOf(event)) return;
    if (closest(event, "input, textarea, [contenteditable], [popover], .layer, .card")) return;
    const pastes = pressed && !altKey && !shiftKey && key.toLowerCase() === "v";
    const erases = !pressed && key === "Backspace" && holdsWords(frontDraft());
    const enters = !pressed && key === "Enter" && !closest(event, "button, a, summary, [role='button']");
    const types = !pressed && (/^(?:\S|Dead)$/u.test(key) || composing(event));
    if (!pastes && !erases && !enters && !types) return;
    const picked = selectedRange();
    const passage = picked && (types || enters) && view.current?.contains(picked.commonAncestorContainer) ? passageIn(picked) : "";
    if (enters) event.preventDefault();
    if (passage === "") return frontBox()?.focus();
    edit("chat", { quote: passage });
    setSide("chat");
    lineBox.current?.focus();
  });
  useEffect(() => {
    if (!active || !inLesson) return;
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [active, inLesson]);
  const onScroll = () => {
    reading.onScroll();
    if (reading.away && !holdsWords(frontDraft())) leaveFocus(box.current, ".foot .field");
  };
  const toTask = useStable(() => {
    setSide("answer");
    reading.follow();
    answerBox.current?.focus();
  });
  const toAnswer = useStable(() => answerBox.current?.focus());
  const toChat = useStable(() => lineBox.current?.focus());

  const width = fitPanelWidth(shell.panelWidth);
  const room: Record<string, string> = panel ? { "--side-w": `${width}px` } : {};
  const onSource = useStable((source: SourceRef) => void api.source(source.path, folder).then(() => beside.open(source), (problem: unknown) => note(String(problem))));
  const links = { folder, linksOpen: memory.linksOpen, onSource, onNote: note };
  const line = { place, busy, files, onEdit: edit, onSend };
  const takesKeys = active && !covered && !asking && (!inLesson || !reading.away);
  const notices = <Notices notices={session.notices} onDismiss={(text) => dispatch({ type: "dismiss", text })} onStartAgain={(text, usual) => unlessBusy(() => startAgain(text, usual))} onSignIn={() => models.choice?.provider && void signIn(models.choice.provider)} onPickModel={() => toggleMenu(models.id)} />;
  const resting = restingOn(home, plan, folderName(folder));
  const layout = [active && "in-front", panel && "with-panel", expanded && "expanded", expanded && beside.docs.lessonFront && "lesson-front"].filter(Boolean).join(" ");

  return (
    <div className={`session ${layout}`} ref={box} role="tabpanel" aria-labelledby={tabId(tab.key)} aria-hidden={active ? undefined : true} onCopy={onCopyMaths}>
      <main className="surface" style={room} ref={view} onScroll={onScroll}>
        <div className="column" style={room}>
          <section className={`now ${phase}`} ref={section}>
            {phase === "rest" && (
              <Rest on={resting} onStart={startOnNext} onLookAgain={() => void refreshHome()}>
                <Composer ref={lineBox} role="rest" placeholder={resting.can === "start" ? "↩ to start, or say what to work on" : undefined} begins={resting.can === "start"} active={takesKeys} queued={queue.includes("rest")} models={models} {...line} />
                <button type="button" className="quiet-act pick-model" data-drive="pick-model" aria-haspopup="dialog" onClick={() => toggleMenu(models.id)}>{models.name ?? "Choose model"} ▾</button>
                <ModelList {...models} />
                {notices}
              </Rest>
            )}
            {inLesson && (
              <>
                <h1 className="visually-hidden">
                  <Line text={tabTitle(tab)} />
                </h1>
                {turns.map((turn, at) => (
                  <Turn
                    key={turn.ms}
                    turn={turn}
                    last={at === turns.length - 1}
                    open={at === askedAt}
                    writing={turn === live && replying}
                    showQuestion={turns[at - 1]?.posed !== turn.question}
                    onMark={onMark}
                    {...links}
                  />
                ))}
                <p className="visually-hidden" role="status" aria-live="polite" data-role="mark-said">
                  {markSaid}
                </p>
                {notices}
                <Cards cards={session.cards} onDecide={onDecide} onAnswer={onAnswer} />
                <div className={`foot${reading.away ? " away" : ""}${asking ? " asking" : ""}${cardUp ? " has-card" : ""}`} data-side={front} onFocusCapture={(event) => !event.target.closest(".model-list") && setSide(event.target.closest(".for-chat") ? "chat" : "answer")}>
                  {live && !asking && <Working live={live} />}
                  <section className="answer-card" aria-label="The open task" data-role="answer-card" hidden={!cardUp}>
                    {task && (askedAt < 0 || askedAt !== turns.length - 1) && (
                      <div className="asked" data-role="card-question">
                        <Rich text={askOf(task.text)} state="whole" {...links} />
                      </div>
                    )}
                    <p className="asked-short" aria-hidden="true">
                      <Line text={firstWords(askInShort(task?.text ?? ""))} />
                    </p>
                    <Composer
                      key={task?.text}
                      ref={answerBox}
                      role="answer"
                      active={takesKeys && front === "answer"}
                      queued={queue.includes("answer")}
                      memory={memory.control}
                      placeholder={answerLabel(askOf(task?.text ?? "")) ?? "Your answer"}
                      taskMaths={taskMaths}
                      onAcross={toChat}
                      {...line}
                    />
                  </section>
                  <Composer
                    ref={lineBox}
                    role="chat"
                    active={takesKeys && front === "chat"}
                    queued={queue.includes("chat")}
                    placeholder={cardUp ? "Ask or say anything" : undefined}
                    onStop={replying ? interrupt : undefined}
                    hint={asking}
                    onAcross={cardUp ? toAnswer : undefined}
                    models={models}
                    {...line}
                  />
                  <ModelList {...models} />
                </div>
                {cardUp && reading.away && (
                  <p className="to-task">
                    <button type="button" data-drive="to-task" onMouseDown={keepKeys} onClick={toTask}>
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
              <SessionRecord turns={turns} asked={askedMark} busy={busy} onDispute={onDispute} />
            </PlanPanel>
          }
          beside={beside}
          folder={folder}
          width={width}
          onNote={note}
          hidden={memory.covers ? memory.control : null}
          id={active ? "plan-panel" : undefined}
        />
      )}
    </div>
  );
}
