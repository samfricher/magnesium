import { useLayoutEffect, useMemo, useRef, useState } from "react";

import { findSymbols, type MathsFound } from "../maths";
import { keyFor } from "../prefs";
import { renderPlain } from "../render";

const SYMBOLS: [show: string, name: string, insert?: string][] = [
  ["x̄", "x bar"],
  ["σ", "sigma"],
  ["μ", "mu"],
  ["√", "square root"],
  ["x₂", "subscript", "_{|}"],
  ["x²", "superscript", "^{|}"],
  ["≤", "less than or equal to"],
  ["≥", "greater than or equal to"],
  ["±", "plus or minus"],
  ["×", "times"],
  ["÷", "divided by"],
  ["∑", "sum"],
  ["≠", "not equal to"],
  ["≈", "approximately"],
  ["∞", "infinity"],
  ["a⁄b", "fraction", "\\frac{|}{}"],
];

const keepKeys = (event: React.MouseEvent) => event.preventDefault();

const Drawn = ({ tex }: { tex: string }) => <span dangerouslySetInnerHTML={{ __html: renderPlain(`$${tex}$`) }} />;

export function SymbolPad({ onPut }: { onPut: (symbol: string) => void }) {
  return (
    <p className="symbols" role="group" aria-label="Symbols">
      {SYMBOLS.map(([show, name, insert = show]) => (
        <button key={name} className="symbol" title={name} aria-label={name} onMouseDown={keepKeys} onClick={() => onPut(insert)}>
          {show === "x̄" ? <span className="overline">x</span> : show}
        </button>
      ))}
    </p>
  );
}

type WordsProps = { words: { tex: string; type: string }[]; inField: boolean; onPut: (type: string) => void; onFind: () => void };

export function MathsWords({ words, inField, onPut, onFind }: WordsProps) {
  return (
    <p className="with maths-words" data-role="maths-words" aria-label="What to type for the maths here">
      {words.map(({ tex, type }) => {
        const word = (
          <>
            <Drawn tex={tex} /> <kbd>{type}</kbd>
          </>
        );
        if (inField)
          return (
            <span key={type} className="maths-word">
              {word}
            </span>
          );
        return (
          <button key={type} type="button" className="maths-word put" title="Put it on the line" onMouseDown={keepKeys} onClick={() => onPut(type)}>
            {word}
          </button>
        );
      })}
      {!inField && (
        <button type="button" className="maths-word put maths-find-open" data-drive="maths-find-open" onMouseDown={keepKeys} onClick={onFind}>
          Find a symbol<span className="keys"> {keyFor("symbols")}</span>
        </button>
      )}
    </p>
  );
}

type FinderProps = {
  taskMaths: string[];
  slashed: boolean;
  onPut: (found: MathsFound) => void;
  onClose: (typed?: string) => void;
  onField: () => void;
};

export function MathsFinder({ taskMaths, slashed, onPut, onClose, onField }: FinderProps) {
  const box = useRef<HTMLInputElement>(null);
  const [query, setQuery] = useState("");
  const [picked, setPicked] = useState(0);
  const found = useMemo(() => findSymbols(query, taskMaths), [query, taskMaths]);
  useLayoutEffect(() => box.current?.focus({ preventScroll: true }), []);

  const ask = (asked: string) => {
    if (slashed && /[{}_^$\\]/.test(asked)) return onClose(asked);
    setQuery(asked);
    setPicked(0);
  };
  const onKeyDown = (event: React.KeyboardEvent) => {
    const { key } = event;
    if (event.nativeEvent.isComposing || event.metaKey || event.ctrlKey || event.altKey || event.shiftKey) return;
    const next = key === "ArrowDown" || (key === "ArrowRight" && query === "");
    const back = key === "ArrowUp" || (key === "ArrowLeft" && query === "");
    if (key === "Enter") {
      const chosen = found[picked] ?? found[0];
      if (chosen) onPut(chosen);
      else onClose();
    } else if (key === "Escape" || (key === "Backspace" && query === "")) {
      event.stopPropagation();
      onClose(key === "Escape" && slashed ? query : undefined);
    } else if (key === "Tab") onField();
    else if (next || back) setPicked(found.length === 0 ? 0 : (picked + (next ? 1 : -1) + found.length) % found.length);
    else return;
    event.preventDefault();
  };

  return (
    <p className="with maths-words asked finding" data-role="maths-find">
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
        <button key={each.put} type="button" className={`maths-word found${n === picked ? " on" : ""}`} aria-pressed={n === picked} onMouseDown={keepKeys} onClick={() => onPut(each)}>
          <Drawn tex={each.tex} />
          {each.type !== null && <kbd>{each.type}</kbd>}
        </button>
      ))}
      {found.length === 0 && <span className="maths-none">No symbol by that name</span>}
      <span className="maths-find-keys" aria-hidden="true">
        <span className="keys">↩</span> on the line <span className="keys">↑↓</span> choose <span className="keys">⇥</span> maths field
      </span>
    </p>
  );
}
