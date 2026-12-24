import { useEffect, useState } from "react";

import { api } from "../bridge";
import type { Mark } from "../types";
import { markWords, shortDay } from "../words";
import { More, Row, useFirst } from "./Margin";

const MARKS_SHOWN = 3;

export function ItemMarks({ folder, item }: { folder: string; item: string }) {
  const [marks, setMarks] = useState<Mark[]>([]);
  const rows = marks.filter((mark) => mark.record && mark.id.slice(mark.id.indexOf(":") + 1) === item).reverse();
  const { shown, long, ...more } = useFirst(rows, MARKS_SHOWN, 1);
  useEffect(() => {
    let alive = true;
    void api.marks(folder).then((found) => alive && found && setMarks(found), () => {});
    return () => {
      alive = false;
    };
  }, [folder]);
  if (rows.length === 0) return null;
  const words = (mark: Mark) => (
    <>
      <span className="map-mark-words">{markWords(mark)}</span> <span className="map-mark-day">{shortDay(mark.at)}</span>
    </>
  );
  return (
    <div className="map-marks">
      <div role="list" aria-label="Your marks on it">
        {shown.map((mark) => (
          <Row key={mark.id} className=" map-mark" data-role="item-mark" name={words(mark)} />
        ))}
      </div>
      {long && <More drive="item-marks-all" label={`All ${rows.length}`} {...more} />}
    </div>
  );
}
