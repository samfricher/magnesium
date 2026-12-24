import type { ReactNode, RefObject } from "react";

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
  memory?: MemoryControl | null;
  before?: ReactNode;
  after?: ReactNode;
  onType: (char: string) => void;
  onWords: () => void;
  onPast: () => void;
};

export function AnswerRow({ row, memory, before, after, onType, onWords, onPast }: Props) {
  const onKeyDown = (event: React.KeyboardEvent) => {
    const { key } = event;
    const at = document.activeElement as HTMLElement | null;
    if (event.nativeEvent.isComposing || event.metaKey || event.ctrlKey || event.altKey || !at?.closest("[data-stop]")) return;
    const stops = Array.from(row.current?.querySelectorAll<HTMLElement>("[data-stop]") ?? []);
    if (key === "Tab") {
      const next = stops[stops.indexOf(at) + (event.shiftKey ? -1 : 1)];
      if (next) next.focus();
      else if (event.shiftKey) onWords();
      else onPast();
    } else if (key === "Escape") onWords();
    else if (key.length === 1 && key !== " ") onType(key);
    else return;
    event.preventDefault();
    event.stopPropagation();
  };

  return (
    <div className="answer-row" ref={row} role="group" aria-label="How you are answering" data-role="answer-row" onKeyDown={onKeyDown}>
      {before}
      {memory && <MemorySwitch {...memory} stop />}
      <span className="answer-end">
        {after}
      </span>
    </div>
  );
}
