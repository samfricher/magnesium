import { useId, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";

export type Row = { id: string; label: string; text: string; hint?: string; thing?: boolean; drive?: string; run: () => void };

type Props = { name: string; placeholder: string; rows: Row[]; onClose: () => void };

export function Layer({ name, placeholder, rows, onClose }: Props) {
  const [text, setText] = useState("");
  const [at, setAt] = useState(0);
  const box = useRef<HTMLDivElement>(null);
  const id = useId();
  const words = text.toLowerCase().split(/\s+/);
  const found = rows.filter((row) => words.every((word) => row.text.toLowerCase().includes(word)));
  const selected = at < found.length ? at : 0;

  useLayoutEffect(() => {
    const views = document.querySelector(".views")!;
    const keepFocus = (event: FocusEvent) => {
      if (!(event.target as Element).closest(".layer")) box.current!.querySelector("input")!.focus();
    };
    views.ariaHidden = "true";
    document.addEventListener("focusin", keepFocus);
    return () => {
      views.ariaHidden = null;
      document.removeEventListener("focusin", keepFocus);
    };
  }, []);
  useLayoutEffect(() => {
    box.current?.querySelector(`[data-at="${selected}"]`)?.scrollIntoView({ block: "nearest" });
  }, [selected]);

  const onKeyDown = (event: React.KeyboardEvent) => {
    if (event.nativeEvent.isComposing || event.keyCode === 229) return;
    const by = event.key === "ArrowDown" || (event.key === "Tab" && !event.shiftKey) ? 1 : event.key === "ArrowUp" || event.key === "Tab" ? -1 : 0;
    if (by !== 0) setAt((selected + by + found.length) % Math.max(1, found.length));
    else if (event.key === "Enter") found[selected]?.run();
    else if (event.key === "Escape") onClose();
    else return;
    event.preventDefault();
    if (event.key === "Escape") event.stopPropagation();
  };

  const onMouseDown = (event: React.MouseEvent) => {
    if (event.target === event.currentTarget) onClose();
    else if (!(event.target instanceof HTMLInputElement)) event.preventDefault();
  };

  return createPortal(
    <div className="scrim" onMouseDown={onMouseDown}>
      <div ref={box} className="layer" role="dialog" aria-modal="true" aria-label={name} onKeyDown={onKeyDown}>
        <div className="layer-line">
          <input
            autoFocus
            data-drive="layer"
            role="combobox"
            aria-expanded="true"
            aria-controls={`${id}-rows`}
            aria-autocomplete="list"
            aria-activedescendant={found.length > 0 ? `${id}-row-${selected}` : undefined}
            aria-label={placeholder}
            placeholder={placeholder}
            value={text}
            spellCheck={false}
            autoCorrect="off"
            autoCapitalize="none"
            onChange={(event) => {
              setText(event.target.value);
              setAt(0);
            }}
          />
        </div>
        <div className="rows" id={`${id}-rows`} tabIndex={-1} role="listbox" aria-label={name}>
          {found.map((row, index) => (
            <div
              key={row.id}
              id={`${id}-row-${index}`}
              data-at={index}
              data-drive={row.drive}
              role="option"
              aria-selected={index === selected}
              className={`row ${row.thing ? "thing" : "do"}${index === selected ? " on" : ""}`}
              onMouseMove={() => setAt(index)}
              onClick={row.run}
            >
              <span className="row-mark" aria-hidden="true" />
              <span className="row-label">{row.label}</span>
              {row.hint !== undefined && <span className="row-hint">{row.hint}</span>}
            </div>
          ))}
          {found.length === 0 && <p className="row note empty">Nothing matches.</p>}
        </div>
      </div>
    </div>,
    document.getElementById("over")!,
  );
}
