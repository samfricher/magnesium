export type Spot = { piece: number; from: number; to: number };
export type Found = { first: Spot; last: Spot; words: number; whole: boolean };

const FEWEST = 8;

function squeezed(char: string): string {
  return char.normalize("NFKC").toLowerCase().replace(/[\s\u00ad\p{P}]+/gu, "");
}

function laidOut(pieces: string[]): { text: string; spots: Spot[] } {
  let text = "";
  const spots: Spot[] = [];
  pieces.forEach((piece, at) => {
    let from = 0;
    for (const char of piece) {
      const to = from + char.length;
      for (const kept of squeezed(char)) {
        text += kept;
        spots.push({ piece: at, from, to });
      }
      from = to;
    }
  });
  return { text, spots };
}

export function citedIn(pieces: string[], cited: string): Found | null {
  const words = cited.trim().split(/\s+/).filter((word) => squeezed(word) !== "").slice(0, 40);
  if (words.length === 0) return null;
  const { text, spots } = laidOut(pieces);
  for (let count = words.length; count >= 1; count--) {
    for (let start = 0; start + count <= words.length; start++) {
      const wanted = squeezed(words.slice(start, start + count).join(""));
      if (wanted.length < FEWEST && count < words.length) continue;
      const at = text.indexOf(wanted);
      if (at === -1) continue;
      return { first: spots[at], last: spots[at + wanted.length - 1], words: count, whole: count === words.length };
    }
  }
  return null;
}
