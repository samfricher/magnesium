import { createContext, useContext, useEffect, useRef, useState } from "react";

import { answerOf, MARKS_SHOWN, marksOn, onStruck, tellStruck, withOthers, type ItemMark } from "../itemMarks";
import type { Core, Mark } from "../types";
import { markWords, shortDay } from "../words";

export type MarksPlace = { api: Core; folder: string; onNote: (note: string) => void };

export const MarksHere = createContext<MarksPlace | null>(null);

function MarkRow({ mark, others, onStrike }: ItemMark & { onStrike: (mark: Mark, struck: boolean) => void }) {
  const struck = mark.struck === true;
  const beside = withOthers(others);
  return (
    <div role="listitem" className={`mg-row map-mark${struck ? " struck" : ""}`} data-role="item-mark">
      <span className="mg-row-name">
        <span className="map-mark-words">{markWords(mark)}</span> <span className="map-mark-day">{shortDay(mark.at)}</span>
        {struck && <span className="map-mark-said"> Not an answer</span>}
      </span>
      <span className="mg-row-end">
        <button
          type="button"
          className="mg-act"
          data-drive={struck ? "item-put-back" : "item-not-answer"}
          title={`${struck ? "Count the mark again" : "Take the mark out of your record. You can put it back"}${beside ? `, ${beside}` : ""}`}
          onClick={() => onStrike(mark, !struck)}
        >
          {struck ? "Put it back" : "Not an answer"}
        </button>
      </span>
    </div>
  );
}

export function ItemMarks({ item }: { item: string }) {
  const here = useContext(MarksHere);
  const [marks, setMarks] = useState<Mark[] | null>(null);
  const [all, setAll] = useState(false);
  const striking = useRef(false);
  const folder = here?.folder ?? "";
  useEffect(() => {
    let alive = true;
    void here?.api.marks(folder).then((found) => alive && setMarks(found), () => undefined);
    const stop = onStruck(folder, (struck) => struck.marks && setMarks(struck.marks));
    return () => {
      alive = false;
      stop();
    };
  }, [here?.api, folder]);
  const rows = marks ? marksOn(item, marks) : [];
  if (!here || rows.length === 0) return null;
  const strike = async (mark: Mark, struck: boolean) => {
    if (striking.current) return;
    striking.current = true;
    try {
      tellStruck(folder, await here.api.strike(folder, null, answerOf(mark), struck));
    } catch (problem) {
      here.onNote(String(problem).replace(/^Error: /, ""));
    } finally {
      striking.current = false;
    }
  };
  const long = rows.length > MARKS_SHOWN + 1;
  return (
    <div className="map-marks">
      <div role="list" aria-label="Your marks on it">
        {(all || !long ? rows : rows.slice(0, MARKS_SHOWN)).map((row) => (
          <MarkRow key={row.mark.id} {...row} onStrike={strike} />
        ))}
      </div>
      {long && (
        <button type="button" className="space-link" data-drive="item-marks-all" aria-expanded={all} onClick={() => setAll((was) => !was)}>
          {all ? "Fewer" : `All ${rows.length}`}
        </button>
      )}
    </div>
  );
}
