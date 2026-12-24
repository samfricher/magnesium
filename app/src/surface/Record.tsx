import { memo, useEffect, useRef, useState } from "react";

import type { LessonTurn } from "../lesson";
import { askInShort } from "../taskLine";
import type { Mark } from "../types";
import { firstWords, markWords, passDay, passDaySpoken, passDaysNeeded, passWords, type PlanDiff } from "../words";
import { NotAnswer, type Strike } from "./Conversation";
import { Line } from "./Rich";

const arrived = new Set<string>();
const filled = new Set<string>();

export const markArrived = (id: string): void => void arrived.add(id);

function PassDays({ mark, day }: { mark: Mark; day: number }) {
  const [fresh] = useState(() => arrived.has(mark.id) && !filled.has(mark.id));
  useEffect(() => void filled.add(mark.id), [mark.id]);
  return (
    <span className="pass-days inline" aria-hidden="true" data-role="pass-days" data-day={day}>
      {Array.from({ length: passDaysNeeded(mark) }, (_, n) => n + 1).map((at) => (
        <span key={at} className={`pass-day${at <= day ? " earned" : ""}${at === day && fresh ? " arriving" : ""}`} />
      ))}
    </span>
  );
}

type MarkProps = { mark: Mark; asked: boolean; onDispute: (mark: Mark) => void; onStrike: Strike };

function MarkLine({ mark, asked, onDispute, onStrike }: MarkProps) {
  const struck = mark.struck === true;
  const day = struck ? null : passDay(mark);
  const spoken = struck ? null : passDaySpoken(mark);
  const pass = struck ? null : passWords(mark);
  return (
    <p className={`record mark${asked ? " asked" : ""}${struck ? " struck" : ""}`} data-mark={mark.mark} data-id={mark.id}>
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
      {mark.record && (
        <span className="mark-acts">
          {!struck && (
            <button type="button" className="plain mark-act" data-drive="dispute" title="Ask the tutor to look at this mark again" onClick={() => onDispute(mark)}>
              Disagree
            </button>
          )}
          <NotAnswer marks={[mark]} onStrike={onStrike} says />
        </span>
      )}
    </p>
  );
}

function PlanChange({ change }: { change: PlanDiff }) {
  const rows = new Map<string, string>();
  for (const { what, detail, route } of change.changes) {
    const before = rows.get(what);
    if (!route) rows.set(what, before === undefined ? detail : `${before}, ${detail.replace(/^now /, "")}`);
  }
  if (rows.size === 0) return null;
  return (
    <div className="record plan" data-role="plan-change">
      <p className="record-head">The plan changed</p>
      <dl>
        {[...rows].map(([what, detail]) => (
          <div key={what}>
            <dt>
              <Line text={what} />
            </dt>
            <dd>
              <Line text={detail} />
            </dd>
          </div>
        ))}
      </dl>
    </div>
  );
}

type Props = { turns: LessonTurn[]; asked: string | null; onDispute: (mark: Mark) => void; onStrike: Strike };

export const SessionRecord = memo(function SessionRecord({ turns, asked, onDispute, onStrike }: Props) {
  const box = useRef<HTMLElement>(null);
  const kept = turns.filter(({ marks, closing, change }) => [marks, closing, change?.changes].some((each) => each && each.length > 0));

  useEffect(() => {
    if (asked) box.current?.querySelector(`[data-id="${CSS.escape(asked)}"]`)?.scrollIntoView({ block: "nearest" });
  }, [asked]);

  return (
    <section className="session-record" aria-label="This session’s record" data-role="session-record" ref={box}>
      <p className="panel-section">This session</p>
      {kept.length === 0 && <p className="panel-note">Marks, and what each answer earns, are kept here as the tutor marks them.</p>}
      {kept.map(({ ms, marks = [], question, change, closing }) => (
        <div key={ms} className="record-turn">
          {marks.length > 0 && question && (
            <p className="record-for">
              <Line text={firstWords(askInShort(question))} />
            </p>
          )}
          {marks.map((mark) => (
            <MarkLine key={mark.id} mark={mark} asked={asked === mark.id} onDispute={onDispute} onStrike={onStrike} />
          ))}
          {change && <PlanChange change={change} />}
          {closing && (
            <div className="record closing" data-role="closing">
              {closing.map((line) => (
                <p key={line}>
                  <Line text={line} />
                </p>
              ))}
            </div>
          )}
        </div>
      ))}
    </section>
  );
});
