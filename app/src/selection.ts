import { withoutOpenMath } from "./render";

const QUOTE_MAX = 600;
const BLOCK = /^(P|LI|UL|OL|DIV|H[1-6]|BLOCKQUOTE|PRE|TABLE|TR|TD|TH|FIGURE|HR|BR)$/;

export function selecting(): boolean {
  const selection = window.getSelection();
  return selection !== null && !selection.isCollapsed && selection.toString().trim() !== "";
}

export function selectedWords(range: Range): string {
  const out: string[] = [];
  const walk = (node: Node) => {
    if (!range.intersectsNode(node)) return;
    if (node.nodeType === Node.TEXT_NODE) {
      const text = node.textContent ?? "";
      out.push(text.slice(node === range.startContainer ? range.startOffset : 0, node === range.endContainer ? range.endOffset : text.length));
      return;
    }
    if (!(node instanceof Element)) return;
    if (node.classList.contains("visual")) {
      out.push(` ${node.querySelector(".vis-title")?.textContent ?? ""} `);
      return;
    }
    const tex = node.classList.contains("formula") ? node.getAttribute("data-tex") : null;
    if (tex) {
      out.push(node.closest(".formula-display") ? ` $$${tex}$$ ` : `$${tex}$`);
      return;
    }
    if (BLOCK.test(node.tagName)) out.push(" ");
    node.childNodes.forEach(walk);
  };
  const common = range.commonAncestorContainer;
  const holder = common instanceof Element ? common : common.parentElement;
  walk(holder?.closest(".formula") ?? common);
  return out.join("").replace(/\s+/g, " ").trim();
}

export function quotable(selected: string): string {
  const flat = selected.replace(/\s+/g, " ").trim();
  if (flat.length <= QUOTE_MAX) return flat;
  const cut = flat.slice(0, QUOTE_MAX);
  return `${withoutOpenMath(cut.slice(0, Math.max(cut.lastIndexOf(" "), QUOTE_MAX - 40))).trimEnd()}…`;
}
