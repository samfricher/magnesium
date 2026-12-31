import { memo, useEffect, useRef, useState, type ComponentProps } from "react";

import { askInShort } from "../ask";
import { splitAttached, splitQuote, type Card, type LessonTurn, type Live, type Notice } from "../lesson";
import { largeTex } from "../maths";
import { renderPlain } from "../render";
import type { Answer, Decision, Mark, Question } from "../types";
import { firstWords, markWords, withoutPaths } from "../words";
import { Line } from "./Line";
import { keepKeys } from "./MemorySwitch";
import { Rich } from "./Rich";

const TYPING_MS = 2000;
const ONE_FORMULA = /^\$([^$]+)\$$/;

function MarginMark({ mark, marks, onMark }: { mark: Mark; marks: Mark[]; onMark: (mark: Mark) => void }) {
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
  const margin = mark && <MarginMark mark={mark} marks={marks} onMark={onMark} />;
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
            className={`you${turn.said === "pick" ? " pick" : ""}${mark ? " marked" : ""}`}
            data-mark={mark?.mark}
            dangerouslySetInnerHTML={{ __html: renderPlain(formula?.[1] ? `$${largeTex(formula[1])}$` : words) }}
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

type TurnProps = LearnerProps & { last: boolean; open: boolean; writing: boolean } & Pick<ComponentProps<typeof Rich>, "folder" | "linksOpen" | "onSource" | "onNote">;

export const Turn = memo(function Turn({ turn, last, open, writing, showQuestion, onMark, ...reply }: TurnProps) {
  return (
    <article className={`turn${open ? " open" : ""}${last ? " last" : ""}`} data-ms={turn.ms}>
      {turn.said === "opening" && <hr className="sitting-rule" />}
      <Learner turn={turn} showQuestion={showQuestion} onMark={onMark} />
      {turn.tutor.trim() !== "" && (
        <div className="tutor">
          <Rich text={turn.tutor} state={writing ? "writing" : turn.interrupted ? "stopped" : "whole"} asks={turn.posed !== undefined} {...reply} />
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

type WayOut = { drive: string; label: string; run: () => void };

export function Notices({ notices, onDismiss, onStartAgain, onSignIn, onPickModel }: NoticesProps) {
  const wayOut = ({ kind, text }: Notice): WayOut | null => {
    switch (kind) {
      case "record_unopened":
        return { drive: "start-again", label: "Start again", run: () => onStartAgain(text, false) };
      case "record_unopened_at_effort":
        return { drive: "start-again", label: "Start again at usual effort", run: () => onStartAgain(text, true) };
      case "sign_in":
        return { drive: "sign-in", label: "Sign in", run: onSignIn };
      case "model_unavailable":
        return { drive: "pick-model", label: "Pick a model", run: onPickModel };
      case "usage_limit":
      case "retry":
      case "turn":
      case "other":
        return null;
    }
  };
  if (notices.length === 0) return null;
  return (
    <div className="notices">
      {notices.map((notice) => {
        const way = wayOut(notice);
        return (
          <p key={notice.text} className="record note" role={way || notice.kind === "usage_limit" ? "alert" : "status"}>
            {notice.kind === "model_unavailable" ? notice.text : withoutPaths(notice.text)}
            <span className="note-acts">
              {way && (
                <button type="button" className="plain note-act" data-drive={way.drive} onClick={way.run}>
                  {way.label}
                </button>
              )}
              <button type="button" className="plain" onClick={() => onDismiss(notice.text)}>
                {way?.drive === "start-again" ? "Carry on" : "Dismiss"}
              </button>
            </span>
          </p>
        );
      })}
    </div>
  );
}

let lastKeyAt = -Infinity;
window.addEventListener("keydown", () => (lastKeyAt = performance.now()), true);

function useFirstChoice() {
  const first = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    const at = document.activeElement;
    const writing = performance.now() - lastKeyAt < TYPING_MS || at?.closest(".line")?.querySelector(".send.ready");
    if (!writing && (!at || at === document.body || at.matches(".cm-content"))) first.current?.focus();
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
  return (
    <div className="card" role="group" aria-label={card.title}>
      <p className="record-head">{card.title}</p>
      {card.detail && <p className="card-what">{withoutPaths(card.detail)}</p>}
      {card.exact && <p className="card-detail">{card.exact}</p>}
      <p className="card-acts">
        <button ref={first} type="button" tabIndex={0} className="act" data-drive="allow" onClick={() => onDecide(card.id, "allow_once")}>
          Allow once
        </button>
        <button type="button" tabIndex={0} className="act" onClick={() => onDecide(card.id, "refuse")}>
          Refuse
        </button>
      </p>
      {card.always && (
        <p className="card-always">
          <button type="button" tabIndex={0} className="act" data-drive="allow-always" onClick={() => onDecide(card.id, "allow_always")}>
            or {card.always.charAt(0).toLowerCase() + card.always.slice(1)}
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
  const atOnce = questions.length === 1 && questions[0]?.several === false;
  const going = useRef(false);
  const answer = async (picks: string[][]) => {
    if (going.current) return;
    going.current = true;
    going.current = await onAnswer(card.id, questions.map(({ question }, n) => ({ question, chosen: picks[n] ?? [] })));
  };
  const choose = ({ several, options }: Question, at: number, label: string) => {
    if (atOnce) return answer([[label]]);
    const toggled = (had: string[]) => options.map((each) => each.label).filter((each) => had.includes(each) !== (each === label));
    setPicked(picked.map((had, n) => (n !== at ? had : several ? toggled(had) : [label])));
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
              <button key={label} ref={at === 0 && n === 0 ? first : undefined} type="button" className="act" aria-pressed={atOnce ? undefined : picked[at]?.includes(label)} title={description ?? undefined} onClick={() => choose(asked, at, label)}>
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
