import { memo, useEffect, useRef, useState } from "react";

import { asksForHelp } from "../help";
import { asShown, opening, splitAttached, splitQuote, type Card, type LessonTurn, type Live, type Notice } from "../lesson";
import { largeTex } from "../maths";
import { renderPlain } from "../render";
import type { SourceRef } from "../sources";
import { askInShort } from "../taskLine";
import type { Answer, Decision, Mark } from "../types";
import { firstWords, markWords, passDay, passDaySpoken, passDaysNeeded, passWords, withoutPaths, type PlanDiff } from "../words";
import { boxOf } from "../lineBox";
import { Line, Rich } from "./Rich";

const ONE_FORMULA = /^\$([^$]+)\$$/;

function Said({ text, className, mark }: { text: string; className: string; mark?: Mark | null }) {
  const alone = ONE_FORMULA.exec(text.trim());
  const shown = alone ? "$" + largeTex(alone[1]) + "$" : text;
  return <div className={mark ? `${className} marked` : className} data-mark={mark?.mark} dangerouslySetInnerHTML={{ __html: renderPlain(shown) }} />;
}

const MARK_GLYPH: Record<string, string> = { right: "right", partly: "partly", wrong: "wrong", declined: "declined" };

type Strike = (marks: Mark[], struck: boolean) => void;

const allStruck = (marks: Mark[]) => marks.length > 0 && marks.every((mark) => mark.struck);

const NOT_COUNTED = "Not counted as an answer";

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
        onMouseDown={(event) => event.preventDefault()}
        onClick={() => onStrike(recorded, !struck)}
      >
        {struck ? "Put it back" : "Not an answer"}
      </button>
    </span>
  );
}

function MarginMark({ marks, onMark }: { marks: Mark[]; onMark?: (mark: Mark) => void }) {
  const mark = marks[marks.length - 1];
  const words = `${allStruck(marks) ? "Not counted: " : ""}${marks.map((each) => markWords(each)).join(" ")}`;
  return (
    <button
      type="button"
      className={`margin-mark${allStruck(marks) ? " struck" : ""}`}
      data-mark={MARK_GLYPH[mark.mark] ?? "other"}
      data-role="margin-mark"
      data-drive="margin-mark"
      aria-label={`${words} Open this session’s record`}
      title={`${words}${onMark ? "  Open this session’s record" : ""}`}
      onMouseDown={(event) => event.preventDefault()}
      onClick={() => onMark?.(mark)}
    />
  );
}

function Sent({ files, working }: { files: string[]; working: boolean }) {
  if (files.length === 0) return null;
  return (
    <p className="sent-files" data-role="sent-files">
      {working ? "with your work: " : "with "}
      {files.map((file) => file.split("/").pop()).join(", ")}
    </p>
  );
}

const arrived = new Set<string>();
const filled = new Set<string>();

export function markArrived(id: string): void {
  arrived.add(id);
}

function PassDays({ mark, day }: { mark: Mark; day: number }) {
  const [fresh] = useState(() => arrived.has(mark.id) && !filled.has(mark.id));
  useEffect(() => {
    filled.add(mark.id);
  }, [mark.id]);
  return (
    <span className="pass-days inline" aria-hidden="true" data-role="pass-days" data-day={day}>
      {Array.from({ length: passDaysNeeded(mark) }, (_, at) => at + 1).map((at) => (
        <span key={at} className={at < day ? "pass-day earned" : at === day ? (fresh ? "pass-day earned arriving" : "pass-day earned") : "pass-day"} />
      ))}
    </span>
  );
}

