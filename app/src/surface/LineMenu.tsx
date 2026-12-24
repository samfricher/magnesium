import { useLayoutEffect, useRef, useState, type RefObject } from "react";

import { useClosing } from "../stable";

export type LineRow = {
  id: string;
  label: string;
  keys?: string;
  detail?: string;
  leads?: boolean;
  disabled?: boolean;
  icon?: string;
  group: string;
  run: () => void;
};

type Props = {
  label: string;
  rows: LineRow[];
  opener: RefObject<HTMLElement>;
  onClose: (back: boolean) => void;
  plus?: boolean;
};

const ICONS: Record<string, string> = {
  camera: "M2.5 5.5h2l1.2-1.8h4.6L11.5 5.5h2v7h-11z M8 11a2.2 2.2 0 1 0 0-4.4A2.2 2.2 0 0 0 8 11z",
  photo: "M2.5 3.5h11v9h-11z M2.5 10.5l3.2-3 2.6 2.4 1.8-1.6 3.4 3 M10.6 6.3a.9.9 0 1 0 0-1.8.9.9 0 0 0 0 1.8z",
  model: "M8 2.2l1.3 3.5 3.5 1.3-3.5 1.3L8 11.8 6.7 8.3 3.2 7l3.5-1.3z M12.6 10.6l.5 1.3 1.3.5-1.3.5-.5 1.3-.5-1.3-1.3-.5 1.3-.5z",
  symbols: "M11.8 3.5H4.5l3.6 4.5-3.6 4.5h7.3",
  maths: "M2.5 8.5l1.6-.8 1.8 4.3 2.6-8.5h5",
};

const ITEM = "[role='menuitem']:not(:disabled)";

export function LineMenu({ label, rows, opener, onClose, plus = false }: Props) {
  const menu = useRef<HTMLDivElement>(null);
  const [below, setBelow] = useState(false);

  useLayoutEffect(() => {
    const el = menu.current;
    const line = el?.closest(".line");
    if (!el || !line) return;
    if (plus) {
      const top = document.querySelector(".bar")?.getBoundingClientRect().bottom ?? 0;
      setBelow(line.classList.contains("first") || line.getBoundingClientRect().top - top - 16 < el.offsetHeight);
    }
    el.querySelector<HTMLElement>(ITEM)?.focus({ preventScroll: !plus });
    if (!plus) line.scrollIntoView({ block: "nearest" });
  }, []);

  const isOurs = (target: Element) => menu.current?.contains(target) || opener.current?.contains(target) || (plus && target.closest(".model-list, .plus-veil") !== null);
  useClosing(true, isOurs, onClose);

  const onKeyDown = (event: React.KeyboardEvent) => {
    const forward = event.key === "ArrowDown" || (!plus && event.key === "ArrowRight");
    const back = event.key === "ArrowUp" || (!plus && event.key === "ArrowLeft");
    if (!forward && !back) return;
    const stops = [...(menu.current?.querySelectorAll<HTMLElement>(ITEM) ?? [])];
    const at = stops.indexOf(document.activeElement as HTMLElement);
    const next = stops[(at + (forward ? 1 : -1) + stops.length) % stops.length];
    if (!next) return;
    event.preventDefault();
    next.focus();
  };

  return (
    <div
      className={`line-menu${plus ? " plus-menu" : " inline"}${below ? " below" : ""}`}
      ref={menu}
      role="menu"
      aria-label={label}
      aria-orientation={plus ? undefined : "horizontal"}
      onKeyDown={onKeyDown}
    >
      {rows.map((row, index) => (
        <button
          key={row.id}
          type="button"
          role="menuitem"
          className={`line-menu-row${index > 0 && rows[index - 1].group !== row.group ? " parted" : ""}`}
          data-drive={row.id}
          aria-haspopup={row.leads ? "dialog" : undefined}
          disabled={row.disabled}
          onMouseDown={(event) => event.preventDefault()}
          onClick={row.run}
        >
          {plus && (
            <svg className="line-menu-icon" viewBox="0 0 16 16" width="16" height="16" aria-hidden="true">
              {row.icon && <path d={ICONS[row.icon]} />}
            </svg>
          )}
          <span className="line-menu-label">{row.label}</span>
          {row.detail ? (
            <span className="line-menu-detail">
              {row.detail}
              {row.leads && <span aria-hidden="true"> ›</span>}
            </span>
          ) : (
            row.keys && <span className="line-menu-key">{row.keys}</span>
          )}
        </button>
      ))}
    </div>
  );
}
