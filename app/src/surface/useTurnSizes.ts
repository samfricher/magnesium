import { useEffect, useLayoutEffect, useRef, type RefObject } from "react";

import { useLatest } from "../stable";

const SIZING_MS = 6;

const turnsIn = (section: HTMLElement) => Array.from(section.querySelectorAll<HTMLElement>(":scope > article.turn"));

function sizeBefore(turns: HTMLElement[], end: number, room: number): void {
  const sized: HTMLElement[] = [];
  let height = 0;
  for (let n = end - 1; n >= 0 && height < room; n--) {
    turns[n].dataset.sizing = "";
    height += turns[n].offsetHeight;
    sized.push(turns[n]);
  }
  if (sized.length > 0) requestAnimationFrame(() => requestAnimationFrame(() => sized.forEach((turn) => delete turn.dataset.sizing)));
}

type Shown = { inLesson: boolean; active: boolean; folded: boolean; drawn: boolean; unloaded: number };

export function useTurnSizes(view: RefObject<HTMLElement>, section: RefObject<HTMLElement>, shown: Shown): void {
  const { inLesson, active, folded, drawn, unloaded } = shown;
  const now = useLatest(shown);

  const firstMs = useRef<string | null>(null);
  const wasFolded = useRef(false);
  useLayoutEffect(() => {
    if (!section.current || !view.current) return;
    const turns = turnsIn(section.current);
    const room = view.current.clientHeight * 1.5;
    const was = firstMs.current;
    const unfolded = wasFolded.current && !folded;
    firstMs.current = turns[0]?.dataset.ms ?? null;
    wasFolded.current = folded;
    const grewAbove = was !== null && was !== firstMs.current && inLesson && active && !folded && view.current.scrollTop <= room;
    if (grewAbove) sizeBefore(turns, turns.findIndex((turn) => turn.dataset.ms === was), room);
    if (unfolded) sizeBefore(turns, turns.length, room);
  });

  const wake = useRef(() => {});
  const sizeAgain = useRef(() => {});
  useEffect(() => {
    const page = section.current;
    if (!page) return;
    delete page.dataset.measured;
    if (!drawn) return;
    let frame = 0;
    let waiting: HTMLElement[] = [];
    let sizing: HTMLElement[] = [];
    let owed = true;
    const letGo = () => {
      for (const turn of sizing) delete turn.dataset.sizing;
      sizing = [];
      frame = 0;
    };
    const halt = () => {
      cancelAnimationFrame(frame);
      letGo();
      waiting = [];
    };
    const sizeNext = () => {
      letGo();
      if (!now.current.active || now.current.folded) {
        waiting = [];
        owed = true;
        return;
      }
      const until = performance.now() + SIZING_MS;
      while (waiting.length > 0 && (sizing.length === 0 || performance.now() < until)) {
        const turn = waiting.shift()!;
        turn.dataset.sizing = "";
        void turn.offsetHeight;
        sizing.push(turn);
      }
      if (sizing.length > 0) frame = requestAnimationFrame(sizeNext);
    };
    const sizeAway = () => {
      const seen = view.current?.getBoundingClientRect();
      if (!seen) return;
      const turns = turnsIn(page).map((turn, n) => ({ turn, n, box: turn.getBoundingClientRect() }));
      const reading = Math.max(0, turns.findIndex(({ box }) => box.bottom > seen.top));
      waiting = turns
        .filter(({ box }) => box.bottom <= seen.top || box.top >= seen.bottom)
        .sort((a, b) => Math.abs(a.n - reading) - Math.abs(b.n - reading))
        .map(({ turn }) => turn);
      frame = requestAnimationFrame(sizeNext);
    };
    const measured = () => {
      page.dataset.measured = "";
      frame = 0;
    };
    const measure = () => {
      if (!owed) return;
      if (now.current.folded) {
        halt();
        return measured();
      }
      const whole = !("measured" in page.dataset);
      if (!now.current.active && !whole) return;
      owed = false;
      halt();
      if (!whole) return sizeAway();
      frame = requestAnimationFrame(() => (frame = requestAnimationFrame(measured)));
    };
    const at = () => `${page.clientWidth} ${getComputedStyle(page).fontSize} ${document.documentElement.style.cssText}`;
    let measuredAt = at();
    const check = () => {
      if (!now.current.active) return;
      const here = at();
      if (here !== measuredAt) owed = true;
      measuredAt = here;
      measure();
    };
    wake.current = () => {
      if (now.current.folded && frame !== 0) owed = true;
      if (now.current.folded) measure();
      else check();
    };
    sizeAgain.current = () => {
      owed = true;
      measure();
    };
    const sized = new ResizeObserver(check);
    sized.observe(page);
    const styled = new MutationObserver(check);
    styled.observe(document.documentElement, { attributes: true, attributeFilter: ["style", "class"] });
    measure();
    return () => {
      halt();
      sized.disconnect();
      styled.disconnect();
      wake.current = sizeAgain.current = () => {};
    };
  }, [drawn]);

  useEffect(() => {
    if (active || folded) wake.current();
  }, [active, folded]);

  const unloadedWas = useRef(0);
  useEffect(() => {
    if (unloaded < unloadedWas.current) sizeAgain.current();
    unloadedWas.current = unloaded;
  }, [unloaded]);
}
