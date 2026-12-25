import { EditorView } from "@codemirror/view";
import { memo, useEffect, useRef, useState, type ComponentProps } from "react";

import { splitAttached, splitQuote, type Card, type LessonTurn, type Live, type Notice } from "../lesson";
import { largeTex } from "../maths";
import { renderPlain } from "../render";
import { askInShort } from "../taskLine";
import type { Answer, Decision, Mark } from "../types";
import { firstWords, markWords, withoutPaths } from "../words";
import { keepKeys } from "./AnswerRow";
import { Line, Rich } from "./Rich";

const TYPING_MS = 2000;
const ONE_FORMULA = /^\$([^$]+)\$$/;

function MarginMark({ marks, onMark }: { marks: Mark[]; onMark: (mark: Mark) => void }) {
  const mark = marks[marks.length - 1];
  const words = marks.map(markWords).join(" ");
  return (
    <button
      type="button"
      className="margin-mark"
      data-mark={mark.mark}
      data-drive="margin-mark"
      aria-label={`${words} Open this session’s record`}
      title={`${words}  Open this session’s record`}
      onMouseDown={keepKeys}
      onClick={() => onMark(mark)}
    />
  );
}

type LearnerProps = { turn: LessonTurn; showQuestion: boolean; onMark: (mark: Mark) => void };

function Learner({ turn, showQuestion, onMark }: LearnerProps) {
  const { learner, marks = [], question } = turn;
  if (learner.trim() === "" || turn.said === "opening") return null;
  const { quote, text } = splitQuote(learner);
  const { text: words, files, working } = splitAttached(text);
  const wrote = words.trim() !== "";
  const formula = ONE_FORMULA.exec(words.trim());
  const mark = marks.at(-1);
  const margin = mark && <MarginMark marks={marks} onMark={onMark} />;
  return (
    <>
      {showQuestion && mark && question && (
        <p className="question">
          <Line text={firstWords(askInShort(question))} />
        </p>
      )}
      {quote && <p className="said-quote" dangerouslySetInnerHTML={{ __html: `“${renderPlain(quote)}”` }} />}
      {wrote && (
        <div className="you-row">
          {margin}
          <div
            className={`you${turn.pick ? " pick" : ""}${mark ? " marked" : ""}`}
            data-mark={mark?.mark}
            dangerouslySetInnerHTML={{ __html: renderPlain(formula ? `$${largeTex(formula[1])}$` : words) }}
          />
        </div>
      )}
      {files.length > 0 && (
        <p className="sent-files" data-role="sent-files">
          {working ? "with your work: " : "with "}
          {files.map((file) => file.split("/").pop()).join(", ")}
        </p>
      )}
      {!wrote && mark && (
        <p className="marked-alone">
          {margin}
        </p>
      )}
    </>
  );
}

type TurnProps = LearnerProps & {
  last: boolean;
  open: boolean;
  writing: boolean;
  divider: boolean;
  task?: string;
} & Pick<ComponentProps<typeof Rich>, "folder" | "linksOpen" | "opensNow" | "onSource" | "onNote" | "place">;

export const Turn = memo(function Turn({ turn, last, open, writing, divider, task, showQuestion, onMark, ...reply }: TurnProps) {
  return (
    <article className={`turn${open ? " open" : ""}${last ? " last" : ""}`} data-ms={turn.ms}>
      {divider && <hr className="sitting-rule" />}
      <Learner turn={turn} showQuestion={showQuestion} onMark={onMark} />
      {turn.tutor.trim() !== "" && (
        <div className="tutor">
          <Rich text={turn.tutor} final={!writing} stopped={turn.interrupted} task={task ?? turn.posed} caret={writing} {...reply} />
        </div>
      )}
      {turn.interrupted && <p className="record quiet stopped">Stopped.</p>}
    </article>
  );
});

export function Working({ live }: { live: Live }) {
  if (live.status === "idle" || (live.status === "writing" && (live.streaming !== "" || live.tutor !== ""))) return null;
  const words = live.status === "working" && live.doing ? live.doing : null;
  return (
    <p className={`working ${live.status}`} role="status" aria-label={words ?? "The tutor is writing"}>
      <span className="cursor" aria-hidden="true" />
      {words && <span className="doing">{words}</span>}
    </p>
  );
}

type NoticesProps = {
  notices: Notice[];
  onDismiss: (text: string) => void;
  onStartAgain: (text: string, atUsualEffort: boolean) => void;
  onSignIn: () => void;
  onPickModel: () => void;
};

type Way = { drive: string; label: string; run: () => void; other?: string };

