import type { ReactNode } from "react";

import { startsOn } from "../next";
import type { Home, Plan } from "../types";
import { displayName, withoutPaths } from "../words";
import { Line } from "./Line";

export type Resting = { next: string; where: string | null; can: "start" | "say" | "look again" };

export const upNext = (plan: Plan | null) => plan?.items.find((each) => each.status === "todo") ?? null;

export function restingOn(home: Home | null, plan: Plan | null, name: string): Resting {
  if (!home) return { next: name, where: null, can: "look again" };
  if (home.state === "unreadable") return { next: displayName(home.name), where: home.message && withoutPaths(home.message), can: "look again" };
  const begins = startsOn(home, upNext(plan));
  if (begins) return { ...begins, can: "start" };
  return { next: "A new session", where: "Say what it is about. The tutor takes it as the goal, or drop files on this window.", can: "say" };
}

type Props = { on: Resting; onStart: () => void; onLookAgain: () => void; children: ReactNode };

export function Rest({ on: { next, where, can }, onStart, onLookAgain, children }: Props) {
  const title = <Line text={next} />;
  return (
    <>
      <header className="head">
        {can === "start" ? (
          <button type="button" className="next" data-drive="start-session" onClick={onStart}>
            {title}
          </button>
        ) : (
          <h1 className="next">{title}</h1>
        )}
        {where && (
          <p className="where">
            <Line text={where} />
          </p>
        )}
      </header>
      {can === "look again" ? (
        <p className="card-acts">
          <button type="button" className="act" autoFocus onClick={onLookAgain}>
            Check again
          </button>
        </p>
      ) : (
        children
      )}
    </>
  );
}
