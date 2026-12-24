import { useId, useState, type FocusEvent, type HTMLAttributes, type KeyboardEvent, type ReactNode, type RefObject } from "react";

import { useHangs } from "../hangs";

const MARGIN_REM = 9.4;

export function useMargin(column: RefObject<HTMLElement | null>, scroller: string, again: unknown[] = []): boolean {
  return useHangs(column, scroller, () => MARGIN_REM * parseFloat(getComputedStyle(document.documentElement).fontSize), again);
}

export function usePlacesFocus() {
  const [within, setWithin] = useState(false);
  return {
    className: within ? "places within" : "places",
    onFocus: () => setWithin(true),
    onBlur: (event: FocusEvent<HTMLElement>) => {
      if (!event.currentTarget.contains(event.relatedTarget as Node | null)) setWithin(false);
    },
  };
}

export function stepRows(event: KeyboardEvent, rows: HTMLElement[], fromOutside = false): void {
  if (event.metaKey || event.ctrlKey || event.altKey) return;
  if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
  const at = rows.indexOf(document.activeElement as HTMLElement);
  if (rows.length === 0 || (at === -1 && !fromOutside)) return;
  event.preventDefault();
  rows[at === -1 ? 0 : Math.min(rows.length - 1, Math.max(0, at + (event.key === "ArrowDown" ? 1 : -1)))].focus();
}

export function Part({ head, group, className, label, children }: { head?: string; group?: boolean; className: string; label?: string; children?: ReactNode }) {
  const id = useId();
  return (
    <section className={`mg-part${group ? " mg-group-part" : ""} ${className}`} aria-labelledby={head && !label ? id : undefined} aria-label={label}>
      <div className="mg-head">
        {head && (
          <span id={id} className={group ? "mg-group" : "mg-name"}>
            {head}
          </span>
        )}
      </div>
      <div className="mg-body">{children}</div>
    </section>
  );
}

type RowProps = HTMLAttributes<HTMLDivElement> & { name: ReactNode; end?: ReactNode; [data: `data-${string}`]: string | undefined };

export function Row({ name, end, className = "", ...more }: RowProps) {
  return (
    <div role="listitem" className={`mg-row${className}`} {...more}>
      <span className="mg-row-name">{name}</span>
      <span className="mg-row-end">{end}</span>
    </div>
  );
}

type Pressed = { drive?: string; title?: string; disabled?: boolean; onClick: () => unknown; children: ReactNode };

export function Act({ drive, onClick, ...more }: Pressed) {
  return <button type="button" className="mg-act" data-drive={drive} onClick={() => void onClick()} {...more} />;
}

export function More({ all, label, drive, className = "", onAll }: { all: boolean; label: string; drive: string; className?: string; onAll: (all: boolean) => void }) {
  return (
    <button type="button" className={`space-link${className}`} data-drive={drive} aria-expanded={all} onClick={() => onAll(!all)}>
      {all ? "Fewer" : label}
    </button>
  );
}

export function useFirst<Row>(rows: Row[], most: number, slack: number): { shown: Row[]; long: boolean; all: boolean; onAll: (all: boolean) => void } {
  const [all, onAll] = useState(false);
  const long = rows.length > most + slack;
  return { shown: all || !long ? rows : rows.slice(0, most), long, all, onAll };
}
