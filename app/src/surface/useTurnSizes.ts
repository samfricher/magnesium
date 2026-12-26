import { useEffect, useLayoutEffect, useRef, type RefObject } from "react";

import { useLatest, useStable } from "../stable";

const SLICE_MS = 6;
const REST_MS = 16;
const QUIET_MS = 300;
const SCREENS_AHEAD = 2;

type Heights = WeakMap<HTMLElement, number>;

const laterFrame = () => new Promise((done) => setTimeout(() => requestAnimationFrame(done), REST_MS));
const turnsIn = (section: HTMLElement) => (Array.from(section.children) as HTMLElement[]).filter((child) => child.matches("article.turn"));
const repliesIn = (turns: HTMLElement[]) => turns.flatMap((turn) => turn.querySelector<HTMLElement>(":scope:not(.open, .last) > .tutor > .prose") ?? []);
const looksOf = (section: HTMLElement) => `${section.clientWidth} ${getComputedStyle(section).fontSize} ${document.styleSheets.length} ${document.documentElement.style.cssText}`;
const padOf = (reply: HTMLElement) => parseFloat(getComputedStyle(reply).paddingTop);
const standsAt = (reply: HTMLElement) => reply.parentElement!.getBoundingClientRect().height - 2 * padOf(reply);
const isOff = (reply: HTMLElement, heights: Heights) => Math.abs(standsAt(reply) - (heights.get(reply) ?? Infinity)) > 1;
const isDrawn = (reply: HTMLElement) => reply.firstElementChild?.checkVisibility({ contentVisibilityAuto: true }) ?? true;

function read(reply: HTMLElement, heights: Heights): void {
  if (heights.has(reply)) return;
  const last = Array.from(reply.children)
    .reverse()
    .find((child) => child.getClientRects().length > 0);
  heights.set(reply, last ? last.getBoundingClientRect().bottom - reply.getBoundingClientRect().top - padOf(reply) : standsAt(reply));
}

function apply(section: HTMLElement, replies: HTMLElement[], heights: Heights): HTMLElement[] {
  for (const reply of replies.filter(isDrawn)) heights.set(reply, standsAt(reply));
  for (const reply of replies) reply.style.containIntrinsicBlockSize = `${heights.get(reply)}px`;
  void section.offsetHeight;
  return replies.filter((reply) => isOff(reply, heights));
}

function forgetDrawnHeight(reply: HTMLElement): void {
  reply.style.contentVisibility = "visible";
  void getComputedStyle(reply).contentVisibility;
  reply.style.contentVisibility = "";
}

type Shown = { inLesson: boolean; active: boolean; folded: boolean; drawn: boolean };

