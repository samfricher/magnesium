import { memo, useEffect, useRef } from "react";

import type { LessonTurn } from "../lesson";
import type { Mark } from "../types";
import { askInShort } from "../taskLine";
import { firstWords } from "../words";
import { Closing, Marks, PlanChange } from "./Conversation";
import { Line } from "./Rich";

type Props = {
  turns: LessonTurn[];
  asked: string | null;
  onDispute: (mark: Mark) => void;
  onStrike: (marks: Mark[], struck: boolean) => void;
};

export const SessionRecord = memo(function SessionRecord({ turns, asked, onDispute, onStrike }: Props) {
  const box = useRef<HTMLElement>(null);
  const kept = turns.filter((turn) => (turn.marks?.length ?? 0) > 0 || (turn.closing?.length ?? 0) > 0 || (turn.change?.changes.length ?? 0) > 0);

  useEffect(() => {
    if (!asked) return;
    box.current?.querySelector<HTMLElement>(`[data-id="${CSS.escape(asked)}"]`)?.scrollIntoView({ block: "nearest" });
  }, [asked]);

  return (
    <section className="session-record" aria-label="This session’s record" data-role="session-record" ref={box}>
      <p className="panel-section">This session</p>
      {kept.length === 0 ? (
        <p className="panel-note">Marks, and what each answer earns, are kept here as the tutor marks them.</p>
      ) : (
        kept.map((turn) => (
          <div key={turn.ms} className="record-turn">
            {(turn.marks?.length ?? 0) > 0 && (
              <>
                {turn.question && (
                  <p className="record-for">
                    <Line text={firstWords(askInShort(turn.question))} />
                  </p>
                )}
                <Marks marks={turn.marks!} onDispute={onDispute} onStrike={onStrike} at={asked} />
              </>
            )}
            {turn.change && <PlanChange change={turn.change} />}
            {turn.closing && <Closing lines={turn.closing} />}
          </div>
        ))
      )}
    </section>
  );
});
