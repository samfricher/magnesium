import { useEffect, useRef, type ReactNode } from "react";

import { startsOn } from "../next";
import type { Home, Plan } from "../types";
import { displayName, withoutPaths } from "../words";
import { Line } from "./Rich";

export type Resting = { next: string; where: string | null; line: boolean; begins: boolean; unread: boolean; checksDue: boolean };

export const upNext = (plan: Plan | null) => plan?.items.find((each) => each.status === "todo") ?? null;

export function restingOn(home: Home | null, plan: Plan | null, name: string): Resting {
  const still = { line: false, begins: false, unread: false, checksDue: false };
  if (!home) return { ...still, next: name, where: null, unread: true };
  if (home.state === "no_runtime" || home.state === "unreadable") return { ...still, next: displayName(home.name), where: home.message && withoutPaths(home.message), unread: true };
  const open = { ...still, line: true, checksDue: (home.checks_due ?? 0) > 0 };
  const begins = startsOn(home, upNext(plan));
  if (begins) return { ...open, ...begins, begins: true };
  return { ...open, next: "A new session", where: "Say what it is about. The tutor takes it as the goal, or drop files on this window." };
}

type Props = {
  on: Resting;
  focus: boolean;
  notes: string[];
  onStart: (skipChecks: boolean) => void;
  onLookAgain: () => void;
  children: ReactNode;
};

export function Rest({ on, focus, notes, onStart, onLookAgain, children }: Props) {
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
        <p className="card-acts">
          <button ref={again} className="act" onClick={onLookAgain}>
            Check again
          </button>
        </p>
      )}
      {notes.length > 0 && (
        <div className="notices">
          {notes.map((text) => (
            <p key={text} className="record note">
              {text}
            </p>
          ))}
        </div>
      )}
      {(keys || on.checksDue) && (
        <p className="ways">
          {keys && <span className="keys">{keys}</span>}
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
