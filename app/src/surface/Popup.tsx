import { useEffect, useRef, type ReactNode } from "react";

import { stepRows } from "../pages/Margin";
import { useStable } from "../stable";

type Props = { id: string; className: string; role: "menu" | "dialog"; label: string; busy?: boolean; onOpen?: () => void; children: ReactNode };

export const toggleMenu = (id: string): void => void document.getElementById(id)?.togglePopover();

export function Popup({ id, className, role, label, busy, onOpen, children }: Props) {
  const box = useRef<HTMLDivElement>(null);
  const opened = useStable(() => {
    if (!box.current?.matches(":popover-open")) return;
    onOpen?.();
    (box.current.querySelector<HTMLElement>('input[type="search"]') ?? box.current.querySelector<HTMLElement>("[data-nav].on") ?? box.current.querySelector<HTMLElement>("[data-nav]") ?? box.current).focus({ preventScroll: true });
  });
  useEffect(() => {
    const { current } = box;
    current?.addEventListener("toggle", opened);
    return () => current?.removeEventListener("toggle", opened);
  }, []);

  const onKeyDown = (event: React.KeyboardEvent) => {
    if (event.key === "Escape") event.stopPropagation();
    const at = document.activeElement;
    const rows = Array.from(event.currentTarget.querySelectorAll<HTMLElement>("[data-nav]")).filter((row) => row.checkVisibility());
    stepRows(event, rows, true, at);
  };
  return (
    <div {...{ popover: "auto" }} id={id} ref={box} tabIndex={-1} className={`popup ${className}`} role={role} aria-label={label} aria-busy={busy} onKeyDown={onKeyDown}>
      {children}
    </div>
  );
}
