type Anchor = { el: HTMLElement; ms: string | null; at: number; y: number };

export type Reader = { fromFoot: number; turn: { ms: string; y: number } | null };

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
    for (const piece of Array.from(part.children)) {
      if (piece.getBoundingClientRect().bottom <= line) continue;
      const prose = piece.classList.contains("tutor") ? proseOf(part) : null;
      if (!prose) return held(piece, -1);
      if (!isDrawn(prose.firstElementChild)) continue;
      const blocks = Array.from(prose.children);
      const at = blocks.findIndex((block) => block.getBoundingClientRect().bottom > line);
      return at >= 0 ? held(blocks[at], at) : held(piece, -1);
    }
  }
  return null;
}

function anchorNow(section: HTMLElement, anchor: Anchor): HTMLElement | null {
  if (anchor.ms !== null && section.classList.contains("folded")) return null;
  if (anchor.el.isConnected) return anchor.el;
  if (anchor.ms === null || anchor.at < 0) return null;
  const turn = section.querySelector(`:scope > article.turn[data-ms="${anchor.ms}"]`);
  const found = turn ? proseOf(turn)?.children[anchor.at] : null;
  return found instanceof HTMLElement ? found : null;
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
      const turn = anchor?.el.closest<HTMLElement>("article.turn");
      return {
        fromFoot: Math.round(Math.max(0, fromFootOf(shown))),
        turn: turn?.dataset.ms ? { ms: turn.dataset.ms, y: Math.round(topOf(turn) - topOf(shown)) } : null,
      };
    },
    restore: ({ fromFoot, turn }) => {
      const shown = view();
      const page = section();
      if (!shown || !page) return;
      following = fromFoot < AT_FOOT;
      resting = false;
      shown.scrollTop = shown.scrollHeight;
      if (!following) shown.scrollTop -= fromFoot;
      const el = turn && !following && page.querySelector(`:scope > article.turn[data-ms="${turn.ms}"]`);
      if (el) shown.scrollTop += topOf(el) - topOf(shown) - turn.y;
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