export function Notices({ notices, onDismiss, onStartAgain, onSignIn, onPickModel }: NoticesProps) {
  const wayOut = ({ kind, text }: Notice): Way | null => {
    switch (kind) {
      case "record_unopened":
        return { drive: "start-again", label: "Start again", run: () => onStartAgain(text, false), other: "Carry on" };
      case "record_unopened_at_effort":
        return { drive: "start-again", label: "Start again at usual effort", run: () => onStartAgain(text, true), other: "Carry on" };
      case "sign_in":
        return { drive: "sign-in", label: "Sign in", run: onSignIn };
      case "model_unavailable":
        return { drive: "pick-model", label: "Pick a model", run: onPickModel };
      default:
        return null;
    }
  };
  if (notices.length === 0) return null;
  return (
    <div className="notices">
      {notices.map((notice) => {
        const way = wayOut(notice);
        const dismiss = (
          <button className="plain" onClick={() => onDismiss(notice.text)}>
            {way?.other ?? "Dismiss"}
          </button>
        );
        return (
          <p key={notice.text} className="record note" role={way || notice.kind === "usage_limit" ? "alert" : "status"}>
            {notice.kind === "model_unavailable" ? notice.text : withoutPaths(notice.text)}
            {way ? (
              <span className="note-acts">
                <button className="plain note-act" data-drive={way.drive} onClick={way.run}>
                  {way.label}
                </button>
                {dismiss}
              </span>
            ) : (
              <> {dismiss}</>
            )}
          </p>
        );
      })}
    </div>
  );
}

let lastKeyAt = -Infinity;
window.addEventListener("keydown", () => (lastKeyAt = performance.now()), true);

function mayTakeKeys(): boolean {
  if (performance.now() - lastKeyAt < TYPING_MS) return false;
  const at = document.activeElement;
  if (!at || at === document.body) return true;
  const line = at.matches(".cm-content") ? EditorView.findFromDOM(at as HTMLElement) : null;
  return line?.state.doc.toString().trim() === "" && !at.closest(".line")?.querySelector(".attached .file");
}

function useFirstChoice() {
  const first = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    if (mayTakeKeys()) first.current?.focus();
  }, []);
  return first;
}

type Decide = (id: string, decision: Decision) => void;
type Reply = (id: string, answers: Answer[]) => Promise<boolean>;

export function Cards({ cards, onDecide, onAnswer }: { cards: Card[]; onDecide: Decide; onAnswer: Reply }) {
  return (
    <>
      {cards.map((card) =>
        card.type === "permission" ? <PermissionCard key={card.id} card={card} onDecide={onDecide} /> : <QuestionCard key={card.id} card={card} onAnswer={onAnswer} />,
      )}
    </>
  );
}

function PermissionCard({ card, onDecide }: { card: Extract<Card, { type: "permission" }>; onDecide: Decide }) {
  const first = useFirstChoice();
  const always = card.always ?? "Always allow";
  return (
    <div className="card" role="group" aria-label={card.title}>
      <p className="record-head">{card.title}</p>
      {card.detail && <p className="card-what">{withoutPaths(card.detail)}</p>}
      {card.exact && <p className="card-detail">{card.exact}</p>}
      <p className="card-acts">
        <button ref={first} className="act" data-drive="allow" onClick={() => onDecide(card.id, "allow_once")}>
          Allow once
        </button>
        <button className="act" onClick={() => onDecide(card.id, "refuse")}>
          Refuse
        </button>
      </p>
      {card.can_always && (
        <p className="card-always">
          <button className="act" data-drive="allow-always" onClick={() => onDecide(card.id, "allow_always")}>
            or {always.charAt(0).toLowerCase() + always.slice(1)}
          </button>
        </p>
      )}
    </div>
  );
}

function QuestionCard({ card, onAnswer }: { card: Extract<Card, { type: "question" }>; onAnswer: Reply }) {
  const first = useFirstChoice();
  const { questions } = card;
  const [picked, setPicked] = useState<string[][]>(() => questions.map(() => []));
  const atOnce = questions.length === 1 && !questions[0].several;
  const going = useRef(false);
  const answer = async (picks: string[][]) => {
    if (going.current) return;
    going.current = true;
    going.current = await onAnswer(card.id, questions.map(({ question }, n) => ({ question, chosen: picks[n] })));
  };
  const choose = (at: number, label: string) => {
    if (atOnce) return answer([[label]]);
    const { several, options } = questions[at];
    const had = picked[at];
    const next = had.includes(label) ? had.filter((each) => each !== label) : several ? options.map((each) => each.label).filter((each) => each === label || had.includes(each)) : [label];
    setPicked(picked.map((each, n) => (n === at ? next : each)));
  };
  return (
    <div className="card" role="group" aria-label="The tutor asks">
      {questions.map((asked, at) => (
        <div key={at} className="card-q">
          <p className="record-head">{asked.header ?? "The tutor asks"}</p>
          <p className="card-question">
            {asked.question}
            {asked.several && <span className="card-several"> Choose any that fit.</span>}
          </p>
          <p className="card-acts">
            {asked.options.map(({ label, description }, n) => (
              <button key={label} ref={at === 0 && n === 0 ? first : undefined} className="act" aria-pressed={atOnce ? undefined : picked[at].includes(label)} title={description ?? undefined} onClick={() => choose(at, label)}>
                {label}
              </button>
            ))}
          </p>
        </div>
      ))}
      {!atOnce && (
        <p className="card-acts">
          <button className="act card-send" data-drive="send-choices" disabled={picked.some((each) => each.length === 0)} onClick={() => answer(picked)}>
            {questions.length > 1 ? "Send your answers" : "Send your answer"}
          </button>
        </p>
      )}
    </div>
  );
}