export function useTurnSizes(view: RefObject<HTMLElement>, section: RefObject<HTMLElement>, shown: Shown): void {
  const { inLesson, active, folded, drawn } = shown;
  const now = useLatest(shown);

  const known = useRef(new Map<string, Heights>());
  const heightsAt = (looks: string): Heights => {
    if (!known.current.has(looks)) known.current.set(looks, new WeakMap());
    return known.current.get(looks)!;
  };

  const firstMs = useRef<string | null>(null);
  const wasFolded = useRef(false);
  useLayoutEffect(() => {
    if (!section.current || !view.current) return;
    const page = section.current;
    const turns = turnsIn(page);
    const was = firstMs.current;
    const unfolded = wasFolded.current && !folded;
    firstMs.current = turns[0]?.dataset.ms ?? null;
    wasFolded.current = folded;
    const grewAbove = was !== null && was !== firstMs.current && inLesson && active && !folded;
    if (!grewAbove && !unfolded) return;
    const room = view.current.clientHeight * 1.5;
    if (!unfolded && view.current.scrollTop > room) return;
    const heights = heightsAt(looksOf(page));
    const above = repliesIn(unfolded ? turns : turns.slice(0, Math.max(0, turns.findIndex((turn) => turn.dataset.ms === was))));
    const sized: HTMLElement[] = [];
    for (let height = 0; above.length > 0 && height < room; height += heights.get(sized.at(-1)!)!) {
      sized.push(above.pop()!);
      read(sized.at(-1)!, heights);
    }
    apply(page, sized, heights).forEach(forgetDrawnHeight);
  });

  const sizedFor = useRef("");
  const newest = useRef(0);
  const scrolledAt = useRef(0);
  const sizeAll = async (page: HTMLElement, looks: string) => {
    const run = ++newest.current;
    const heights = heightsAt(looks);
    const replies = repliesIn(turnsIn(page));
    const slowly = async (waiting: HTMLElement[], act: (reply: HTMLElement) => void) => {
      while (waiting.length > 0) {
        do await laterFrame();
        while (performance.now() - scrolledAt.current < QUIET_MS);
        if (run !== newest.current) return false;
        if (!now.current.active || now.current.folded || looksOf(page) !== looks) {
          sizedFor.current = "";
          return false;
        }
        for (const until = performance.now() + SLICE_MS; waiting.length > 0 && performance.now() < until; ) act(waiting.shift()!);
      }
      return true;
    };
    const ready = await slowly(
      replies.filter((reply) => !heights.has(reply)),
      (reply) => read(reply, heights),
    );
    if (!ready) return;
    const held = apply(page, replies, heights);
    const stood = new Map(held.map((reply) => [reply, standsAt(reply)]));
    const forgotten = await slowly(held, (reply) => {
      reply.style.containIntrinsicBlockSize = `${stood.get(reply)}px`;
      forgetDrawnHeight(reply);
    });
    if (forgotten) apply(page, replies, heights);
  };

  const pending = useRef(0);
  const sizeSoon = () => (pending.current ||= requestAnimationFrame(size));
  const size = useStable(() => {
    pending.current = 0;
    const page = section.current;
    if (!page || !view.current || !("measured" in page.dataset) || !now.current.active || now.current.folded) return;
    const looks = looksOf(page);
    const turns = turnsIn(page);
    const heights = heightsAt(looks);
    const seen = view.current.getBoundingClientRect();
    const reach = seen.height * SCREENS_AHEAD;
    const near = [];
    for (const turn of turns.reverse()) {
      const box = turn.getBoundingClientRect();
      if (box.bottom < seen.top - reach) break;
      if (box.top < seen.bottom + reach) near.push({ turn, away: Math.max(0, seen.top - box.bottom, box.top - seen.bottom) });
    }
    const off = repliesIn(near.sort((a, b) => a.away - b.away).map(({ turn }) => turn)).filter((reply) => isOff(reply, heights));
    const taken: HTMLElement[] = [];
    for (const until = performance.now() + SLICE_MS; off.length > 0 && performance.now() < until; taken.push(off.shift()!)) read(off[0], heights);
    apply(page, taken, heights).forEach(forgetDrawnHeight);
    if (off.length > 0) return void sizeSoon();
    const state = `${looks} ${turns.at(-1)?.dataset.ms} ${turns.length}`;
    if (state !== sizedFor.current) void sizeAll(page, looks);
    sizedFor.current = state;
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
        sizeSoon();
      });
    });
    const sized = new ResizeObserver(sizeSoon);
    sized.observe(page);
    const styled = new MutationObserver(sizeSoon);
    styled.observe(document.documentElement, { attributes: true, attributeFilter: ["style", "class"] });
    const rewritten = new MutationObserver((changes) => {
      const turns = new Set(changes.map(({ target }) => (target as Element).closest<HTMLElement>("article.turn")));
      for (const reply of repliesIn([...turns].filter((turn) => turn !== null)))
        for (const heights of known.current.values()) if (heights.delete(reply)) sizedFor.current = "";
      if (sizedFor.current === "") sizeSoon();
    });
    rewritten.observe(page, { subtree: true, childList: true, attributeFilter: ["class"] });
    const onScroll = () => {
      scrolledAt.current = performance.now();
      sizeSoon();
    };
    el.addEventListener("scroll", onScroll, { passive: true });
    return () => {
      newest.current += 1;
      cancelAnimationFrame(first);
      sized.disconnect();
      styled.disconnect();
      rewritten.disconnect();
      el.removeEventListener("scroll", onScroll);
    };
  }, [drawn]);
  useEffect(() => void sizeSoon(), [active, folded]);
}
