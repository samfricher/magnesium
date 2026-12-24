import { useEffect, useId, useRef, useState } from "react";

import type { PaperSitting } from "../types";
import { isoDay, shortDay } from "../words";

const MINUTE = 60_000;
const DISC_R = 21;

const plural = (n: number, one: string) => `${n} ${one}${n === 1 ? "" : "s"}`;

function TimeDisc({ share }: { share: number }) {
  const turned = (1 - share) * 2 * Math.PI;
  const [x, y] = [24 + DISC_R * Math.sin(turned), 24 - DISC_R * Math.cos(turned)].map((at) => at.toFixed(3));
  const wedge = `M24 24 L${x} ${y} A${DISC_R} ${DISC_R} 0 ${share > 0.5 ? 1 : 0} 1 24 ${24 - DISC_R} Z`;
  return (
    <svg className="time-disc" viewBox="0 0 48 48" aria-hidden="true" data-role="time-disc" data-share={share.toFixed(3)}>
      {share >= 1 ? <circle cx="24" cy="24" r={DISC_R} className="time-disc-left" /> : share > 0 && <path d={wedge} className="time-disc-left" />}
      <circle cx="24" cy="24" r={DISC_R} className="time-disc-edge" />
    </svg>
  );
}

function agoWords(ms: number): string {
  const minutes = Math.floor(ms / MINUTE);
  if (minutes < 1) return "just now";
  if (minutes < 60) return `${plural(minutes, "minute")} ago`;
  if (minutes < 24 * 60) return `${plural(Math.floor(minutes / 60), "hour")} ago`;
  return `${plural(Math.floor(minutes / (24 * 60)), "day")} ago`;
}

function whenWords(ms: number, now: number): string {
  const at = new Date(ms);
  const clock = at.toTimeString().slice(0, 5);
  return at.toDateString() === new Date(now).toDateString() ? clock : `${shortDay(isoDay(at))}, ${clock}`;
}

function useMinuteOf(end: number): number {
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    const wait = (((end - now) % MINUTE) + MINUTE) % MINUTE || MINUTE;
    const timer = window.setTimeout(() => setNow(Date.now()), wait + 50);
    return () => window.clearTimeout(timer);
  }, [end, now]);
  return now;
}

type Props = {
  sitting: PaperSitting;
  busy: boolean;
  focus: boolean;
  onHandIn: () => void;
  onOpen: (() => void) | null;
  onEnd: () => void;
};

export function RunningPaper({ sitting, busy, focus, onHandIn, onOpen, onEnd }: Props) {
  const end = sitting.started_ms + sitting.minutes * MINUTE;
  const now = useMinuteOf(end);
  const [confirming, setConfirming] = useState(false);
  const said = useId();
  const endButton = useRef<HTMLButtonElement>(null);
  const over = now >= end;
  const left = Math.ceil((end - now) / MINUTE);
  const share = over ? 0 : Math.min(1, left / sitting.minutes);

  const keepGoing = () => {
    setConfirming(false);
    window.requestAnimationFrame(() => endButton.current?.focus());
  };
  const onKeyDown = (event: React.KeyboardEvent) => {
    if (!confirming || event.key !== "Escape") return;
    event.preventDefault();
    event.stopPropagation();
    keepGoing();
  };
  const handIn = (className: string) => (
    <button className={className} data-drive="sitting-hand-in" autoFocus={focus} disabled={busy} onClick={onHandIn}>
      Hand in your work…
    </button>
  );

  return (
    <section aria-label="The paper running" className="running-paper" onKeyDown={onKeyDown}>
      <p className="list-head">A paper is running</p>
      <div className="paper-head">
        <TimeDisc share={share} />
        <p className="paper-time" data-drive="sitting-left">
          {over ? "Time is up" : `${plural(left, "minute")} left`}
        </p>
        <h2 className="paper-name" title={sitting.name}>
          {sitting.name}
        </h2>
        <p className="paper-facts">
          <span>{over ? `Up at ${whenWords(end, now)}, ${agoWords(now - end)}` : `Until ${whenWords(end, now)}`}</span>
          <span>started {whenWords(sitting.started_ms, now)}</span>
          {!over && <span>{plural(sitting.minutes, "minute")}</span>}
        </p>
      </div>
      {confirming ? (
        <div className="paper-confirm" role="group" aria-label="End without handing in" aria-describedby={said}>
          <p className="paper-confirm-text" id={said}>
            The paper ends: nothing is handed in or marked, your record stays as it was, and you can sit it again from the start.
          </p>
          <p className="page-acts">
            <button autoFocus className="quiet-act strong" data-drive="sitting-keep" disabled={busy} onClick={keepGoing}>
              Keep going
            </button>
            <button className="quiet-act" data-drive="sitting-end-now" disabled={busy} onClick={onEnd}>
              End the paper
            </button>
          </p>
        </div>
      ) : (
        <>
          {over && handIn("paper-hand-in")}
          <p className="page-acts">
            {!over && handIn("quiet-act strong")}
            {onOpen && (
              <button className="quiet-act" data-drive="sitting-open" onClick={onOpen}>
                Open the paper again
              </button>
            )}
            <button ref={endButton} className="quiet-act" data-drive="sitting-end" disabled={busy} onClick={() => setConfirming(true)}>
              End without handing in
            </button>
          </p>
        </>
      )}
      <p className="paper-rule">No tutor until you hand in.</p>
      <dl className="paper-marks">
        <dt>?</dt>
        <dd>where you are stuck, instead of looking it up</dd>
        <dt>S U G</dt>
        <dd>after each answer: sure, unsure or a guess</dd>
      </dl>
    </section>
  );
}
