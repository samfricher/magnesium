import { citedIn } from "../cite";

export type Cited = { path: string; text: string };

export const CITED_FROM_TOP = 0.12;

export const shownOnce = new WeakSet<Cited>();

export function citedRange(within: Element, words: string): Range | null {
  const walk = document.createTreeWalker(within, NodeFilter.SHOW_TEXT);
  const nodes: Text[] = [];
  while (walk.nextNode()) nodes.push(walk.currentNode as Text);
  const found = citedIn(nodes.map((node) => node.data), words);
  if (!found) return null;
  const range = document.createRange();
  range.setStart(nodes[found.first.piece], found.first.from);
  range.setEnd(nodes[found.last.piece], found.last.to);
  return range;
}
