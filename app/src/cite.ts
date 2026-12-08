export type Spot = { piece: number; from: number; to: number };
export type Found = { first: Spot; last: Spot; words: number; whole: boolean };

const FEWEST = 8;

function squeezed(char: string): string {
  return char.normalize("NFKC").toLowerCase().replace(/[\s\u00ad\p{P}]+/gu, "");
}

type Laid = { text: string; spots: Spot[]; opens: number[]; closes: number[] };

const NONE = 0;
const PIECE = 1;
const GAP = 2;

function laidOut(pieces: string[]): Laid {
  let text = "";
  const spots: Spot[] = [];
  const opens: number[] = [];
  const closes: number[] = [];
  const closed = (edge: number) => {
    if (closes.length > 0) closes[closes.length - 1] = Math.max(closes[closes.length - 1], edge);
  };
  let edge = GAP;
  pieces.forEach((piece, at) => {
    edge = Math.max(edge, PIECE);
    let from = 0;
    for (const char of piece) {
      const to = from + char.length;
      const kept = squeezed(char);
      if (kept === "") {
        edge = GAP;
        closed(GAP);
      }
      for (const one of kept) {
        text += one;
        spots.push({ piece: at, from, to });
        opens.push(edge);
        closes.push(NONE);
        edge = NONE;
      }
      from = to;
    }
    closed(PIECE);
  });
  closed(GAP);
  return { text, spots, opens, closes };
}

function placed({ text, opens, closes }: Laid, wanted: string): number {
  let best = -1;
  let rank = -1;
  for (let at = text.indexOf(wanted); at !== -1; at = text.indexOf(wanted, at + 1)) {
    const open = opens[at];
    const close = closes[at + wanted.length - 1];
    const here = open === NONE ? 0 : close === NONE ? 1 : Math.min(open, close) + 1;
    if (here > rank) {
      best = at;
      rank = here;
    }
    if (rank === GAP + 1) break;
  }
  return best;
}

export function citedIn(pieces: string[], cited: string): Found | null {
  const words = cited.trim().split(/\s+/).filter((word) => squeezed(word) !== "").slice(0, 40);
  if (words.length === 0) return null;
  const laid = laidOut(pieces);
  for (let count = words.length; count >= 1; count--) {
    for (let start = 0; start + count <= words.length; start++) {
      const wanted = squeezed(words.slice(start, start + count).join(""));
      if (wanted.length < FEWEST && count < words.length) continue;
      const at = placed(laid, wanted);
      if (at === -1) continue;
      return { first: laid.spots[at], last: laid.spots[at + wanted.length - 1], words: count, whole: count === words.length };
    }
  }
  return null;
}
