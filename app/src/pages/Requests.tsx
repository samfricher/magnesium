import { useEffect, useRef, useState } from "react";

import { api } from "../bridge";
import { wishGroups } from "../noticed";
import { note, useShell } from "../state";
import { Line } from "../surface/Line";
import type { StandingChange, StandingWish } from "../types";
import { Act, Part } from "./Margin";

export function Requests({ folder, front }: { folder: string; front: boolean }) {
  const { readAgain } = useShell();
  const [kept, setKept] = useState<StandingWish[] | null>(null);
  const [gone, setGone] = useState<StandingWish[]>([]);
  const [words, setWords] = useState("");
  const [busy, setBusy] = useState(false);
  const line = useRef<HTMLInputElement>(null);
  const asks = useRef(0);
  const ask = async (change?: StandingChange): Promise<boolean> => {
    const mine = ++asks.current;
    try {
      const found = await api.standing(folder, change);
      if (change) asks.current += 1;
      if (change || mine === asks.current) setKept(found);
      return true;
    } catch (problem) {
      if (!change && mine !== asks.current) return false;
      note(problem);
      if (change) void ask();
      else setKept((was) => was ?? []);
      return false;
    }
  };
  useEffect(() => {
    if (front) void ask();
    return () => void (asks.current += 1);
  }, [folder, front, readAgain]);
  const change = async (asked: StandingChange, done?: () => void) => {
    setBusy(true);
    if (await ask(asked)) done?.();
    setBusy(false);
  };
  const add = async () => {
    const said = words.trim();
    if (said === "" || busy) return;
    await change({ add: said }, () => setWords(""));
    line.current?.focus();
  };
  const remove = (wish: StandingWish) => change({ end: wish.id }, () => setGone((was) => [...was, wish]));
  const back = (wish: StandingWish) => change({ add: wish.words, every_course: wish.every_course, no_checks: wish.no_checks }, () => setGone((was) => was.filter((each) => each.id !== wish.id)));
  return (
    <Part head="Your requests" className="space-part requests">
      <p className="mg-cue">How you want to be taught. The tutor gets these with every message, until you remove them.</p>
      {wishGroups(kept ?? [], gone).map((group) => (
        <div key={group.head} className="requests-group">
          <p className="map-group-title">{group.head}</p>
          <div role="list" aria-label={group.head}>
            {group.rows.map((wish) => (
              <div key={wish.id} role="listitem" className={`mg-row request-row${wish.gone ? " gone" : ""}`} data-request={wish.id}>
                <span className="mg-row-name">
                  <Line text={wish.words} />
                  {wish.gone && <span className="visually-hidden">, removed</span>}
                </span>
                <span className="mg-row-end request-acts">
                  {wish.gone ? (
                    <Act drive={`request-back-${wish.id}`} disabled={busy} onClick={() => back(wish)}>
                      Put it back
                    </Act>
                  ) : (
                    <>
                      <Act
                        drive={`request-move-${wish.id}`}
                        title={group.every ? "Keep it for this space only" : "Use it in every space"}
                        disabled={busy}
                        onClick={() => change({ move: wish.id, every_course: !group.every })}
                      >
                        {group.every ? "Only here" : "Every space"}
                      </Act>
                      <Act drive={`request-remove-${wish.id}`} disabled={busy} onClick={() => remove(wish)}>
                        Remove
                      </Act>
                    </>
                  )}
                </span>
              </div>
            ))}
          </div>
        </div>
      ))}
      {kept !== null && (
        <form
          className="request-add"
          onSubmit={(event) => {
            event.preventDefault();
            void add();
          }}
        >
          <input
            ref={line}
            type="text"
            className="request-line"
            data-drive="request-line"
            aria-label="Add a request"
            placeholder="Add one in your own words"
            maxLength={300}
            value={words}
            onChange={(event) => setWords(event.target.value)}
          />
          {words.trim() !== "" && (
            <button type="submit" className="mg-act" data-drive="request-add" disabled={busy}>
              Add <span className="keys">↩</span>
            </button>
          )}
        </form>
      )}
    </Part>
  );
}
