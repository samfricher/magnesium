import { useEffect, useState } from "react";

import { api } from "../bridge";
import { answerOf, marksOn, onStruck, tellStruck, withOthers, type ItemMark } from "../itemMarks";
import { attempt } from "../state";
import type { Mark } from "../types";
import { markWords, shortDay } from "../words";
import { Act, More, useFirst } from "./Margin";

const MARKS_SHOWN = 3;

function MarkRow({ mark, others, onStrike }: ItemMark & { onStrike: (mark: Mark) => void }) {
  const beside = withOthers(others);
  const title = mark.struck ? "Count the mark again" : "Take the mark out of your record. You can put it back";
  return (
    <div role="listitem" className={`mg-row map-mark${mark.struck ? " struck" : ""}`} data-role="item-mark">
      <span className="mg-row-name">
        <span className="map-mark-words">{markWords(mark)}</span> <span className="map-mark-day">{shortDay(mark.at)}</span>
        {mark.struck && <span className="map-mark-said"> Not an answer</span>}
      </span>
      <span className="mg-row-end">
        <Act drive={mark.struck ? "item-put-back" : "item-not-answer"} title={beside ? `${title}, ${beside}` : title} onClick={() => onStrike(mark)}>
          {mark.struck ? "Put it back" : "Not an answer"}
        </Act>
      </span>
    </div>
  );
}

export function ItemMarks({ folder, item }: { folder: string; item: string }) {
  const [marks, setMarks] = useState<Mark[]>([]);
  const [striking, setStriking] = useState(false);
  const rows = marksOn(item, marks);
  const { shown, long, ...more } = useFirst(rows, MARKS_SHOWN, 1);
  useEffect(() => {
    let alive = true;
    void api.marks(folder).then((found) => alive && found && setMarks(found), () => {});
    const stop = onStruck(folder, (struck) => struck.marks && setMarks(struck.marks));
    return () => {
      alive = false;
      stop();
    };
  }, [folder]);
  if (rows.length === 0) return null;
  const strike = async (mark: Mark) => {
    if (striking) return;
    setStriking(true);
    await attempt(async () => tellStruck(folder, await api.strike(folder, null, answerOf(mark), !mark.struck)));
    setStriking(false);
  };
  return (
    <div className="map-marks">
      <div role="list" aria-label="Your marks on it">
        {shown.map((row) => (
          <MarkRow key={row.mark.id} {...row} onStrike={strike} />
        ))}
      </div>
      {long && <More drive="item-marks-all" label={`All ${rows.length}`} {...more} />}
    </div>
  );
}
