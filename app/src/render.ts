import DOMPurify, { type Config } from "dompurify";
import { marked } from "marked";
import temml from "temml";

import { casesOf, closeMath, FENCED, formatBlocks, stepsOf, type FormatBlock } from "./formats";
import { closeScripts } from "./spacing";
import { sourceRef } from "./sources";

type Formula = { tex: string; display: boolean };

const either = (...parts: RegExp[]) => parts.map((part) => part.source).join("|");

const ENVIRONMENT = "equation\\*?|align\\*?|aligned|gather\\*?|gathered|cases|array|[pbvBV]?matrix|split|multline\\*?";
const OPENS = either(
  /\$(?=\$)/,
  new RegExp(`\\\\(?=[[(]|begin\\{(?:${ENVIRONMENT})\\})`),
  /\$(?=\S[^]{0,198}(?![^]))(?=(?:\\[^]?|(?!\n\n)[^\\$])*(?![^]))/,
);
const PIECES = new RegExp(
  either(
    FENCED,
    /(?<ticks>`+)(?:[^]*?\k<ticks>)?/,
    /\\\$/,
    /\$\$(?<dollars>[^]*?)\$\$/,
    /\\\[(?<square>[^]*?)\\\]/,
    new RegExp(`(?<block>\\\\begin\\{(?<named>${ENVIRONMENT})\\}[^]*?\\\\end\\{\\k<named>\\})`),
    /\\\((?<round>[^]*?)\\\)/,
    /\$(?!\s)(?<dollar>(?:\\[^]|(?!\n\n)[^\\$])+)(?<!\s)\$(?!\d)/,
    new RegExp(`(?<open>${OPENS})`),
  ),
  "gm",
);
const LINK = /!?\[([^\]]*\](?:\([^)]*\)|(?=[^(])))?/g;
const HOLD_LIMIT = 400;

const token = (index: number) => `MGMATH${index}ENDMG`;
const TOKEN = /MGMATH(\d+)ENDMG/g;

export function liftMath(src: string): { text: string; math: Formula[] } {
  const math: Formula[] = [];
  const text = src.replace(PIECES, (whole, ...found) => {
    const { dollars, square, block, round, dollar } = found.at(-1);
    const display = dollars ?? square ?? block;
    const tex = display ?? round ?? dollar;
    if (tex === undefined) return whole;
    const mark = token(math.push({ tex: tex.trim(), display: display !== undefined }) - 1);
    return display === undefined ? mark : `\n\n${mark}\n\n`;
  });
  return { text, math };
}

function unfinished(src: string): { open: number; hold: number } {
  let open = src.length;
  const words = src.replace(PIECES, (whole, ...found) => {
    if (found.at(-1).open) open = Math.min(open, found.at(-3));
    return "x".repeat(whole.length);
  });
  const from = words.lastIndexOf("\n\n") + 1;
  const last = words.slice(from);
  const bold = Array.from(last.matchAll(/\*\*/g), (mark) => mark.index);
  const link = Array.from(last.matchAll(LINK)).find((each) => each[1] === undefined);
  const begun = [bold.length % 2 === 1 ? bold[bold.length - 1] : -1, link?.index ?? -1];
  const holds = begun.filter((at) => at >= 0 && last.length - at <= HOLD_LIMIT).map((at) => from + at);
  return { open, hold: Math.min(open, ...holds) };
}

const upTo = (src: string, end: number) => (end === src.length ? src : src.slice(0, end).trimEnd());

export const withoutOpenMath = (src: string): string => upTo(src, unfinished(src).open);

export function holdBack(src: string): { text: string; wait: boolean } {
  const { open, hold } = unfinished(src);
  return { text: upTo(src, hold), wait: /^(?:\$\$|\\\[|\\begin)/.test(src.slice(open, open + 8)) };
}

function remembered<T>(most: number, make: (key: string) => T): (key: string, keep?: boolean) => T {
  const kept = new Map<string, T>();
  return (key, keep = true) => {
    const had = kept.get(key);
    if (had !== undefined) return had;
    const made = make(key);
    if (!keep) return made;
    if (kept.size >= most) kept.delete(kept.keys().next().value as string);
    kept.set(key, made);
    return made;
  };
}

const escape = (text: string) => text.replace(/[&<>"]/g, (ch) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[ch] ?? ch);

const WORDS = "max|min|eq|tot|avg|obs|exp|crit|cat|sys|rel|net|in|out|ref";
const WORD_BELOW = new RegExp(`(?<!\\\\)_(?:\\{\\s*(${WORDS})\\s*\\}|(${WORDS})(?![A-Za-z]))`, "g");
const uprightWords = (tex: string) => tex.replace(WORD_BELOW, (_whole, braced, bare) => `_{\\text{${braced ?? bare}}}`);

function parsed(html: string): HTMLTemplateElement {
  const holder = document.createElement("template");
  holder.innerHTML = html;
  return holder;
}

function inPieces(drawn: string): string {
  const pieces = parsed(drawn).content.firstElementChild?.children ?? [];
  return pieces.length < 2 ? drawn : Array.from(pieces, (piece) => `<math>${piece.outerHTML}</math>`).join("");
}

const TEX_AT_MOST = 20_000;
const REACH_EM = 50;
const EM_PER: Record<string, number> = { em: 1, rem: 1, ex: 0.5, ch: 0.5, mu: 1 / 18, px: 1 / 16, pt: 1 / 12, bp: 1 / 12, pc: 1, in: 6, cm: 6 / 2.54, mm: 0.6 / 2.54, q: 0.15 / 2.54 };
const LENGTH = /(\d+\.?\d*(?:e[+-]?\d+)?|\.\d+(?:e[+-]?\d+)?)(em|rem|ex|ch|mu|px|pt|bp|pc|in|cm|mm|q)(?![a-z])(?=[^<>]*>)/gi;

function drawFormula(tex: string, display: boolean): string {
  if (tex.length > TEX_AT_MOST) throw new Error("too long");
  const drawn = closeScripts(temml.renderToString(tex, { displayMode: display, wrap: display ? "none" : "tex", throwOnError: true, trust: false }));
  return drawn.replace(LENGTH, (length, size: string, unit: string) => {
    const most = REACH_EM / EM_PER[unit.toLowerCase()];
    return Number(size) > most ? `${Number(most.toFixed(4))}${unit}` : length;
  });
}

function formula(source: string, display: boolean): string {
  const tex = uprightWords(source);
  try {
    const drawn = drawFormula(tex, display);
    return `<span class="formula" data-tex="${escape(tex)}">${display ? drawn : inPieces(drawn.replace(/^<math><mrow><mo>/, '<math><mrow><mo lspace="0em">'))}</span>`;
  } catch {
    return `<span class="formula">${escape(source)}</span>`;
  }
}

const inLine = remembered(2000, (tex) => formula(tex, false));
const onOwnLine = remembered(2000, (tex) => `<span class="formula-display">${formula(tex, true)}</span>`);

const putMathBack = (html: string, math: Formula[], blocks: boolean) =>
  html.replace(TOKEN, (whole, index) => {
    const item = math[Number(index)];
    return item ? (item.display && blocks ? onOwnLine : inLine)(item.tex) : whole;
  });

const REPLY: Config = {
  FORBID_TAGS: ["style", "form", "input", "button", "iframe", "video", "audio", "object", "embed", "svg", "math", "map", "area"],
  FORBID_ATTR: ["style", "srcset", "usemap"],
};
const ONE_LINE: Config = { ALLOWED_TAGS: ["strong", "em", "b", "i", "code", "del", "sub", "sup"], ALLOWED_ATTR: [] };

let lifted: Formula[] | null = null;

function clean(html: string, math: Formula[], allowed: Config): string {
  if (lifted === null) {
    DOMPurify.addHook("uponSanitizeAttribute", (_node, data) => {
      data.attrValue = data.attrValue.replace(TOKEN, (whole, index) => lifted?.[Number(index)]?.tex ?? whole);
    });
    DOMPurify.addHook("afterSanitizeAttributes", (node) => {
      if (node.nodeName !== "IMG") return;
      node.setAttribute("data-src", node.getAttribute("src") ?? "");
      node.removeAttribute("src");
      node.removeAttribute("srcset");
    });
  }
  lifted = math;
  return DOMPurify.sanitize(html, allowed) as string;
}

function renderPart(src: string): string {
  const { text, math } = liftMath(src);
  return putMathBack(clean(marked.parse(text, { async: false }), math, REPLY), math, true)
    .replace(/<p>(<span class="formula-display">[^]*?<\/span>)<\/p>/g, "$1")
    .replace(/<table>/g, '<div class="table"><table>')
    .replace(/<\/table>/g, "</table></div>")
    .replace(/<pre><code class="language-mermaid">/g, '<pre class="diagram-wait"><code class="language-mermaid">');
}

export const renderInline = remembered(2000, (src) => {
  const { text, math } = liftMath(src.replace(/\s*\n+\s*/g, " "));
  return putMathBack(clean(marked.parseInline(text, { async: false }), math, ONE_LINE), math, false);
});

export function renderPlain(src: string): string {
  const { text, math } = liftMath(src);
  const lines = text.replace(/\n\n(MGMATH\d+ENDMG)\n\n/g, " $1 ").trim();
  return putMathBack(escape(lines).replace(/\n/g, "<br>"), math, false);
}

function formatHtml({ kind, body, closed }: FormatBlock): string {
  if (kind === "visual") return `<div class="visual" data-${closed ? "source" : "partial"}="${escape(body)}"></div>`;
  const block = (inside: string) => `<div class="fmt fmt-${kind}" data-format="${kind}">${inside}</div>`;
  if (kind === "predict") return block(`<p class="fmt-head">Predict first</p>${renderPart(body)}`);
  if (kind === "steps") {
    const { intro, steps } = stepsOf(body, closed);
    const items = steps.map(({ n, text, blank, wanted }) =>
      blank
        ? `<li class="fmt-step fmt-blank" data-step="${n}">${wanted ? `${renderInline(closeMath(wanted))} ` : ""}<span class="fmt-blank-words">Your step</span></li>`
        : `<li class="fmt-step" data-step="${n}">${renderPart(text)}</li>`,
    );
    return block(`${renderPart(intro)}<ol class="fmt-list">${items.join("")}</ol>`);
  }
  const { intro, cases } = casesOf(body);
  if (cases.length < 2) return block(renderPart(body));
  const sides = cases.map((each) => `<section class="fmt-case"><p class="fmt-case-title">${renderInline(each.title)}</p>${renderPart(each.body)}</section>`);
  return block(`${renderPart(intro)}<div class="fmt-cases">${sides.join("")}</div>`);
}

const TASK = /<p>(<strong>(?:task|check|quick check|question|your turn|try it|try this|redo|paper redo|now you)\b[^<]{0,40}?)(?:\s*[.:]\s*)?<\/strong>/gi;
const EARLIER = /(<p[^>]*>|<li>)\s*(?:<strong>)?(?:Quick check|Paper redo|Repair)\s+\d+(?:\s+of\s+\d+)?\s*[:.]?\s*(?:<\/strong>)?\s*[:.]?/g;

function setTaskApart(html: string): string {
  if (!html.includes('<p class="task">')) return html;
  const holder = parsed(html);
  const start = Array.from(holder.content.children, (block) => (block.matches("p.task") ? [block] : [])).flat().at(-1);
  if (!start) return html;
  const box = document.createElement("div");
  box.className = "task";
  start.before(box);
  while (box.nextSibling) box.append(box.nextSibling);
  return holder.innerHTML;
}

const wholeReply = remembered(200, (src) => {
  const formats: string[] = [];
  let text = "";
  let from = 0;
  for (const block of formatBlocks(src)) {
    text += `${src.slice(from, block.start)}\n\nMGFORMAT${formats.push(formatHtml(block)) - 1}ENDMG\n\n`;
    from = block.end;
  }
  const html = renderPart(text + src.slice(from))
    .replace(/<p>MGFORMAT(\d+)ENDMG<\/p>/g, (whole, index) => formats[Number(index)] ?? whole)
    .replace(TASK, '<p class="task">$1</strong>');
  return setTaskApart(html).replace(EARLIER, '$1<span class="earlier">From earlier</span> ');
});

export const renderMarkdown = (src: string, keep = false): string => wholeReply(src, keep);

export const hasTask = remembered(400, (src) => renderMarkdown(src).includes('class="task"'));

export function setSourcesApart(html: string, open: boolean, opensNow?: (path: string) => boolean): string {
  if (!html.includes("<a ")) return html;
  const holder = parsed(html);
  let found = false;
  for (const link of holder.content.querySelectorAll("a[href]")) {
    const href = link.getAttribute("href") ?? "";
    const source = sourceRef(href);
    if (!source) continue;
    found = true;
    if (open || opensNow?.(source.path)) {
      link.classList.add("source");
      continue;
    }
    const plain = document.createElement("span");
    plain.className = "source-shut";
    plain.dataset.href = href;
    plain.append(...link.childNodes);
    link.replaceWith(plain);
  }
  return found ? holder.innerHTML : html;
}

const wordsOf = remembered(2000, (text) => {
  const plain = text.replace(/\$\$[^]*?\$\$|\$[^$]*\$|\\\([^]*?\\\)|\\\[[^]*?\\\]/g, " ").toLowerCase();
  return new Set(plain.match(/[a-z0-9]{3,}/g));
});

export function coverage(text: string, task: string): number {
  const wanted = Array.from(wordsOf(task));
  const have = wordsOf(text);
  return wanted.length === 0 ? 0 : wanted.filter((word) => have.has(word)).length / wanted.length;
}

export const poses = (reply: string, task: string): boolean => coverage(reply, task) >= 0.8;

export function heldAnswerGoes(
  held: { question: string; id: string | null },
  after: { posed: string | null | undefined; task: string | null; taskUnseen: boolean; reply: string },
): "answer" | "unmarked" | "line" {
  const byRecord = Boolean(held.id) && after.posed !== undefined;
  if (byRecord && after.posed !== held.id) return "line";
  const bare = (text: string) => text.replace(/\s+/g, "");
  const asked = bare(held.question);
  if (asked === "" || !bare(after.task ?? after.reply).includes(asked)) return "line";
  if (after.task !== null || byRecord) return "answer";
  return after.taskUnseen ? "unmarked" : "line";
}
