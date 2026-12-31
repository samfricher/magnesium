import { citedIn } from "../cite";
import type { Cited } from "./DocView";

export const CITED_FROM_TOP = 0.12;

export const shownOnce = new WeakSet<Cited>();

export function citedRange(within: Element, words: string): Range | null {
  const walk = document.createTreeWalker(within, NodeFilter.SHOW_TEXT);
  const nodes: Text[] = [];
  while (walk.nextNode()) nodes.push(walk.currentNode as Text);
  const found = citedIn(nodes.map((node) => node.data), words);
  if (!found) return null;
  const [first, last] = [nodes[found.first.piece], nodes[found.last.piece]];
  if (!first || !last) return null;
  const range = document.createRange();
  range.setStart(first, found.first.from);
  range.setEnd(last, found.last.to);
  return range;
}
