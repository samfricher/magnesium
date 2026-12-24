import { coverage } from "./render";
import { ASK_LABEL, askOf, asksUnder, locate, parkedAsk, taskPlain, type Piece } from "./taskLine";

type Placed = Piece & { node: Node | null };

const BREAKS = "br, p, li, ul, ol, div, h1, h2, h3, h4, h5, h6, blockquote, pre, table, tr, td, th, figure, hr, .formula-display";

function pieces(node: Node): Placed[] {
  if (node instanceof Text) return [{ text: node.data, atomic: false, node }];
  if (!(node instanceof HTMLElement) || node.matches(".earlier, .visual")) return [];
  if (node.matches(".formula")) return [{ text: node.dataset.tex ?? node.textContent ?? "", atomic: true, node }];
  const inside = Array.from(node.childNodes).flatMap(pieces);
  return node.matches(BREAKS) ? [{ text: " ", atomic: false, node: null }, ...inside] : inside;
}

function around(first: Node, last: Node): Range {
  const range = document.createRange();
  range.setStartBefore(first);
  range.setEndAfter(last);
  return range;
}

function taskRange(root: HTMLElement, task: string): Range | null {
  const placed = Array.from(root.childNodes).flatMap(pieces);
  const found = locate(placed, taskPlain(task));
  const start = found && placed[found.start.piece].node;
  const end = found && placed[found.end.piece].node;
  if (!start || !end) return null;
  const range = around(start, end);
  if (found.start.at !== -1) range.setStart(start, found.start.at);
  if (found.end.at !== -1) range.setEnd(end, found.end.at);
  return range;
}

function blockRange(root: HTMLElement, task: string): Range | null {
  let text = "";
  for (const block of Array.from(root.children).reverse()) {
    if (block.classList.contains("visual")) continue;
    text = `${block.textContent ?? ""} ${text}`;
    if (coverage(text, task) >= 0.8) return around(block, root.lastElementChild!);
  }
  return null;
}

const leadOf = (block: Element) => (block.tagName === "P" && block.firstChild?.nodeName === "STRONG" ? (block.firstChild.textContent ?? "").trim() : "");
const names = (block: Element) => /^H[1-6]$/.test(block.tagName) || ASK_LABEL.test(leadOf(block));

function askBlocks(prose: HTMLElement, reply: string): HTMLElement[] {
  const blocks = Array.from(prose.children).flatMap((block) => (block.matches("div.task") ? Array.from(block.children) : [block])) as HTMLElement[];
  const last = (is: (block: HTMLElement) => boolean) => blocks.map(is).lastIndexOf(true);
  const named = last(names);
  const ruled = last((block) => block.tagName === "HR");
  const led = last((block) => asksUnder(leadOf(block), block.textContent ?? ""));
  const found = blocks.slice(named >= 0 ? named : ruled >= 0 ? ruled + 1 : Math.max(0, led));
  const words = found.map((block) => taskPlain(pieces(block).map((piece) => piece.text).join(""))).join(" ");
  return coverage(words, taskPlain(askOf(reply))) >= 0.7 ? found : [];
}

function askRange(prose: HTMLElement, task: string): Range | null {
  const blocks = askBlocks(prose, task);
  return blocks.length > 0 ? around(blocks[0], blocks[blocks.length - 1]) : taskRange(prose, task);
}

type Box = { top: number; bottom: number };

export function taskBox(page: HTMLElement, task: string): Box | null {
  const open = page.querySelector<HTMLElement>(".turn.open .tutor .prose");
  const block = open?.querySelector("div.task");
  if (block) return block.getBoundingClientRect();
  if (open?.classList.contains("has-task-rule")) {
    const [from, height] = ["--task-top", "--task-height"].map((name) => parseFloat(open.style.getPropertyValue(name)) || 0);
    const top = open.getBoundingClientRect().top + from;
    return { top, bottom: top + height };
  }
  const others = Array.from(page.querySelectorAll<HTMLElement>("article.turn .tutor .prose")).reverse();
  for (const prose of new Set(open ? [open, ...others] : others)) {
    const range = askRange(prose, task);
    if (range) return range.getBoundingClientRect();
  }
  return null;
}

export function drawTaskRule(root: HTMLElement, task: string): () => void {
  const clear = () => {
    root.classList.remove("has-task-rule");
    root.style.removeProperty("--task-top");
    root.style.removeProperty("--task-height");
  };
  const draw = () => {
    if (!root.checkVisibility()) return;
    const range = askRange(root, task) ?? blockRange(root, task);
    const rects = Array.from(range?.getClientRects() ?? []).filter((rect) => rect.width > 0 && rect.height > 0);
    if (rects.length === 0) {
      if (getComputedStyle(root).contentVisibility !== "auto") clear();
      return;
    }
    const base = root.getBoundingClientRect().top;
    const top = Math.min(...rects.map((rect) => rect.top));
    const bottom = Math.max(...rects.map((rect) => rect.bottom));
    root.style.setProperty("--task-top", `${top - base}px`);
    root.style.setProperty("--task-height", `${bottom - top}px`);
    root.classList.add("has-task-rule");
  };
  draw();
  const watch = new ResizeObserver(draw);
  watch.observe(root);
  return () => {
    watch.disconnect();
    clear();
  };
}

export function setDown(page: ParentNode): void {
  page.querySelectorAll<HTMLElement>("[data-lifted]").forEach((block) => delete block.dataset.lifted);
}

export function liftTask(prose: HTMLElement, reply: string): boolean {
  setDown(prose);
  const blocks = askBlocks(prose, reply);
  if (blocks.length === 0 || (askOf(reply) === reply.trim() && parkedAsk(reply) === null)) return false;
  const box = blocks[0].parentElement!;
  const lifted = box !== prose && blocks[0].previousElementSibling === null ? [box] : blocks;
  const before = lifted[0].previousElementSibling;
  for (const block of before instanceof HTMLElement && before.tagName === "HR" ? [before, ...lifted] : lifted) block.dataset.lifted = "";
  return true;
}
