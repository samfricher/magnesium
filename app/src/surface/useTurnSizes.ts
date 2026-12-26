import { useEffect, useLayoutEffect, useRef, type RefObject } from "react";

import { useLatest, useStable } from "../stable";

const SLICE_MS = 6;
const SCREENS_AHEAD = 2;

const frame = () => new Promise((done) => requestAnimationFrame(done));
const turnsIn = (section: HTMLElement) => (Array.from(section.children) as HTMLElement[]).filter((child) => child.matches("article.turn"));
const looksOf = (section: HTMLElement) => `${section.clientWidth} ${getComputedStyle(section).fontSize} ${document.documentElement.style.cssText}`;

function nearIn(section: HTMLElement, view: HTMLElement): HTMLElement[] {
  const seen = view.getBoundingClientRect();
  const reach = seen.height * SCREENS_AHEAD;
  const near = [];
  for (const turn of turnsIn(section).reverse()) {
    const box = turn.getBoundingClientRect();
    if (box.bottom < seen.top - reach) break;
    if (box.top < seen.bottom + reach) near.push({ turn, away: Math.max(0, seen.top - box.bottom, box.top - seen.bottom) });
  }
  return near.sort((a, b) => a.away - b.away).map(({ turn }) => turn);
}

type Shown = { inLesson: boolean; active: boolean; folded: boolean; drawn: boolean };

export function useTurnSizes(view: RefObject<HTMLElement>, section: RefObject<HTMLElement>, shown: Shown): void {
  const { inLesson, active, folded, drawn } = shown;
  const now = useLatest(shown);

  const known = useRef(new WeakSet<HTMLElement>());
  const heightOf = (turn: HTMLElement): number => {
    known.current.add(turn);
    turn.dataset.sizing = "";
    void frame()
      .then(frame)
      .then(() => delete turn.dataset.sizing);
    return turn.offsetHeight;
  };
  const sizeAbove = (turns: HTMLElement[], room: number) => {
    for (let height = 0; turns.length > 0 && height < room; ) height += heightOf(turns.pop()!);
  };

  const firstMs = useRef<string | null>(null);
  const wasFolded = useRef(false);
  useLayoutEffect(() => {
    if (!section.current || !view.current) return;
    const turns = turnsIn(section.current);
    const was = firstMs.current;
    const unfolded = wasFolded.current && !folded;
    firstMs.current = turns[0]?.dataset.ms ?? null;
    wasFolded.current = folded;
    const grewAbove = was !== null && was !== firstMs.current && inLesson && active && !folded;
    if (!grewAbove && !unfolded) return;
    const room = view.current.clientHeight * 1.5;
    if (unfolded) sizeAbove(turns, room);
    else if (view.current.scrollTop <= room) sizeAbove(turns.slice(0, Math.max(0, turns.findIndex((turn) => turn.dataset.ms === was))), room);
  });

  const sizedFor = useRef("");
  const pending = useRef(0);
  const sizeSoon = () => (pending.current ||= requestAnimationFrame(sizeNear));
  const sizeNear = useStable(() => {
    pending.current = 0;
    const page = section.current;
    if (!page || !view.current || !("measured" in page.dataset) || !now.current.active || now.current.folded) return;
    const looks = looksOf(page);
    if (looks !== sizedFor.current) known.current = new WeakSet();
    sizedFor.current = looks;
    const near = nearIn(page, view.current);
    const until = performance.now() + SLICE_MS;
    for (const turn of near) {
      if (known.current.has(turn)) continue;
      if ("sizing" in turn.dataset || performance.now() >= until) return void sizeSoon();
      heightOf(turn);
    }
  });

  useEffect(() => {
    const page = section.current;
    const el = view.current;
    if (!page || !el) return;
    delete page.dataset.measured;
    if (!drawn) return;
    let first = requestAnimationFrame(() => {
      first = requestAnimationFrame(() => {
        page.dataset.measured = "";
        if (now.current.folded) return;
        sizedFor.current = looksOf(page);
        known.current = new WeakSet(turnsIn(page));
      });
    });
    const sized = new ResizeObserver(sizeSoon);
    sized.observe(page);
    const styled = new MutationObserver(sizeSoon);
    styled.observe(document.documentElement, { attributes: true, attributeFilter: ["style", "class"] });
    el.addEventListener("scroll", sizeSoon, { passive: true });
    return () => {
      cancelAnimationFrame(first);
      sized.disconnect();
      styled.disconnect();
      el.removeEventListener("scroll", sizeSoon);
    };
  }, [drawn]);
  useEffect(() => void sizeSoon(), [active, folded]);
}
