import { memo, useEffect, useRef, useState } from "react";

import { askInShort } from "../ask";
import type { LessonTurn } from "../lesson";
import type { Mark } from "../types";
import { firstWords, markWords, passDay, passDaySpoken, passDaysNeeded, passWords } from "../words";
import { Line } from "./Line";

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

type MarkProps = { mark: Mark; asked: boolean; busy: boolean; onDispute: (mark: Mark) => void };

function MarkLine({ mark, asked, busy, onDispute }: MarkProps) {
  const day = passDay(mark);
  const spoken = passDaySpoken(mark);
  const pass = passWords(mark);
  return (
    <p className={`record mark${asked ? " asked" : ""}`} data-mark={mark.mark} data-id={mark.id}>
      {day !== null && <PassDays mark={mark} day={day} />}
      {markWords(mark)}
      {mark.corrected && <span className="record-corrected"> Corrected.</span>}
      {spoken && <span className="visually-hidden"> {spoken}</span>}
      {pass && <span className="record-pass"> {pass}</span>}
      {pass && mark.receipt && (
        <span className="record-receipt" data-role="receipt">
          {" "}
          <Line text={mark.receipt} />
        </span>
      )}
      <span className="mark-acts">
        <button type="button" className="plain mark-act" data-drive="dispute" disabled={busy} title={busy ? "Wait until the tutor finishes" : "Ask the tutor to look at this mark again"} onClick={() => onDispute(mark)}>
          Disagree
        </button>
      </span>
    </p>
  );
}

type Props = { turns: LessonTurn[]; asked: { id: string } | null; busy: boolean; onDispute: (mark: Mark) => void };

export const SessionRecord = memo(function SessionRecord({ turns, asked, busy, onDispute }: Props) {
  const box = useRef<HTMLElement>(null);
  const kept = turns.filter(({ marks = [], closing = [] }) => marks.length + closing.length > 0);

  useEffect(() => {
    if (asked) box.current?.querySelector(`[data-id="${CSS.escape(asked.id)}"]`)?.scrollIntoView({ block: "nearest" });
  }, [asked]);

  return (
    <section className="session-record" aria-label="This session’s record" data-role="session-record" ref={box}>
      <p className="panel-section">This session</p>
      {kept.length === 0 && <p className="panel-note">Marks, and what each answer earns, are kept here as the tutor marks them.</p>}
      {kept.map(({ ms, marks = [], question, closing = [] }) => (
        <div key={ms} className="record-turn">
          {marks.length > 0 && question && (
            <p className="record-for">
              <Line text={firstWords(askInShort(question))} />
            </p>
          )}
          {marks.map((mark) => (
            <MarkLine key={mark.id} mark={mark} asked={asked?.id === mark.id} busy={busy} onDispute={onDispute} />
          ))}
          {closing.length > 0 && (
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
