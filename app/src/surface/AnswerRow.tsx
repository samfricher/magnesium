import type { ReactNode, RefObject } from "react";

import { CONFIDENCE, type Confidence } from "../draft";

const SURE_WORDS: Record<Confidence, string> = { sure: "Sure", unsure: "Unsure", guess: "Guess" };

const keepKeys = (event: React.MouseEvent) => event.preventDefault();

export type MemoryControl = { on: boolean; practice: boolean; turn: (on: boolean) => void };

export function MemorySwitch({ on, practice, turn, stop }: MemoryControl & { stop?: boolean }) {
  return (
    <span className="memory">
      <button
        type="button"
        role="switch"
        aria-checked={on}
        className={`memory-switch${on ? " on" : ""}`}
        data-drive="from-memory"
        data-stop={stop ? "" : undefined}
        title={on ? "The lesson’s links and the document beside it are closed" : undefined}
        onMouseDown={keepKeys}
        onClick={() => turn(!on)}
      >
        <span className="memory-track" aria-hidden="true" />
        From memory
      </button>
      {practice && (
        <span className="memory-note" data-role="memory-note">
          counts as practice
        </span>
      )}
    </span>
  );
}

type Props = {
  row: RefObject<HTMLDivElement>;
  said: boolean;
  confidence: Confidence | null;
  memory?: MemoryControl | null;
  before?: ReactNode;
  after?: ReactNode;
  onSure: (confidence: Confidence | null) => void;
  onSend: () => void;
  onType: (char: string) => void;
  onWords: () => void;
  onPast: () => void;
};

export function AnswerRow({ row, said, confidence, memory, before, after, onSure, onSend, onType, onWords, onPast }: Props) {
  const onKeyDown = (event: React.KeyboardEvent) => {
    const { key } = event;
    const at = document.activeElement as HTMLElement | null;
    if (event.nativeEvent.isComposing || event.metaKey || event.ctrlKey || event.altKey || !at?.closest("[data-stop], [role='radio']")) return;
    const stops = Array.from(row.current?.querySelectorAll<HTMLElement>("[data-stop]") ?? []);
    const radios = Array.from(row.current?.querySelectorAll<HTMLElement>('[role="radio"]') ?? []);
    const sure = radios.indexOf(at);
    if (key === "Tab") {
      const here = sure < 0 ? stops.indexOf(at) : stops.findIndex((each) => radios.includes(each));
      const next = stops[here + (event.shiftKey ? -1 : 1)];
      if (next) next.focus();
      else if (event.shiftKey) onWords();
      else onPast();
    } else if (key === "Enter" && sure >= 0) {
      if (confidence === CONFIDENCE[sure]) onSend();
      else onSure(CONFIDENCE[sure]);
    } else if (key === "Escape") onWords();
    else if (key.startsWith("Arrow") && sure >= 0) {
      const next = (sure + (key === "ArrowRight" || key === "ArrowDown" ? 1 : -1) + radios.length) % radios.length;
      radios[next].focus();
      onSure(CONFIDENCE[next]);
    } else if (key.length === 1 && key !== " ") {
      const letter = radios.length > 0 && CONFIDENCE.find((each) => each[0] === key.toLowerCase());
      if (letter) {
        onSure(letter);
        onWords();
      } else onType(key);
    } else return;
    event.preventDefault();
    event.stopPropagation();
  };

  return (
    <div className={`answer-row${said ? " said" : ""}`} ref={row} role="group" aria-label="How you are answering" data-role="answer-row" onKeyDown={onKeyDown}>
      {before}
      {memory && <MemorySwitch {...memory} stop />}
      <span className="answer-end">
        {said && (
          <span className="sureness" role="radiogroup" aria-label="How sure are you?" data-role="sureness">
            <span className="keys" aria-hidden="true">
              ⇥
            </span>
            {CONFIDENCE.map((each) => {
              const chosen = confidence === each;
              const stop = each === (confidence ?? CONFIDENCE[0]);
              return (
                <button
                  key={each}
                  type="button"
                  role="radio"
                  aria-checked={chosen}
                  className={`choice${chosen ? " chosen" : ""}`}
                  tabIndex={stop ? 0 : -1}
                  data-stop={stop ? "" : undefined}
                  data-drive={`sure-${each}`}
                  onMouseDown={keepKeys}
                  onClick={() => onSure(chosen ? null : each)}
                >
                  <span className="letter">{SURE_WORDS[each][0]}</span>
                  {SURE_WORDS[each].slice(1)}
                </button>
              );
            })}
          </span>
        )}
        {after}
      </span>
    </div>
  );
}
