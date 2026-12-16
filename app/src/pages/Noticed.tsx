import { useEffect, useState } from "react";

import { asShown, splitAttached, splitQuote } from "../lesson";
import { NOTICED_SHOWN, noticedAfter, noticedKey, noticedLabel } from "../noticed";
import { renderPlain } from "../render";
import { Line, Rich } from "../surface/Rich";
import type { LoggedMessage, NoticedLine } from "../types";
import { shortDay } from "../words";

export type NoticedActs = {
  onStrike: (line: NoticedLine, struck: boolean) => Promise<void>;
  onMessage: (event: string) => Promise<LoggedMessage>;
  onRead: (path: string, page?: number | null) => void;
  onNote: (note: string) => void;
};

function Message({ event, day, acts }: { event: string; day: string; acts: NoticedActs }) {
  const [message, setMessage] = useState<LoggedMessage | "none" | null>(null);
  useEffect(() => {
    let alive = true;
    acts.onMessage(event).then(
      (found) => alive && setMessage(found),
      () => alive && setMessage("none"),
    );
    return () => {
      alive = false;
    };
  }, [event]);
  if (message === null) return null;
  if (message === "none") return <p className="map-message map-fact">This message is not in the space’s log any more.</p>;
  if (message.speaker !== "learner")
    return (
      <div className="map-message" data-role="noticed-message">
        <p className="map-message-who">The tutor wrote, {shortDay(day)}</p>
        <Rich text={message.text} final onSource={(source) => acts.onRead(source.path, source.page)} onNote={acts.onNote} place={`noticed\u0000${event}`} />
      </div>
    );
  const quoted = splitQuote(asShown({ learner: message.text }).text);
  const attached = splitAttached(quoted.text);
  return (
    <div className="map-message" data-role="noticed-message">
      <p className="map-message-who">You wrote, {shortDay(day)}</p>
      {quoted.quote && <p className="map-message-quote" dangerouslySetInnerHTML={{ __html: `“${renderPlain(quoted.quote)}”` }} />}
      {attached.text.trim() !== "" && <div className="map-message-words" dangerouslySetInnerHTML={{ __html: renderPlain(attached.text) }} />}
      {attached.files.length > 0 && (
        <p className="map-message-files">
          {attached.files.map((file) => (
            <button key={file} type="button" className="map-link" onClick={() => acts.onRead(file)}>
              {file.split("/").pop()}
            </button>
          ))}
        </p>
      )}
    </div>
  );
}

function NoticedRow({ line, open, onOpen, acts }: { line: NoticedLine; open: boolean; onOpen: () => void; acts: NoticedActs }) {
  const [asked, setAsked] = useState<boolean | null>(null);
  const [busy, setBusy] = useState(false);
  useEffect(() => setAsked(null), [line.struck]);
  const struck = asked ?? line.struck;
  const key = noticedKey(line);
  const after = noticedAfter(line);
  const strike = () => {
    if (busy) return;
    const next = !struck;
    setAsked(next);
    setBusy(true);
    acts
      .onStrike(line, next)
      .catch((problem) => acts.onNote(String(problem).replace(/^Error: /, "")))
      .finally(() => {
        setAsked(null);
        setBusy(false);
      });
  };
  const words = (
    <>
      <span className="map-link-label">{noticedLabel(line)}</span>
      <span className="map-noticed-words">
        <Line text={line.words} />
      </span>
      <span className="map-noticed-gap"> </span>
      <span className="map-noticed-day">
        {after && !struck ? `${after} · ` : ""}
        {shortDay(line.day)}
      </span>
    </>
  );
  return (
    <div role="listitem" className={`map-noticed-item${struck ? " struck" : ""}`} data-noticed={key}>
      <div className="mg-row map-noticed-row">
        <span className="mg-row-name">
          {line.event ? (
            <button type="button" className="map-noticed-open" data-drive={`noticed-open-${key}`} aria-expanded={open} title="Show the message it came from" onClick={onOpen}>
              {words}
            </button>
          ) : (
            words
          )}
          {struck && <span className="visually-hidden">, struck: it counts for nothing</span>}
        </span>
        <span className="mg-row-end">
          <button
            type="button"
            className="mg-act"
            data-drive={`noticed-strike-${key}`}
            title={struck ? "It counts again" : "It is not right: it stops counting"}
            aria-disabled={busy}
            onClick={strike}
          >
            {struck ? "Put it back" : "Strike"}
          </button>
        </span>
      </div>
      {open && line.event && <Message event={line.event} day={line.day} acts={acts} />}
    </div>
  );
}

export function NoticedLines({ lines, acts }: { lines: NoticedLine[]; acts: NoticedActs }) {
  const [all, setAll] = useState(false);
  const [open, setOpen] = useState<string | null>(null);
  if (lines.length === 0) return null;
  const long = lines.length > NOTICED_SHOWN + 1;
  return (
    <div className="map-noticed">
      <div role="list" aria-label="What your lessons showed on it">
        {(all || !long ? lines : lines.slice(0, NOTICED_SHOWN)).map((line) => {
          const key = noticedKey(line);
          return <NoticedRow key={key} line={line} open={open === key} onOpen={() => setOpen((was) => (was === key ? null : key))} acts={acts} />;
        })}
      </div>
      {long && (
        <button type="button" className="space-link" data-drive="noticed-all" aria-expanded={all} onClick={() => setAll((was) => !was)}>
          {all ? "Fewer" : `All ${lines.length}`}
        </button>
      )}
    </div>
  );
}
