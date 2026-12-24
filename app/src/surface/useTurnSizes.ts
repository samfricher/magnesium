import { useEffect, useLayoutEffect, useRef, type RefObject } from "react";

import { useLatest, useStable } from "../stable";

const SLICE_MS = 6;

const frame = () => new Promise((done) => requestAnimationFrame(done));
const turnsIn = (section: HTMLElement) => Array.from(section.querySelectorAll<HTMLElement>(":scope > article.turn"));

function heightOf(turn: HTMLElement): number {
  turn.dataset.sizing = "";
  return turn.offsetHeight;
}

const letGo = (turns: HTMLElement[]) => turns.forEach((turn) => delete turn.dataset.sizing);

async function sizeAbove(turns: HTMLElement[], room: number): Promise<void> {
  const sized: HTMLElement[] = [];
  for (let height = 0; turns.length > 0 && height < room; ) {
    const turn = turns.pop()!;
    height += heightOf(turn);
    sized.push(turn);
  }
  await frame();
  await frame();
  letGo(sized);
}

function outOfView(section: HTMLElement, view: HTMLElement): HTMLElement[] {
  const seen = view.getBoundingClientRect();
  const turns = turnsIn(section).map((turn, n) => ({ turn, n, box: turn.getBoundingClientRect() }));
  const reading = Math.max(0, turns.findIndex(({ box }) => box.bottom > seen.top));
  return turns
    .filter(({ box }) => box.bottom <= seen.top || box.top >= seen.bottom)
    .sort((a, b) => Math.abs(a.n - reading) - Math.abs(b.n - reading))
    .map(({ turn }) => turn);
}

type Shown = { inLesson: boolean; active: boolean; folded: boolean; drawn: boolean };

export function useTurnSizes(view: RefObject<HTMLElement>, section: RefObject<HTMLElement>, shown: Shown): void {
  const { inLesson, active, folded, drawn } = shown;
  const now = useLatest(shown);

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
    if (unfolded) void sizeAbove(turns, room);
    else if (view.current.scrollTop <= room) void sizeAbove(turns.slice(0, Math.max(0, turns.findIndex((turn) => turn.dataset.ms === was))), room);
  });

  const sizedFor = useRef("");
  const newest = useRef(0);
  const size = useStable(async () => {
    const page = section.current;
    if (!page || !view.current || !drawn) return;
    const first = !("measured" in page.dataset);
    if (folded) return void (page.dataset.measured = "");
    if (!active && !first) return;
    const looks = `${page.clientWidth} ${getComputedStyle(page).fontSize} ${document.documentElement.style.cssText}`;
    if (looks === sizedFor.current) return;
    sizedFor.current = looks;
    const run = ++newest.current;
    const stopped = () => {
      if (run !== newest.current) return true;
      const away = now.current.folded || (!first && !now.current.active);
      if (away) sizedFor.current = "";
      return away;
    };
    if (first) {
      await frame();
      await frame();
      if (!stopped()) page.dataset.measured = "";
      return;
    }
    const waiting = outOfView(page, view.current);
    for (let slice: HTMLElement[] = []; waiting.length + slice.length > 0; ) {
      await frame();
      letGo(slice);
      slice = [];
      if (stopped()) return;
      const until = performance.now() + SLICE_MS;
      while (waiting.length > 0 && (slice.length === 0 || performance.now() < until)) {
        const turn = waiting.shift()!;
        heightOf(turn);
        slice.push(turn);
      }
    }
  });

  useEffect(() => {
    const page = section.current;
    if (!page) return;
    delete page.dataset.measured;
    sizedFor.current = "";
    if (!drawn) return;
    void size();
    const sized = new ResizeObserver(size);
    sized.observe(page);
    const styled = new MutationObserver(size);
    styled.observe(document.documentElement, { attributes: true, attributeFilter: ["style", "class"] });
    return () => {
      newest.current += 1;
      sized.disconnect();
      styled.disconnect();
    };
  }, [drawn]);
  useEffect(() => void size(), [active, folded]);
}
