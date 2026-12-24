import { memo, useEffect, useRef, type ComponentProps } from "react";

import { opening, splitAttached, splitQuote, type Card, type LessonTurn, type Live, type Notice } from "../lesson";
import { boxOf } from "../lineBox";
import { largeTex } from "../maths";
import { renderPlain } from "../render";
import { askInShort } from "../taskLine";
import type { Answer, Decision, Mark } from "../types";
import { firstWords, markWords, withoutPaths } from "../words";
import { Line, Rich } from "./Rich";

const TYPING_MS = 2000;
const ONE_FORMULA = /^\$([^$]+)\$$/;
const NOT_COUNTED = "Not counted as an answer";

export type Strike = (marks: Mark[], struck: boolean) => void;

const allStruck = (marks: Mark[]) => marks.length > 0 && marks.every((mark) => mark.struck);
const keepKeys = (event: React.MouseEvent) => event.preventDefault();

export function NotAnswer({ marks, onStrike, says }: { marks: Mark[]; onStrike: Strike; says?: boolean }) {
  const recorded = marks.filter((mark) => mark.record);
  if (recorded.length === 0) return null;
  const struck = allStruck(recorded);
  return (
    <span className={`not-answer${struck ? " struck" : ""}`} data-role="not-answer">
      {struck && says && <span className="not-answer-said">{NOT_COUNTED}</span>}
      <button
        type="button"
        className="plain mark-act"
        data-drive={struck ? "put-back" : "not-answer"}
        title={struck ? "Count the mark again" : "Take the mark out of your record. You can put it back"}
        onMouseDown={keepKeys}
        onClick={() => onStrike(recorded, !struck)}
      >
        {struck ? "Put it back" : "Not an answer"}
      </button>
    </span>
  );
}

function MarginMark({ marks, onMark }: { marks: Mark[]; onMark: (mark: Mark) => void }) {
  const mark = marks[marks.length - 1];
  const struck = allStruck(marks);
  const words = `${struck ? "Not counted: " : ""}${marks.map(markWords).join(" ")}`;
  return (
    <button
      type="button"
      className={`margin-mark${struck ? " struck" : ""}`}
      data-mark={mark.mark}
      data-role="margin-mark"
      data-drive="margin-mark"
      aria-label={`${words} Open this session’s record`}
      title={`${words}  Open this session’s record`}
      onMouseDown={keepKeys}
      onClick={() => onMark(mark)}
    />
  );
}

type LearnerProps = { turn: LessonTurn; showQuestion: boolean; onMark: (mark: Mark) => void; onStrike: Strike };

function Learner({ turn, showQuestion, onMark, onStrike }: LearnerProps) {
  const { learner, marks = [], question } = turn;
  if (learner.trim() === "" || turn.said === "opening" || opening(learner)) return null;
  const { quote, text } = splitQuote(learner);
  const { text: words, files, working } = splitAttached(text);
  const wrote = words.trim() !== "";
  const formula = ONE_FORMULA.exec(words.trim());
  const sure = turn.signals?.confidence;
  const mark = marks.at(-1);
  const margin = mark && <MarginMark marks={marks} onMark={onMark} />;
  const notAnswer = <NotAnswer marks={marks} onStrike={onStrike} says={!sure} />;
  const saidHow = sure && (
    <span className="said-sure" data-role="said-how">
      {allStruck(marks.filter((each) => each.record)) ? `${sure}, ${NOT_COUNTED.toLowerCase()}` : sure}
    </span>
  );
  return (
    <>
      {showQuestion && mark && question && (
        <p className="question">
          <Line text={firstWords(askInShort(question))} />
        </p>
      )}
      {quote && <p className="said-quote" dangerouslySetInnerHTML={{ __html: `“${renderPlain(quote)}”` }} />}
      {wrote && (
        <div className={sure ? "you-row tagged" : "you-row"}>
          {margin}
          <div
            className={`you${turn.pick ? " pick" : turn.said === "help" ? " help" : ""}${mark ? " marked" : ""}`}
            data-mark={mark?.mark}
            dangerouslySetInnerHTML={{ __html: renderPlain(formula ? `$${largeTex(formula[1])}$` : words) }}
          />
          {notAnswer}
        </div>
      )}
      {wrote && saidHow}
      {files.length > 0 && (
        <p className="sent-files" data-role="sent-files">
          {working ? "with your work: " : "with "}
          {files.map((file) => file.split("/").pop()).join(", ")}
        </p>
      )}
      {!wrote && saidHow}
      {!wrote && mark && (
        <p className="marked-alone">
          {margin}
          {notAnswer}
        </p>
      )}
    </>
  );
}

type TurnProps = LearnerProps & {
  first: boolean;
  last: boolean;
  open: boolean;
  writing: boolean;
  divider: boolean;
  task?: string;
} & Pick<ComponentProps<typeof Rich>, "linksOpen" | "opensNow" | "onSource" | "onNote" | "place">;

export const Turn = memo(function Turn({ turn, first, last, open, writing, divider, task, showQuestion, onMark, onStrike, ...reply }: TurnProps) {
  return (
    <article className={`turn${open ? " open" : ""}${first ? " first" : ""}${last ? " last" : ""}`} data-ms={turn.ms}>
      {divider && <hr className="sitting-rule" />}
      <Learner turn={turn} showQuestion={showQuestion} onMark={onMark} onStrike={onStrike} />
      {turn.step && (
        <h2 className="step-head visually-hidden" data-role="step-head">
          {`Step ${turn.step.n} of ${turn.step.of}: `}
          <Line text={turn.step.name} />
        </h2>
      )}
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
  return boxOf(at)?.value().trim() === "" && !at.closest(".line")?.querySelector(".attached .file");
}

function useFirstChoice() {
  const first = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    if (mayTakeKeys()) first.current?.focus();
  }, []);
  return first;
}

type Decide = (id: string, decision: Decision) => void;
type Reply = (id: string, answers: Answer[]) => void;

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
  const choose = (at: number, label: string) => onAnswer(card.id, card.questions.map(({ question }, n) => ({ question, chosen: n === at ? [label] : [] })));
  return (
    <div className="card" role="group" aria-label="The tutor asks">
      {card.questions.map((asked, at) => (
        <div key={at} className="card-q">
          <p className="record-head">{asked.header ?? "The tutor asks"}</p>
          <p className="card-question">{asked.question}</p>
          <p className="card-acts">
            {asked.options.map(({ label, description }, n) => (
              <button key={label} ref={at === 0 && n === 0 ? first : undefined} className="act" title={description ?? undefined} onClick={() => choose(at, label)}>
                {label}
              </button>
            ))}
          </p>
        </div>
      ))}
    </div>
  );
}
