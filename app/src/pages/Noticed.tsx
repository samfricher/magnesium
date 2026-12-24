import { useEffect, useState } from "react";

import { api } from "../bridge";
import { asShown, splitAttached, splitQuote } from "../lesson";
import { noticedAfter, noticedKey, noticedLabel, strikeOf } from "../noticed";
import { renderPlain } from "../render";
import { openBeside, readHome, readMapAgain } from "../space";
import { attempt, note } from "../state";
import { Line, Rich } from "../surface/Rich";
import type { LoggedMessage, NoticedLine } from "../types";
import { shortDay } from "../words";
import { More, useFirst } from "./Margin";

const NOTICED_SHOWN = 5;

function Message({ folder, event, day }: { folder: string; event: string; day: string }) {
  const [message, setMessage] = useState<LoggedMessage | "none" | null>(null);
  useEffect(() => void api.loggedMessage(folder, event).then(setMessage, () => setMessage("none")), [folder, event]);
  if (message === null) return null;
  if (message === "none") return <p className="map-message map-fact">This message is not in the space’s log any more.</p>;
  if (message.speaker !== "learner")
    return (
      <div className="map-message" data-role="noticed-message">
        <p className="map-message-who">The tutor wrote, {shortDay(day)}</p>
        <Rich text={message.text} final onSource={(source) => openBeside(folder, source.path, source.page)} onNote={note} place={`noticed\u0000${event}`} />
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
            <button key={file} type="button" className="map-link" onClick={() => openBeside(folder, file)}>
              {file.split("/").pop()}
            </button>
          ))}
        </p>
      )}
    </div>
  );
}

function NoticedRow({ folder, line, open, onOpen }: { folder: string; line: NoticedLine; open: boolean; onOpen: () => void }) {
  const [asked, setAsked] = useState<boolean | null>(null);
  const struck = asked ?? line.struck;
  const key = noticedKey(line);
  const after = struck ? null : noticedAfter(line);
  const strike = async () => {
    if (asked !== null) return;
    setAsked(!struck);
    await attempt(async () => {
      await api.strikeLine(folder, strikeOf(line, !struck));
      await readMapAgain(folder);
      void readHome(folder);
    });
    setAsked(null);
  };
  const words = (
    <>
      <span className="map-link-label">{noticedLabel(line)}</span>
      <span className="map-noticed-words">
        <Line text={line.words} />
      </span>
      <span className="map-noticed-gap"> </span>
      <span className="map-noticed-day">{after ? `${after} · ${shortDay(line.day)}` : shortDay(line.day)}</span>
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
            aria-disabled={asked !== null}
            onClick={() => void strike()}
          >
            {struck ? "Put it back" : "Strike"}
          </button>
        </span>
      </div>
      {open && line.event && <Message folder={folder} event={line.event} day={line.day} />}
    </div>
  );
}

export function NoticedLines({ folder, lines }: { folder: string; lines: NoticedLine[] }) {
  const [open, setOpen] = useState<string | null>(null);
  const { shown, long, ...more } = useFirst(lines, NOTICED_SHOWN, 1);
  if (lines.length === 0) return null;
  return (
    <div className="map-noticed">
      <div role="list" aria-label="What your lessons showed on it">
        {shown.map((line) => {
          const key = noticedKey(line);
          return <NoticedRow key={key} folder={folder} line={line} open={open === key} onOpen={() => setOpen(open === key ? null : key)} />;
        })}
      </div>
      {long && <More drive="noticed-all" label={`All ${lines.length}`} {...more} />}
    </div>
  );
}
