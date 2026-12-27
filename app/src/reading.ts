import type { LessonPage } from "./types";

type Anchor = { el: HTMLElement; ms: string | null; at: number; y: number };

type Held = { ms: string; at: number; y: number };

export type Reader = { fromFoot: number; words: Held | null };

export type Spot = {
  follow: () => void;
  wrote: () => void;
  reader: () => Reader;
  restore: (reader: Reader) => void;
  settle: () => void;
  scrolled: () => boolean;
};

export const AT_FOOT = 6;
const MOVED = 0.5;

const AT_TOP: Reader = { fromFoot: Infinity, words: null };

export function foundIn({ turns, before_ms }: Pick<LessonPage, "turns" | "before_ms">, { fromFoot, words }: Reader): Reader {
  const turn = words && turns.find(({ ms }) => ms >= Number(words.ms));
  if (!turn || fromFoot < AT_FOOT) return { fromFoot, words: null };
  return before_ms !== undefined && Number(words.ms) <= before_ms ? AT_TOP : { fromFoot, words: { ...words, ms: String(turn.ms) } };
}

export const fromFootOf = (view: HTMLElement) => view.scrollHeight - view.clientHeight - view.scrollTop;

const topOf = (el: Element) => el.getBoundingClientRect().top;
const sizeOf = (view: HTMLElement) => `${view.clientWidth} ${view.clientHeight}`;

const proseOf = (turn: Element) => turn.querySelector<HTMLElement>(":scope > .tutor > .prose");
const isDrawn = (el: Element | null) => el?.checkVisibility({ contentVisibilityAuto: true }) ?? true;

function anchorAt(view: HTMLElement, section: HTMLElement): Anchor | null {
  const line = view.getBoundingClientRect().top;
  const folded = section.classList.contains("folded");
  for (const part of Array.from(section.children) as HTMLElement[]) {
    const turn = part.matches("article.turn");
    if ((folded && turn) || part.matches(".foot.raised, .head, .earlier-note") || part.getClientRects().length === 0 || part.getBoundingClientRect().bottom <= line) continue;
    const ms = turn ? (part.dataset.ms ?? null) : null;
    const held = (el: Element, at: number): Anchor => ({ el: el as HTMLElement, ms, at, y: el.getBoundingClientRect().top });
    if (ms === null) return held(part, -1);
    const pieces = Array.from(part.children);
    for (const [at, piece] of pieces.entries()) {
      if (piece.getBoundingClientRect().bottom <= line) continue;
      const fromEnd = at - pieces.length;
      const prose = piece.classList.contains("tutor") ? proseOf(part) : null;
      if (!prose) return held(piece, fromEnd);
      if (!isDrawn(prose.firstElementChild)) continue;
      const blocks = Array.from(prose.children);
      const block = blocks.findIndex((one) => one.getBoundingClientRect().bottom > line);
      return block >= 0 ? held(blocks[block], block) : held(piece, fromEnd);
    }
  }
  return null;
}

function wordsAt(section: HTMLElement, ms: string, at: number): HTMLElement | null {
  const turn = section.querySelector(`:scope > article.turn[data-ms="${ms}"]`);
  const found = turn && (at < 0 ? turn.children[turn.children.length + at] : proseOf(turn)?.children[at]);
  return found instanceof HTMLElement ? found : null;
}

function anchorNow(section: HTMLElement, anchor: Anchor): HTMLElement | null {
  if (anchor.ms !== null && section.classList.contains("folded")) return null;
  if (anchor.el.isConnected) return anchor.el;
  return anchor.ms === null || anchor.at < 0 ? null : wordsAt(section, anchor.ms, anchor.at);
}

export function readingSpot(view: () => HTMLElement | null, section: () => HTMLElement | null): Spot {
  let following = true;
  let resting = false;
  let writing = false;
  let strokes = 0;
  let seenTop = 0;
  let seenMost = 0;
  let seenSize = "";
  let anchor: Anchor | null = null;

  const look = (shown: HTMLElement, page: HTMLElement, keep = false) => {
    seenTop = shown.scrollTop;
    seenMost = shown.scrollHeight - shown.clientHeight;
    seenSize = sizeOf(shown);
    if (!keep) anchor = anchorAt(shown, page);
  };
  const apply = (shown: HTMLElement, page: HTMLElement) => {
    const most = shown.scrollHeight - shown.clientHeight;
    const cutShort = !following && most < seenMost - MOVED && most < seenTop;
    const scrolledBy = cutShort ? 0 : shown.scrollTop - seenTop;
    const moved = Math.abs(scrolledBy) > MOVED;
    const resized = sizeOf(shown) !== seenSize;
    if (resized || Math.abs(most - seenMost) > MOVED || (writing && moved)) resting = false;
    if (moved && !writing) {
      const fromFoot = fromFootOf(shown);
      const near = fromFoot < AT_FOOT;
      if (scrolledBy < 0) following = fromFoot <= MOVED || (following && (resized || (resting && near)));
      else if (!following && near) following = resting = true;
    }
    let notDrawnYet = false;
    if (following) {
      if (!resting) shown.scrollTop = shown.scrollHeight;
    } else if (anchor) {
      const el = anchorNow(page, anchor);
      if (el && el.getClientRects().length > 0) {
        const by = Math.round(el.getBoundingClientRect().top - (anchor.y - scrolledBy));
        if (by !== 0) shown.scrollBy(0, by);
        notDrawnYet = !moved && !isDrawn(el);
      }
      if (cutShort && fromFootOf(shown) < AT_FOOT) following = resting = true;
    }
    look(shown, page, notDrawnYet);
  };
  const both = (): [HTMLElement, HTMLElement] | null => {
    const shown = view();
    const page = section();
    return shown && page && shown.clientHeight > 0 ? [shown, page] : null;
  };

  return {
    follow: () => {
      following = true;
      resting = false;
    },
    wrote: () => {
      writing = following;
      const stroke = ++strokes;
      requestAnimationFrame(() =>
        requestAnimationFrame(() => {
          if (stroke === strokes) writing = false;
        }),
      );
    },
    reader: () => {
      const shown = view()!;
      const el = anchor && anchorNow(section()!, anchor);
      return {
        fromFoot: Math.round(Math.max(0, fromFootOf(shown))),
        words: el && anchor?.ms ? { ms: anchor.ms, at: anchor.at, y: Math.round(topOf(el) - topOf(shown)) } : null,
      };
    },
    restore: ({ fromFoot, words }) => {
      const shown = view();
      const page = section();
      if (!shown || !page) return;
      following = fromFoot < AT_FOOT;
      resting = false;
      shown.scrollTop = shown.scrollHeight;
      if (!following) shown.scrollTop = Math.max(0, shown.scrollTop - fromFoot);
      const el = words && !following && wordsAt(page, words.ms, words.at);
      if (el) shown.scrollTop += topOf(el) - topOf(shown) - words.y;
      look(shown, page);
    },
    settle: () => {
      const found = both();
      if (found) apply(...found);
    },
    scrolled: () => {
      const found = both();
      if (!found || Math.abs(found[0].scrollTop - seenTop) <= MOVED) return false;
      apply(...found);
      return true;
    },
  };
}
