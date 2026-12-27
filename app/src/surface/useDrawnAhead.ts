import { useEffect, useLayoutEffect, useRef, type RefObject } from "react";

const AHEAD = "200% 0px";

export function useDrawnAhead(view: RefObject<HTMLElement>, section: RefObject<HTMLElement>, turns: number, settle: () => void): void {
  const near = useRef<IntersectionObserver | null>(null);
  const drawn = turns > 0;
  useLayoutEffect(() => {
    if (!view.current || !drawn) return;
    const mark = (seen: IntersectionObserverEntry[]) => {
      for (const { target, isIntersecting } of seen) target.toggleAttribute("data-near", isIntersecting);
      settle();
    };
    near.current = new IntersectionObserver(mark, { root: view.current, rootMargin: AHEAD });
    return () => near.current?.disconnect();
  }, [drawn]);
  useLayoutEffect(() => {
    section.current?.querySelectorAll(":scope > article.turn").forEach((turn) => near.current?.observe(turn));
  }, [turns]);

  useEffect(() => {
    const page = section.current;
    if (!page || !drawn) return;
    let frame = requestAnimationFrame(() => {
      frame = requestAnimationFrame(() => (page.dataset.measured = ""));
    });
    return () => {
      cancelAnimationFrame(frame);
      delete page.dataset.measured;
    };
  }, [drawn]);
}
