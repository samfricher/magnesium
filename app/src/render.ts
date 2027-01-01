import DOMPurify, { type Config } from "dompurify";
import { marked } from "marked";
import temml from "temml";

import { casesOf, closeMath, FENCED, formatBlocks, stepsOf, type FormatBlock } from "./formats";
import { docTitle } from "./docs";
import { closeScripts } from "./spacing";
import { sourceRef } from "./sources";

type Formula = { tex: string; display: boolean };

const either = (...parts: RegExp[]) => parts.map((part) => part.source).join("|");

const ENVIRONMENT = "equation\\*?|align\\*?|aligned|gather\\*?|gathered|cases|array|[pbvBV]?matrix|split|multline\\*?";
const OPENS = either(
  /\$(?=\$)/,
  new RegExp(`\\\\(?=[[(]|begin\\{(?:${ENVIRONMENT})\\})`),
  /\$(?=\S[^]{0,198}(?![^]))(?![^]*?[^\\](?:\$|\n\n))/,
);
const piecesWith = (...closed: RegExp[]) => new RegExp(
  either(
    FENCED,
    /(?<ticks>`+)(?:[^]*?\k<ticks>)?/,
    /\\\$/,
    /\$\$(?<dollars>[^]*?)\$\$/,
    new RegExp(`(?<block>\\\\begin\\{(?<named>${ENVIRONMENT})\\}[^]*?\\\\end\\{\\k<named>\\})`),
    ...closed,
    /\$(?!\s)(?<dollar>(?:\\[^]|(?!\n\n)[^\\$])*(?:\\\S|[^\\$\s]))\$(?!\d)/,
    new RegExp(`(?<open>${OPENS})`),
  ),
  "gm",
);
const SQUARE = /\\\[(?<square>[^]*?)\\\]/;
const ROUND = /\\\((?<round>[^]*?)\\\)/;
const [PLAIN, SQUARED, ROUNDED, BOTH] = [piecesWith(), piecesWith(SQUARE), piecesWith(ROUND), piecesWith(SQUARE, ROUND)] as const;
const LINK = /!?\[([^\]]*\](?:\([^)]*\)|(?=[^(])))?/g;
const TABLE_BEGUN = /(?<=^|\n)(?<!\|[^\n]*\n)\|[^\n]*(?:\n[|: -]*)?$/;
const HOLD_LIMIT = 400;

const token = (index: number) => `MGMATH${index}ENDMG`;
const TOKEN = /MGMATH(\d+)ENDMG/g;

function replacePieces(src: string, put: (whole: string, found: Record<string, string | undefined>, at: number) => string): string {
  const square = src.lastIndexOf("\\]");
  const round = src.lastIndexOf("\\)");
  let text = "";
  let at = 0;
  for (;;) {
    const pieces = at < square ? (at < round ? BOTH : SQUARED) : at < round ? ROUNDED : PLAIN;
    pieces.lastIndex = at;
    const found = pieces.exec(src);
    if (!found) return text + src.slice(at);
    text += src.slice(at, found.index) + put(found[0], found.groups ?? {}, found.index);
    at = pieces.lastIndex;
  }
}

export function liftMath(src: string): { text: string; math: Formula[] } {
  const math: Formula[] = [];
  const text = replacePieces(src, (whole, { dollars, square, block, round, dollar }) => {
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
  const words = replacePieces(src, (whole, found, at) => {
    if (found.open) open = Math.min(open, at);
    return "x".repeat(whole.length);
  });
  const from = words.lastIndexOf("\n\n") + 1;
  const last = words.slice(from);
  const bold = Array.from(last.matchAll(/\*\*/g), (mark) => mark.index);
  const link = Array.from(last.matchAll(LINK)).find((each) => each[1] === undefined);
  const begun = [bold.length % 2 === 1 ? (bold.at(-1) ?? -1) : -1, link?.index ?? -1, last.search(TABLE_BEGUN)];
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
    if (kept.size >= most) kept.clear();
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

const LONG_PIECE = 40;
const long = (piece: Element) => piece.textContent.length > LONG_PIECE;
const TALL = "mfrac, mtable, munder, mover, munderover, msubsup";
const ENDS_A_PIECE = /^[\s)\]}⟩]*$/;

function strutsOf(row: Element): string {
  if (!row.querySelector(':scope > [stretchy="true"]')) return "";
  const tall = Array.from(row.children).filter((child) => child.matches(TALL) || child.querySelector(TALL) !== null);
  return tall.map((child) => `<mpadded width="0"><mphantom>${child.outerHTML}</mphantom></mpadded>`).join("");
}

function broken(piece: Element): Element[] {
  const copy = () => document.importNode(piece, false);
  if (piece.localName === "mtext")
    return piece.textContent.split(/(?<=\u00a0)/).map((word) => {
      const part = copy();
      part.textContent = word;
      return part;
    });
  if (piece.localName !== "mrow" || !long(piece)) return [piece];
  const struts = strutsOf(piece);
  const rows = [copy()];
  for (const child of Array.from(piece.children))
    for (const [at, part] of broken(child).entries()) {
      if (at > 0) rows.push(copy());
      rows.at(-1)?.append(part);
      if (part.matches("mo[separator]") || part.textContent.endsWith("\u00a0")) rows.push(copy());
    }
  const kept: Element[] = [];
  for (const row of rows) {
    const before = kept.at(-1);
    if (before && ENDS_A_PIECE.test(row.textContent)) before.append(...Array.from(row.children));
    else kept.push(row);
  }
  if (struts && kept.length > 1)
    for (const row of kept.filter((each) => each.querySelector(':scope > [stretchy="true"]')))
      row.prepend(...Array.from(parsed(`<math>${struts}</math>`).content.firstElementChild?.children ?? []));
  return kept;
}

function inPieces(drawn: string): string {
  const pieces = Array.from(parsed(drawn).content.firstElementChild?.children ?? []).flatMap((piece) => (long(piece) ? broken(piece) : [piece]));
  return pieces.length < 2 ? drawn : pieces.map((piece) => `<math>${piece.outerHTML}</math>`).join("");
}

const TEX_AT_MOST = 20_000;
const REACH_EM = 50;
const EM_PER: Record<string, number> = { em: 1, rem: 1, ex: 0.5, ch: 0.5, mu: 1 / 18, px: 1 / 16, pt: 1 / 12, bp: 1 / 12, pc: 1, in: 6, cm: 6 / 2.54, mm: 0.6 / 2.54, q: 0.15 / 2.54 };
const LENGTH = /(\d+(?:\.\d*)?(?:e[+-]?\d+)?|\.\d+(?:e[+-]?\d+)?)(em|rem|ex|ch|mu|px|pt|bp|pc|in|cm|mm|q)(?![a-z])(?=[^<>]*>)|\d\d+/gi;

function drawFormula(tex: string, display: boolean): string {
  if (tex.length > TEX_AT_MOST) throw new Error("too long");
  const drawn = closeScripts(temml.renderToString(tex, { displayMode: display, wrap: display ? "none" : "tex", throwOnError: true, trust: false }));
  return drawn.replace(LENGTH, (length, size?: string, unit?: string) => {
    if (!unit) return length;
    const most = REACH_EM / (EM_PER[unit.toLowerCase()] ?? 1);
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
  return DOMPurify.sanitize(html, allowed);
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

const wholeReply = remembered(200, (src) => {
  const formats: string[] = [];
  let text = "";
  let from = 0;
  for (const block of formatBlocks(src)) {
    text += `${src.slice(from, block.start)}\n\nMGFORMAT${formats.push(formatHtml(block)) - 1}ENDMG\n\n`;
    from = block.end;
  }
  return renderPart(text + src.slice(from)).replace(/<p>MGFORMAT(\d+)ENDMG<\/p>/g, (whole, index) => formats[Number(index)] ?? whole);
});

export const renderMarkdown = (src: string, keep = false): string => wholeReply(src, keep);

const FILE = /^(?:\.{0,2}\/)?[\w .()+#,'-]+(?:\/[\w .()+#,'-]+)*\.(?:pdf|png|jpe?g|gif|webp|md|tex|txt|csv|html)$/i;

export function markSources(root: ParentNode, opens: (path: string) => boolean): void {
  root.querySelectorAll<HTMLElement>("a").forEach((link) => {
    const href = link.dataset.href ?? link.getAttribute("href") ?? "";
    const source = sourceRef(href);
    if (!source) return;
    link.dataset.href = href;
    const open = opens(source.path);
    link.className = open ? "source" : "source-shut";
    if (open) link.setAttribute("href", href);
    else ["href", "tabindex"].forEach((name) => link.removeAttribute(name));
    const words = link.textContent.trim();
    if ([href, source.path, href.split("#")[0]].includes(words) || (FILE.test(words) && words.includes("/"))) link.textContent = docTitle(source.path);
  });
  root.querySelectorAll<HTMLElement>(":not(pre) > code").forEach((code) => {
    const path = code.dataset.href ?? code.textContent.trim();
    if (path.length >= 200 || !FILE.test(path)) return;
    if (code.dataset.href === undefined) code.textContent = code.title = docTitle(path);
    code.dataset.href = path;
    code.className = opens(path) ? "titled path" : "titled";
  });
}
