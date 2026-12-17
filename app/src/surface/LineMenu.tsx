import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { RefObject } from "react";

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
  inline?: boolean;
  plus?: boolean;
};

const ICONS: Record<string, string> = {
  camera: "M2.5 5.5h2l1.2-1.8h4.6L11.5 5.5h2v7h-11z M8 11a2.2 2.2 0 1 0 0-4.4A2.2 2.2 0 0 0 8 11z",
  photo: "M2.5 3.5h11v9h-11z M2.5 10.5l3.2-3 2.6 2.4 1.8-1.6 3.4 3 M10.6 6.3a.9.9 0 1 0 0-1.8.9.9 0 0 0 0 1.8z",
  model: "M8 2.2l1.3 3.5 3.5 1.3-3.5 1.3L8 11.8 6.7 8.3 3.2 7l3.5-1.3z M12.6 10.6l.5 1.3 1.3.5-1.3.5-.5 1.3-.5-1.3-1.3-.5 1.3-.5z",
  symbols: "M11.8 3.5H4.5l3.6 4.5-3.6 4.5h7.3",
  maths: "M2.5 8.5l1.6-.8 1.8 4.3 2.6-8.5h5",
};

function Icon({ name }: { name: string }) {
  const path = ICONS[name];
  if (!path) return <span className="line-menu-icon" aria-hidden="true" />;
  return (
    <svg className="line-menu-icon" viewBox="0 0 16 16" width="16" height="16" aria-hidden="true">
      <path d={path} />
    </svg>
  );
}

export function LineMenu({ label, rows, opener, onClose, inline = false, plus = false }: Props) {
  const menu = useRef<HTMLDivElement>(null);
  const [below, setBelow] = useState(false);
  const close = useRef(onClose);
  close.current = onClose;

  useLayoutEffect(() => {
    const el = menu.current;
    const line = el?.closest(".line");
    if (!el || !line) return;
    if (inline) {
      el.querySelector<HTMLElement>("[role='menuitem']:not(:disabled)")?.focus({ preventScroll: true });
      line.scrollIntoView({ block: "nearest" });
      return;
    }
    const top = document.querySelector(".bar")?.getBoundingClientRect().bottom ?? 0;
    setBelow(line.classList.contains("first") || line.getBoundingClientRect().top - top - 16 < el.offsetHeight);
    el.querySelector<HTMLElement>("[role='menuitem']:not(:disabled)")?.focus();
  }, []);

  useEffect(() => {
    const escape = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      event.preventDefault();
      event.stopPropagation();
      close.current(true);
    };
    const away = (event: Event) => {
      const target = event.target as Node;
      if (menu.current?.contains(target) || opener.current?.contains(target)) return;
      if (plus && target instanceof Element && target.closest(".model-list, .plus-veil")) return;
      close.current(false);
    };
    document.addEventListener("keydown", escape, true);
    document.addEventListener("mousedown", away);
    document.addEventListener("focusin", away);
    return () => {
      document.removeEventListener("keydown", escape, true);
      document.removeEventListener("mousedown", away);
      document.removeEventListener("focusin", away);
    };
  }, [opener, plus]);

  const onKeyDown = (event: React.KeyboardEvent) => {
    const forward = event.key === "ArrowDown" || (inline && event.key === "ArrowRight");
    const back = event.key === "ArrowUp" || (inline && event.key === "ArrowLeft");
    if (!forward && !back) return;
    const stops = [...(menu.current?.querySelectorAll<HTMLElement>("[role='menuitem']:not(:disabled)") ?? [])];
    const at = stops.indexOf(document.activeElement as HTMLElement);
    const next = stops[(at + (forward ? 1 : -1) + stops.length) % stops.length];
    if (next) {
      event.preventDefault();
      next.focus();
    }
  };

  return (
    <div
      className={`line-menu${plus ? " plus-menu" : ""}${inline ? " inline" : below ? " below" : ""}`}
      ref={menu}
      role="menu"
      aria-label={label}
      aria-orientation={inline ? "horizontal" : undefined}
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
          {plus && <Icon name={row.icon ?? ""} />}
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