export function Marks({ marks, onDispute, onStrike, at }: { marks: Mark[]; onDispute?: (mark: Mark) => void; onStrike?: Strike; at?: string | null }) {
  return (
    <>
      {marks.map((mark) => {
        const struck = mark.struck === true;
        const day = struck ? null : passDay(mark);
        const spoken = struck ? null : passDaySpoken(mark);
        const pass = struck ? null : passWords(mark);
        return (
          <p key={mark.id} className={`record mark${at === mark.id ? " asked" : ""}${struck ? " struck" : ""}`} data-mark={mark.mark} data-id={mark.id}>
            {day !== null && <PassDays mark={mark} day={day} />}
            {struck ? <s>{markWords(mark)}</s> : markWords(mark)}
            {mark.corrected && <span className="record-corrected"> Corrected.</span>}
            {spoken && <span className="visually-hidden"> {spoken}</span>}
            {pass && <span className="record-pass"> {pass}</span>}
            {pass && mark.receipt && (
              <span className="record-receipt" data-role="receipt">
                {" "}
                <Line text={mark.receipt} />
              </span>
            )}
            {mark.record && (onDispute || onStrike) && (
              <span className="mark-acts">
                {onDispute && !struck && (
                  <button type="button" className="plain mark-act" data-drive="dispute" title="Ask the tutor to look at this mark again" onClick={() => onDispute(mark)}>
                    Disagree
                  </button>
                )}
                {onStrike && <NotAnswer marks={[mark]} onStrike={onStrike} says />}
              </span>
            )}
          </p>
        );
      })}
    </>
  );
}

export function Closing({ lines }: { lines: string[] }) {
  return (
    <div className="record closing" data-role="closing">
      {lines.map((line) => (
        <p key={line}>
          <Line text={line} />
        </p>
      ))}
    </div>
  );
}

function byThing(changes: PlanDiff["changes"]): { what: string; detail: string }[] {
  const rows: { what: string; detail: string }[] = [];
  for (const each of changes) {
    const row = rows.find((other) => other.what === each.what);
    if (row) row.detail = `${row.detail}, ${each.detail.replace(/^now /, "")}`;
    else rows.push({ what: each.what, detail: each.detail });
  }
  return rows;
}

function namesOf(rows: { what: string }[]): string {
  const names = rows.map((row) => row.what);
  return names.length <= 1 ? (names[0] ?? "") : `${names.slice(0, -1).join(", ")} and ${names[names.length - 1]}`;
}

export function PlanChange({ change, brief, planKey }: { change: PlanDiff; brief?: boolean; planKey?: string | null }) {
  const shown = byThing(change.changes.filter((each) => !each.route));
  if (shown.length === 0) return null;
  if (brief) {
    return (
      <p className="record plan-brief" data-role="plan-change">
        <Line text={`The plan changed: ${namesOf(shown)}.`} />
      </p>
    );
  }
  return (
    <div className="record plan" data-role="plan-change">
      <p className="record-head">The plan changed</p>
      <dl>
        {shown.map((each, at) => (
          <div key={at}>
            <dt>
              <Line text={each.what} />
            </dt>
            <dd>
              <Line text={each.detail} />
            </dd>
          </div>
        ))}
      </dl>
      {planKey && <p className="record-keys">{planKey} the whole plan</p>}
    </div>
  );
}

function Learner({ turn, showQuestion, onMark, onStrike }: { turn: LessonTurn; showQuestion: boolean; onMark?: (mark: Mark) => void; onStrike?: Strike }) {
  const text = turn.learner;
  if (text.trim() === "") return null;
  if (turn.said === "opening" || opening(text)) return null;
  const shown = asShown(turn);
  const quoted = splitQuote(shown.text);
  const attached = splitAttached(quoted.text);
  const words = attached.text;
  const tag = shown.signals.confidence;
  const marks = turn.marks ?? [];
  const notAnswer = onStrike && marks.some((mark) => mark.record) ? <NotAnswer marks={marks} onStrike={onStrike} says={!tag} /> : null;
  const said = tag && allStruck(marks.filter((mark) => mark.record)) ? `${tag}, ${NOT_COUNTED.toLowerCase()}` : tag;
  const quiet = turn.pick || turn.said === "help" || (turn.said === undefined && asksForHelp(text));
  return (
    <>
      {showQuestion && marks.length > 0 && turn.question && (
        <p className="question">
          <Line text={firstWords(askInShort(turn.question))} />
        </p>
      )}
      {quoted.quote && <p className="said-quote" dangerouslySetInnerHTML={{ __html: `“${renderPlain(quoted.quote)}”` }} />}
      {words.trim() !== "" && (
        <div className={tag ? "you-row tagged" : "you-row"}>
          {marks.length > 0 && <MarginMark marks={marks} onMark={onMark} />}
          <Said text={words} className={`you${quiet ? (turn.pick ? " pick" : " help") : ""}`} mark={marks[marks.length - 1] ?? null} />
          {notAnswer}
        </div>
      )}
      {tag && words.trim() !== "" && (
        <span className="said-sure" data-role="said-how">
          {said}
        </span>
      )}
      <Sent files={attached.files} working={attached.working} />
      {tag && words.trim() === "" && (
        <span className="said-sure" data-role="said-how">
          {said}
        </span>
      )}
      {marks.length > 0 && words.trim() === "" && (
        <p className="marked-alone">
          <MarginMark marks={marks} onMark={onMark} />
          {notAnswer}
        </p>
      )}
    </>
  );
}

