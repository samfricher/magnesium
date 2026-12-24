import { useEffect, useLayoutEffect, useRef, type ReactNode } from "react";

import { tabId } from "./Tabs";

export function TabPage({ tab, front, children }: { tab: string; front: boolean; children: ReactNode }) {
  const box = useRef<HTMLDivElement>(null);
  const lastIn = useRef<HTMLElement | null>(null);
  const leftOn = useRef<HTMLElement | null>(null);

  useLayoutEffect(() => {
    const page = box.current!;
    if (!front) {
      leftOn.current = lastIn.current;
      if (page.contains(document.activeElement)) (document.activeElement as HTMLElement).blur();
    }
    page.toggleAttribute("inert", !front);
  }, [front]);

  useEffect(() => {
    if (front && leftOn.current?.isConnected) leftOn.current.focus({ preventScroll: true });
  }, [front]);

  return (
    <div ref={box} className={`view${front ? " in-front" : ""}`} role="tabpanel" aria-labelledby={tabId(tab)} onFocus={(event) => (lastIn.current = event.target)}>
      {children}
    </div>
  );
}
