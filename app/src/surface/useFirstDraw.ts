import { useEffect, type RefObject } from "react";

export function useFirstDraw(section: RefObject<HTMLElement>, drawn: boolean): void {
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