type TurnProps = {
  turn: LessonTurn;
  first: boolean;
  last: boolean;
  open: boolean;
  linksOpen: boolean;
  opensNow?: (path: string) => boolean;
  writing: boolean;
  divider: boolean;
  task?: string;
  showQuestion: boolean;
  onSource: (source: SourceRef, from?: HTMLElement) => void;
  onNote: (text: string) => void;
  onMark?: (mark: Mark) => void;
  onStrike?: Strike;
  waiting?: boolean;
};

export const Turn = memo(function Turn({ turn, first, last, open, linksOpen, opensNow, writing, divider, task, showQuestion, onSource, onNote, onMark, onStrike, waiting }: TurnProps) {
  const reply = turn.tutor;
  return (
    <article className={`turn${open ? " open" : ""}${first ? " first" : ""}${last ? " last" : ""}`} data-ms={turn.ms}>
      {divider && <hr className="sitting-rule" />}
      <Learner turn={turn} showQuestion={showQuestion} onMark={onMark} onStrike={onStrike} />
      {waiting && (
        <p className="record quiet" data-role="held">
          goes when the tutor finishes
        </p>
      )}
      {turn.step && (
        <h2 className="step-head visually-hidden" data-role="step-head">
          {`Step ${turn.step.n} of ${turn.step.of}: `}
          <Line text={turn.step.name} />
        </h2>
      )}
      {reply.trim() !== "" && (
        <div className="tutor">
          <Rich text={reply} final={!writing} stopped={turn.interrupted} linksOpen={linksOpen} opensNow={opensNow} onSource={onSource} onNote={onNote} task={task ?? turn.posed} caret={writing} />
        </div>
      )}
      {turn.interrupted && <p className="record quiet stopped">Stopped.</p>}
    </article>
  );
});

export function Working({ live }: { live: Live }) {
  if (live.status === "idle" || (live.status === "writing" && (live.streaming !== "" || live.done.length > 0))) return null;
  const words = live.status === "working" && live.doing ? live.doing : null;
  return (
    <p className={`working ${live.status}`} role="status" aria-label={words ?? "The tutor is writing"}>
      <span className="cursor" aria-hidden="true" />
      {words && <span className="doing">{words}</span>}
    </p>
  );
}

