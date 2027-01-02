import type { Reader } from "./prefs";

type Anchor = { el: Element; ms: number; at: number; from: number };

const AT_FOOT = 6;

const topOf = (el: Element) => el.getBoundingClientRect().top;
const piecesOf = (turn: Element) => Array.from(turn.querySelectorAll(":scope > :not(.tutor), :scope > .tutor > .prose > *"));

export const fromFootOf = (view: HTMLElement): number => view.scrollHeight - view.clientHeight - view.scrollTop;

export function readingSpot(viewOf: () => HTMLElement | null) {
  let following = true;
  let anchor: Anchor | null = null;
  let seen = 0;

  const turnsIn = (view: HTMLElement) => Array.from(view.querySelectorAll<HTMLElement>("article.turn"));
  const within = (view: HTMLElement, el: Element) => topOf(el) - topOf(view) + view.scrollTop;
  const look = (view: HTMLElement) => {
    seen = view.scrollTop;
    anchor = null;
    const line = topOf(view);
    for (const turn of turnsIn(view)) {
      if (turn.getBoundingClientRect().bottom <= line) continue;
      const at = piecesOf(turn).findIndex((piece) => piece.getBoundingClientRect().bottom > line);
      const el = piecesOf(turn)[at];
      if (el) return void (anchor = { el, ms: Number(turn.dataset.ms), at, from: within(view, el) });
    }
  };
  const hold = (view: HTMLElement) => {
    if (!anchor?.el.isConnected) return;
    const cutShort = view.scrollTop < seen && fromFootOf(view) < 1;
    const moved = Math.round(within(view, anchor.el) - anchor.from);
    if (moved !== 0) view.scrollTop = (cutShort ? seen : view.scrollTop) + moved;
  };
  const shown = () => {
    const view = viewOf();
    return view && view.clientHeight > 0 ? view : null;
  };

  return {
    follow: () => void (following = true),
    settle: () => {
      const view = shown();
      if (!view) return;
      following &&= view.scrollTop >= seen || fromFootOf(view) < AT_FOOT;
      if (following) view.scrollTop = view.scrollHeight;
      else hold(view);
      look(view);
    },
    scrolled: () => {
      const view = shown();
      if (!view) return;
      if (view.scrollTop === seen) return;
      hold(view);
      const fromFoot = fromFootOf(view);
      following = fromFoot < 1 || (fromFoot < AT_FOOT && view.scrollTop >= seen);
      look(view);
    },
    reader: (view: HTMLElement): Reader => ({
      fromFoot: Math.round(Math.max(0, fromFootOf(view))),
      words: anchor && { ms: anchor.ms, at: anchor.at, y: Math.round(topOf(anchor.el) - topOf(view)) },
    }),
    restore: ({ fromFoot, words }: Reader) => {
      const view = viewOf();
      if (!view) return;
      following = fromFoot < AT_FOOT;
      view.scrollTop = view.scrollHeight - view.clientHeight - fromFoot;
      const turn = !following && words && turnsIn(view).find((each) => Number(each.dataset.ms) >= words.ms);
      const el = turn && piecesOf(turn)[words.at];
      if (el) view.scrollTop += topOf(el) - topOf(view) - words.y;
      look(view);
    },
  };
}
