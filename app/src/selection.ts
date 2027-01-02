import { withoutOpenMath } from "./render";

const QUOTE_MAX = 600;

export function selectedRange(): Range | null {
  const selection = window.getSelection();
  return selection && !selection.isCollapsed && selection.toString().trim() !== "" ? selection.getRangeAt(0) : null;
}

const elementOf = (node: Node) => (node instanceof Element ? node : node.parentElement);

function wordsIn(selected: Range): { words: string; maths: boolean } {
  const range = selected.cloneRange();
  const [first, last] = [range.startContainer, range.endContainer].map((node) => elementOf(node)?.closest(".formula"));
  if (first) range.setStartBefore(first);
  if (last) range.setEndAfter(last);
  const holder = document.createElement("div");
  holder.append(range.cloneContents());
  const formulas = holder.querySelectorAll<HTMLElement>(".formula[data-tex]");
  formulas.forEach((each) => each.replaceWith(each.closest(".formula-display") ? `$$${each.dataset.tex}$$` : `$${each.dataset.tex}$`));
  holder.querySelectorAll("button, .visually-hidden, [aria-hidden='true']").forEach((each) => each.remove());
  const around = elementOf(range.commonAncestorContainer);
  holder.style.cssText = `position:fixed;opacity:0;white-space:${around ? getComputedStyle(around).whiteSpace : "normal"}`;
  document.body.append(holder);
  const words = holder.innerText.trim();
  holder.remove();
  return { words, maths: formulas.length > 0 };
}

export function quotable(flat: string): string {
  if (flat.length <= QUOTE_MAX) return flat;
  const cut = flat.slice(0, QUOTE_MAX);
  return `${withoutOpenMath(cut.slice(0, Math.max(cut.lastIndexOf(" "), QUOTE_MAX - 40))).trimEnd()}…`;
}

export const passageIn = (range: Range): string => quotable(wordsIn(range).words.replace(/\s+/g, " "));

export function onCopyMaths(event: React.ClipboardEvent): void {
  if (event.target instanceof Element && event.target.closest("input, textarea, [contenteditable]")) return;
  const range = selectedRange();
  if (!range) return;
  const { words, maths } = wordsIn(range);
  if (!maths) return;
  event.clipboardData.setData("text/plain", words);
  event.preventDefault();
}