export function Notices({
  notices,
  onDismiss,
  onStartAgain,
  onSignIn,
  onPickModel,
}: {
  notices: Notice[];
  onDismiss: (text: string) => void;
  onStartAgain?: (text: string, atUsualEffort: boolean) => void;
  onSignIn?: () => void;
  onPickModel?: () => void;
}) {
  if (notices.length === 0) return null;
  return (
    <div className="notices">
      {notices.map((notice) =>
        (notice.kind === "record_unopened" || notice.kind === "record_unopened_at_effort") && onStartAgain ? (
          <p key={notice.text} className="record note" role="alert">
            {withoutPaths(notice.text)}
            <span className="note-acts">
              <button className="plain note-act" data-drive="start-again" onClick={() => onStartAgain(notice.text, notice.kind === "record_unopened_at_effort")}>
                {notice.kind === "record_unopened_at_effort" ? "Start again at usual effort" : "Start again"}
              </button>
              <button className="plain" onClick={() => onDismiss(notice.text)}>
                Carry on
              </button>
            </span>
          </p>
        ) : notice.kind === "sign_in" && onSignIn ? (
          <p key={notice.text} className="record note" role="alert">
            {withoutPaths(notice.text)}
            <span className="note-acts">
              <button className="plain note-act" data-drive="sign-in" onClick={onSignIn}>
                Sign in
              </button>
              <button className="plain" onClick={() => onDismiss(notice.text)}>
                Dismiss
              </button>
            </span>
          </p>
        ) : notice.kind === "model_unavailable" && onPickModel ? (
          <p key={notice.text} className="record note" role="alert">
            {notice.text}
            <span className="note-acts">
              <button className="plain note-act" data-drive="pick-model" onClick={onPickModel}>
                Pick a model
              </button>
              <button className="plain" onClick={() => onDismiss(notice.text)}>
                Dismiss
              </button>
            </span>
          </p>
        ) : (
          <p key={notice.text} className="record note" role={notice.kind === "usage_limit" || notice.kind === "sign_in" ? "alert" : "status"}>
            {withoutPaths(notice.text)}{" "}
            <button className="plain" onClick={() => onDismiss(notice.text)}>
              Dismiss
            </button>
          </p>
        ),
      )}
    </div>
  );
}

const TYPING_MS = 2000;
let lastKeyAt = -Infinity;
if (typeof window !== "undefined") window.addEventListener("keydown", () => (lastKeyAt = performance.now()), true);

function mayTakeKeys(): boolean {
  if (performance.now() - lastKeyAt < TYPING_MS) return false;
  const at = document.activeElement;
  if (!at || at === document.body) return true;
  const line = at instanceof HTMLElement && (at.dataset.drive === "composer" || at.dataset.drive === "answer") ? boxOf(at) : null;
  if (!line) return false;
  return line.value().trim() === "" && !at.closest(".line")?.querySelector(".attached .file");
}

function useFirstChoice() {
  const first = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    if (mayTakeKeys()) first.current?.focus();
  }, []);
  return first;
}

export function Cards(props: { cards: Card[]; onDecide: (id: string, decision: Decision) => void; onAnswer: (id: string, answers: Answer[]) => void }) {
  return (
    <>
      {props.cards.map((card) =>
        card.kind === "permission" ? (
          <PermissionCard key={card.id} card={card} onDecide={props.onDecide} />
        ) : (
          <QuestionCard key={card.id} card={card} onAnswer={props.onAnswer} />
        ),
      )}
    </>
  );
}

function PermissionCard({ card, onDecide }: { card: Extract<Card, { kind: "permission" }>; onDecide: (id: string, decision: Decision) => void }) {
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
      {card.canAlways && (
        <p className="card-always">
          <button className="act" data-drive="allow-always" onClick={() => onDecide(card.id, "allow_always")}>
            or {always.charAt(0).toLowerCase() + always.slice(1)}
          </button>
        </p>
      )}
    </div>
  );
}

function QuestionCard({ card, onAnswer }: { card: Extract<Card, { kind: "question" }>; onAnswer: (id: string, answers: Answer[]) => void }) {
  const first = useFirstChoice();
  return (
    <div className="card" role="group" aria-label="The tutor asks">
      {card.questions.map((question, index) => (
        <div key={index} className="card-q">
          <p className="record-head">{question.header ?? "The tutor asks"}</p>
          <p className="card-question">{question.question}</p>
          <p className="card-acts">
            {question.options.map((option, n) => (
              <button
                key={option.label}
                ref={index === 0 && n === 0 ? first : undefined}
                className="act"
                title={option.description ?? undefined}
                onClick={() => onAnswer(card.id, card.questions.map((q, i) => ({ question: q.question, chosen: i === index ? [option.label] : [] })))}
              >
                {option.label}
              </button>
            ))}
          </p>
        </div>
      ))}
    </div>
  );
}
