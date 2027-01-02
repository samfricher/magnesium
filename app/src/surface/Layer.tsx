import { useId, useLayoutEffect, useRef, useState, type KeyboardEvent, type MouseEvent, type ReactNode, type SyntheticEvent } from "react";

import { closest, composing, onPage } from "../stable";

export type Row = { id: string; label: string; text: string; hint?: string; thing?: boolean; drive?: string; run: () => void };

type ModalProps = { name: string; className?: string; onClose: () => void; onKey: (event: KeyboardEvent) => boolean; children: ReactNode };

export function Modal({ name, className = "", onClose, onKey, children }: ModalProps) {
  const box = useRef<HTMLDialogElement>(null);
  useLayoutEffect(() => {
    const dialog = onPage(box);
    dialog.showModal();
    return () => dialog.close();
  }, []);
  const onKeyDown = (event: KeyboardEvent) => {
    if (!composing(event.nativeEvent) && onKey(event)) event.preventDefault();
  };
  const onCancel = (event: SyntheticEvent) => {
    event.preventDefault();
    onClose();
  };
  const onMouseDown = (event: MouseEvent) => {
    if (event.target === event.currentTarget) onClose();
    else if (!closest(event, "input, textarea")) event.preventDefault();
  };
  return (
    <dialog ref={box} className={`layer${className}`} aria-label={name} onCancel={onCancel} onKeyDown={onKeyDown} onMouseDown={onMouseDown}>
      {children}
    </dialog>
  );
}

type Props = { name: string; placeholder: string; rows: Row[]; onClose: () => void };

export function Layer({ name, placeholder, rows, onClose }: Props) {
  const [text, setText] = useState("");
  const [at, setAt] = useState(0);
  const list = useRef<HTMLDivElement>(null);
  const id = useId();
  const words = text.toLowerCase().split(/\s+/);
  const found = rows.filter((row) => words.every((word) => row.text.toLowerCase().includes(word)));
  const selected = at < found.length ? at : 0;

  useLayoutEffect(() => list.current?.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: "nearest" }), [selected]);

  const onKey = (event: KeyboardEvent): boolean => {
    const by = event.key === "ArrowDown" || (event.key === "Tab" && !event.shiftKey) ? 1 : event.key === "ArrowUp" || event.key === "Tab" ? -1 : 0;
    if (by !== 0) setAt((selected + by + found.length) % Math.max(1, found.length));
    else if (event.key === "Enter") found[selected]?.run();
    else return false;
    return true;
  };

  return (
    <Modal name={name} onClose={onClose} onKey={onKey}>
      <div className="layer-line">
        <input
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
      <div className="rows" id={`${id}-rows`} tabIndex={-1} role="listbox" aria-label={name} ref={list}>
        {found.map((row, index) => (
          <div
            key={row.id}
            id={`${id}-row-${index}`}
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
    </Modal>
  );
}
