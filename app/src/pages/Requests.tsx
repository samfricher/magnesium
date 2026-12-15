import { useEffect, useRef, useState } from "react";

import { wishGroups } from "../noticed";
import { Line } from "../surface/Line";
import type { Core, StandingChange, StandingWish } from "../types";
import { Part } from "./Margin";

export function Requests({ api, folder, onNote }: { api: Core; folder: string; onNote: (note: string) => void }) {
  const [kept, setKept] = useState<StandingWish[] | null>(null);
  const [gone, setGone] = useState<StandingWish[]>([]);
  const [words, setWords] = useState("");
  const [busy, setBusy] = useState(false);
  const line = useRef<HTMLInputElement>(null);
  const problem = (found: unknown) => onNote(String(found).replace(/^Error: /, ""));
  useEffect(() => {
    let alive = true;
    setGone([]);
    api.standing(folder).then(
      (found) => alive && setKept(found),
      (found) => alive && (setKept([]), problem(found)),
    );
    return () => {
      alive = false;
    };
  }, [api, folder]);
  const change = async (asked: StandingChange): Promise<boolean> => {
    setBusy(true);
    try {
      setKept(await api.standing(folder, asked));
      return true;
    } catch (found) {
      problem(found);
      return false;
    } finally {
      setBusy(false);
    }
  };
  const add = async () => {
    const said = words.trim();
    if (said === "" || busy) return;
    if (await change({ add: said })) setWords("");
    line.current?.focus();
  };
  const remove = async (wish: StandingWish) => {
    if (await change({ end: wish.id })) setGone((was) => [...was, wish]);
  };
  const back = async (wish: StandingWish) => {
    if (await change({ add: wish.words, every_course: wish.every_course })) setGone((was) => was.filter((each) => each.id !== wish.id));
  };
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
                    <button type="button" className="mg-act" data-drive={`request-back-${wish.id}`} disabled={busy} onClick={() => void back(wish)}>
                      Put it back
                    </button>
                  ) : (
                    <>
                      <button
                        type="button"
                        className="mg-act"
                        data-drive={`request-move-${wish.id}`}
                        title={group.every ? "Keep it for this space only" : "Use it in every space"}
                        disabled={busy}
                        onClick={() => void change({ move: wish.id, every_course: !group.every })}
                      >
                        {group.every ? "Only here" : "Every space"}
                      </button>
                      <button type="button" className="mg-act" data-drive={`request-remove-${wish.id}`} disabled={busy} onClick={() => void remove(wish)}>
                        Remove
                      </button>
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
