import { withoutOpenMath } from "./render";

const QUOTE_MAX = 600;
const BLOCK = /^(P|LI|UL|OL|DIV|H[1-6]|BLOCKQUOTE|PRE|TABLE|TR|TD|TH|FIGURE|HR|BR)$/;

export function selecting(): boolean {
  const selection = window.getSelection();
  return selection !== null && !selection.isCollapsed && selection.toString().trim() !== "";
}

const holderOf = ({ commonAncestorContainer: common }: Range) => (common instanceof Element ? common : common.parentElement);
const rootOf = (range: Range): Node => holderOf(range)?.closest(".formula") ?? range.commonAncestorContainer;
const texOf = (node: Element) => (node.classList.contains("formula") ? node.getAttribute("data-tex") : null);

function pickedOf(range: Range, node: Node): string {
  const text = node.textContent ?? "";
  return text.slice(node === range.startContainer ? range.startOffset : 0, node === range.endContainer ? range.endOffset : text.length);
}

export function selectedWords(range: Range): string {
  const out: string[] = [];
  const walk = (node: Node) => {
    if (!range.intersectsNode(node)) return;
    if (node.nodeType === Node.TEXT_NODE) return void out.push(pickedOf(range, node));
    if (!(node instanceof Element)) return;
    if (node.classList.contains("visual")) return void out.push(` ${node.querySelector(".vis-title")?.textContent ?? ""} `);
    const tex = texOf(node);
    if (tex) return void out.push(node.closest(".formula-display") ? ` $$${tex}$$ ` : `$${tex}$`);
    if (BLOCK.test(node.tagName)) out.push(" ");
    node.childNodes.forEach(walk);
  };
  walk(rootOf(range));
  return out.join("").replace(/\s+/g, " ").trim();
}

export function quotable(selected: string): string {
  const flat = selected.replace(/\s+/g, " ").trim();
  if (flat.length <= QUOTE_MAX) return flat;
  const cut = flat.slice(0, QUOTE_MAX);
  return `${withoutOpenMath(cut.slice(0, Math.max(cut.lastIndexOf(" "), QUOTE_MAX - 40))).trimEnd()}…`;
}

type Copied = { kind: "words" | "kept" | "maths" | "display" | "line" | "cell" | "block"; text?: string };

export function joinCopied(pieces: Copied[]): string {
  let out = "";
  let gap: "" | " " | "\t" | "\n" | "\n\n" = "";
  const widen = (next: typeof gap) => {
    if (next.startsWith("\n") ? next.length > gap.length || !gap.startsWith("\n") : gap === "" || (gap === " " && next === "\t")) gap = next;
  };
  const put = (text: string) => {
    if (text === "") return;
    out += (out === "" ? "" : gap) + text;
    gap = "";
  };
  for (const piece of pieces) {
    const text = piece.text ?? "";
    if (piece.kind === "block") widen("\n\n");
    else if (piece.kind === "line") widen("\n");
    else if (piece.kind === "cell") widen("\t");
    else if (piece.kind === "kept") put(text);
    else if (piece.kind === "maths") put(`$${text.trim()}$`);
    else if (piece.kind === "display") {
      widen("\n\n");
      put(`$$${text.trim()}$$`);
      widen("\n\n");
    } else {
      if (/^\s/.test(text)) widen(" ");
      put(text.replace(/\s+/g, " ").trim());
      if (/\S\s+$/.test(text)) widen(" ");
    }
  }
  return out;
}

const PARAGRAPH = /^(P|H[1-6]|BLOCKQUOTE|PRE|TABLE|UL|OL|DIV|FIGURE|ARTICLE|SECTION)$/;
const UNSEEN = "button, .visually-hidden, [aria-hidden='true'], [data-lifted]";

function copiedWords(range: Range): string | null {
  const out: Copied[] = [];
  let maths = false;
  const walk = (node: Node, kept: boolean) => {
    if (!range.intersectsNode(node)) return;
    if (node.nodeType === Node.TEXT_NODE) return void out.push({ kind: kept ? "kept" : "words", text: pickedOf(range, node) });
    if (!(node instanceof Element)) return;
    const tex = texOf(node);
    if (tex !== null) {
      maths = true;
      out.push({ kind: node.closest(".formula-display") ? "display" : "maths", text: tex });
      return;
    }
    if (node.matches(UNSEEN)) return;
    const tag = node.tagName;
    if (tag === "BR") return void out.push({ kind: "line" });
    const paragraph = PARAGRAPH.test(tag) && !(node.parentElement?.tagName === "LI" && /^(UL|OL|P)$/.test(tag));
    const around: Copied["kind"] | null = paragraph ? "block" : /^(LI|TR|UL|OL|P)$/.test(tag) ? "line" : /^(TD|TH)$/.test(tag) ? "cell" : null;
    if (around) out.push({ kind: around });
    if (tag === "LI" && range.isPointInRange(node, 0)) out.push({ kind: "words", text: `${markerOf(node)} ` });
    node.childNodes.forEach((child) => walk(child, kept || tag === "PRE"));
    if (around && around !== "cell") out.push({ kind: around });
  };
  walk(rootOf(range), holderOf(range)?.closest("pre") != null);
  return maths ? joinCopied(out) : null;
}

function markerOf(item: Element): string {
  const list = item.parentElement;
  if (list?.tagName !== "OL") return "-";
  const first = Number(list.getAttribute("start") ?? 1);
  return `${first + Array.from(list.children).filter((each) => each.tagName === "LI").indexOf(item)}.`;
}

export function onCopyMaths(event: { target: EventTarget | null; clipboardData: DataTransfer | null; preventDefault: () => void }): void {
  if (event.target instanceof Element && event.target.closest("input, textarea, [contenteditable], math-field")) return;
  const picked = window.getSelection();
  if (!picked || picked.isCollapsed || picked.rangeCount === 0 || !event.clipboardData) return;
  const words = copiedWords(picked.getRangeAt(0));
  if (words === null) return;
  event.clipboardData.setData("text/plain", words);
  event.preventDefault();
}
