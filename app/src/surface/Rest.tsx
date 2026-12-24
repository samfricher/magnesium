import { useEffect, useRef, type ReactNode } from "react";

import { startsOn } from "../next";
import type { Home, Plan } from "../types";
import { displayName, withoutPaths } from "../words";
import { Line } from "./Rich";

export type Resting = { next: string; where: string | null; line: boolean; begins: boolean; unread: boolean; checksDue: boolean };

const clock = (ms: number) => {
  const when = new Date(ms);
  return `${String(when.getHours()).padStart(2, "0")}:${String(when.getMinutes()).padStart(2, "0")}`;
};

export const upNext = (plan: Plan | null) => plan?.items.find((each) => each.status === "doing") ?? plan?.items.find((each) => each.status === "todo") ?? null;

export function restingOn(home: Home | null, plan: Plan | null): Resting {
  const still = { line: false, begins: false, unread: false, checksDue: false };
  if (!home) return { ...still, next: "Reading this space…", where: null };
  if (home.sitting) {
    const { name, minutes, started_ms } = home.sitting;
    const until = clock(started_ms + minutes * 60_000);
    return {
      ...still,
      next: name,
      where: `Started at ${clock(started_ms)}, for ${minutes} minutes, until ${until}. Write ? where you are stuck, and S, U or G after each answer for sure, unsure or a guess. Hand it in from the space’s page.`,
    };
  }
  if (home.state === "no_runtime" || home.state === "unreadable") return { ...still, next: displayName(home.name), where: home.message && withoutPaths(home.message), unread: true };
  const open = { ...still, line: true, checksDue: (home.checks_due ?? 0) > 0 };
  const begins = startsOn(home, upNext(plan));
  if (begins) return { ...open, ...begins, begins: true };
  return { ...open, next: "A new session", where: "Say what it is about. The tutor takes it as the goal, or drop files on this window." };
}

type Props = {
  on: Resting;
  focus: boolean;
  error: string | null;
  notes: string[];
  onStart: (skipChecks: boolean) => void;
  onLookAgain: () => void;
  children: ReactNode;
};

export function Rest({ on, focus, error, notes, onStart, onLookAgain, children }: Props) {
  const again = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    if (focus) again.current?.focus({ preventScroll: true });
  }, [on.unread, focus]);
  const keys = on.line && !on.begins ? "↩ start" : "";
  return (
    <>
      <header className="head">
        {on.begins ? (
          <button className="next" data-drive="start-session" onClick={() => onStart(false)}>
            <Line text={on.next} />
          </button>
        ) : (
          <h1 className="next">
            <Line text={on.next} />
          </h1>
        )}
        {on.where && (
          <p className="where">
            <Line text={on.where} />
          </p>
        )}
      </header>
      {children}
      {on.unread && (
        <div className="choices-rest" role="group">
          <button ref={again} className="choice-rest" onClick={onLookAgain}>
            Check again
          </button>
        </div>
      )}
      {(error || notes.length > 0) && (
        <div className="notices">
          {error && <p className="record note">{withoutPaths(error)}</p>}
          {notes.map((text) => (
            <p key={text} className="record note">
              {text}
            </p>
          ))}
        </div>
      )}
      {(keys || on.checksDue) && (
        <p className="keys">
          {keys}
          {on.checksDue && (
            <>
              {keys ? "   " : ""}
              <button className="plain skip" onClick={() => onStart(true)}>
                start without the questions from earlier
              </button>
            </>
          )}
        </p>
      )}
    </>
  );
}
