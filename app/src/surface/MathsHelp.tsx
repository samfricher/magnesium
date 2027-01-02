import { useLayoutEffect, useMemo, useRef, useState } from "react";

import { findSymbols } from "../maths";
import { keyFor } from "../prefs";
import { renderPlain } from "../render";
import { keepKeys } from "./MemorySwitch";

const Drawn = ({ tex }: { tex: string }) => <span dangerouslySetInnerHTML={{ __html: renderPlain(`$${tex}$`) }} />;

type WordsProps = { words: { tex: string; type: string }[]; onPut: (type: string) => void; onFind: () => void };

export function MathsWords({ words, onPut, onFind }: WordsProps) {
  return (
    <p className="with maths-words" data-role="maths-words" aria-label="What to type for the maths here">
      {words.map(({ tex, type }) => (
        <button key={type} type="button" className="maths-word" title="Put it on the line" onMouseDown={keepKeys} onClick={() => onPut(type)}>
          <Drawn tex={tex} /> <kbd>{type}</kbd>
        </button>
      ))}
      <button type="button" className="maths-word maths-find-open" data-drive="maths-find-open" onMouseDown={keepKeys} onClick={onFind}>
        Find a symbol<span className="keys"> {keyFor("symbols")}</span>
      </button>
    </p>
  );
}

export function MathsFinder({ taskMaths, slashed, onDone }: { taskMaths: string[]; slashed: boolean; onDone: (put: string) => void }) {
  const box = useRef<HTMLInputElement>(null);
  const [query, setQuery] = useState("");
  const [picked, setPicked] = useState(0);
  const found = useMemo(() => findSymbols(query, taskMaths), [query, taskMaths]);
  useLayoutEffect(() => box.current?.focus({ preventScroll: true }), []);

  const ask = (asked: string) => {
    if (slashed && /[{}_^$\\]/.test(asked)) return onDone(`\\${asked}`);
    setQuery(asked);
    setPicked(0);
  };
  const onKeyDown = (event: React.KeyboardEvent) => {
    const { key } = event;
    if (event.nativeEvent.isComposing || event.metaKey || event.ctrlKey || event.altKey || event.shiftKey) return;
    const by = key === "ArrowDown" || (key === "ArrowRight" && query === "") ? 1 : key === "ArrowUp" || (key === "ArrowLeft" && query === "") ? -1 : 0;
    if (key === "Enter") onDone((found[picked] ?? found[0])?.put ?? "");
    else if (key === "Escape") onDone(slashed ? `\\${query}` : "");
    else if (key === "Backspace" && query === "") onDone("");
    else if (by !== 0) setPicked((picked + by + found.length) % Math.max(1, found.length));
    else return;
    event.preventDefault();
    event.stopPropagation();
  };

  return (
    <p className="with maths-words finding" data-role="maths-find">
      <input
        ref={box}
        className="maths-find"
        data-drive="maths-find"
        aria-label="Name a symbol to put on the line"
        placeholder="Name a symbol"
        value={query}
        spellCheck={false}
        autoCapitalize="off"
        autoCorrect="off"
        onChange={(event) => ask(event.target.value)}
        onKeyDown={onKeyDown}
      />
      {found.map((each, n) => (
        <button key={each.put} type="button" className={`maths-word found${n === picked ? " on" : ""}`} aria-pressed={n === picked} onMouseDown={keepKeys} onClick={() => onDone(each.put)}>
          <Drawn tex={each.tex} />
          {each.type !== null && <kbd>{each.type}</kbd>}
        </button>
      ))}
      {found.length === 0 && <span className="maths-none">No symbol by that name</span>}
      <span className="maths-find-keys" aria-hidden="true">
        <span className="keys">↩</span> on the line <span className="keys">↑↓</span> choose
      </span>
    </p>
  );
}
