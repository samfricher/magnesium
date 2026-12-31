export type Spot = { piece: number; from: number; to: number };
export type Found = { first: Spot; last: Spot; words: number; whole: boolean };

const FEWEST = 8;
const PIECE_ENDS = 1;
const WORD_ENDS = 2;

const squeezed = (text: string) => text.normalize("NFKD").toLowerCase().replace(/[\s\u00ad\p{P}\p{M}]+/gu, "");

type Laid = { text: string; spots: Spot[]; edges: number[] };

function laidOut(pieces: string[]): Laid {
  let text = "";
  const spots: Spot[] = [];
  const edges = [WORD_ENDS];
  pieces.forEach((words, piece) => {
    edges[text.length] ??= PIECE_ENDS;
    let from = 0;
    for (const char of words) {
      const kept = squeezed(char);
      const to = from + char.length;
      if (kept === "" && !/\p{M}/u.test(char)) edges[text.length] = WORD_ENDS;
      for (let n = 0; n < kept.length; n++) spots.push({ piece, from, to });
      text += kept;
      from = to;
    }
  });
  edges[text.length] = WORD_ENDS;
  return { text, spots, edges };
}

function placed({ text, edges }: Laid, wanted: string): number {
  let best = -1;
  let rank = -1;
  for (let at = text.indexOf(wanted); at !== -1; at = text.indexOf(wanted, at + 1)) {
    const opens = edges[at] ?? 0;
    const closes = edges[at + wanted.length] ?? 0;
    const here = opens && 1 + Math.min(opens, closes);
    if (here > rank) [best, rank] = [at, here];
  }
  return best;
}

export function citedIn(pieces: string[], cited: string): Found | null {
  const words = cited.trim().split(/\s+/).filter((word) => squeezed(word) !== "").slice(0, 40);
  const laid = laidOut(pieces);
  for (let count = words.length; count >= 1; count--) {
    for (let start = 0; start + count <= words.length; start++) {
      const wanted = squeezed(words.slice(start, start + count).join(""));
      if (wanted.length < FEWEST && count < words.length) continue;
      const at = placed(laid, wanted);
      const [first, last] = [laid.spots[at], laid.spots[at + wanted.length - 1]];
      if (first && last) return { first, last, words: count, whole: count === words.length };
    }
  }
  return null;
}
