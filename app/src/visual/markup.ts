import DOMPurify from "dompurify";

import { renderInline } from "../render";
import { TOO_MANY } from "./shape";

const purify = DOMPurify();
const REDRAWN_AT_MOST = 20_000;
let made = 0;
let prefix = "";

const STYLES = `color background background-color background-image background-size background-position background-repeat background-clip opacity
border border-width border-style border-color border-top border-right border-bottom border-left border-radius border-collapse border-spacing outline box-shadow
margin margin-top margin-right margin-bottom margin-left margin-inline margin-block padding padding-top padding-right padding-bottom padding-left padding-inline padding-block
display box-sizing width height min-width min-height max-width max-height aspect-ratio overflow overflow-x overflow-y visibility vertical-align float clear
flex flex-direction flex-wrap flex-flow flex-grow flex-shrink flex-basis order gap row-gap column-gap align-items align-content align-self justify-content justify-items justify-self place-items place-content place-self
grid grid-template grid-template-columns grid-template-rows grid-template-areas grid-auto-flow grid-auto-columns grid-auto-rows grid-area grid-column grid-row table-layout caption-side columns column-count column-width
font font-family font-size font-style font-weight font-variant font-variant-numeric line-height letter-spacing word-spacing text-align text-decoration text-indent text-transform text-wrap writing-mode text-orientation direction white-space word-break overflow-wrap list-style list-style-type transform transform-origin transform-box
fill fill-opacity fill-rule stroke stroke-width stroke-opacity stroke-linecap stroke-linejoin stroke-dasharray stroke-dashoffset stroke-miterlimit paint-order stop-color stop-opacity text-anchor dominant-baseline alignment-baseline baseline-shift vector-effect clip-rule`.split(/\s+/);
const REACHES = /[\\@]|\/\*|(?:url|src|image|image-set|cross-fade|element|paint|attr|env|expression)\(/i;

const WORDS = /^(?:aria-|title$|alt$)/;
const SHARED = "marker, pattern, mask, clipPath";

function styles(node: Element): string {
  const given = (node as HTMLElement | SVGElement).style;
  return STYLES.flatMap((name) => {
    const value = given.getPropertyValue(name);
    return value === "" || REACHES.test(value) ? [] : [`${name}:${value}`];
  }).join(";");
}

purify.addHook("uponSanitizeAttribute", (node, data) => {
  const name = data.attrName;
  const value = data.attrValue;
  if (name === "style") data.attrValue = styles(node);
  else if (name === "id") data.attrValue = `${prefix}${value}`;
  else if (WORDS.test(name)) return;
  else if (REACHES.test(value)) {
    const own = /^\s*url\(\s*["']?#([\w-]+)["']?\s*\)\s*$/i.exec(value);
    if (own && !node.closest(SHARED)) data.attrValue = `url(#${prefix}${own[1]})`;
    else data.keepAttr = false;
  } else if (name === "href" || name === "xlink:href") {
    if (node.nodeName.toLowerCase() === "textpath" && value.startsWith("#")) data.attrValue = `#${prefix}${value.slice(1)}`;
    else data.keepAttr = false;
  }
});

export function cleanMarkup(html: string): string {
  made += 1;
  prefix = `vis${made}-`;
  const clean = purify.sanitize(html, {
    USE_PROFILES: { html: true, svg: true },
    FORBID_TAGS: ["style", "a", "form", "input", "button", "textarea", "select", "option", "label", "iframe", "video", "audio", "source", "object", "embed", "img", "image", "picture", "map", "area", "dialog", "template", "slot", "feimage", "animate", "animatetransform", "animatemotion", "set"],
    FORBID_ATTR: ["class", "srcset", "src", "tabindex", "name", "contenteditable", "autofocus", "popover", "is", "slot", "draggable", "accesskey", "background", "marker-mid"],
    ALLOW_DATA_ATTR: false,
  });
  const holder = document.createElement("template");
  holder.innerHTML = clean;
  if (redrawn(holder.content) > REDRAWN_AT_MOST) throw new Error(TOO_MANY);
  if (/\$[^$]+\$/.test(clean)) withMaths(holder);
  return holder.innerHTML;
}

function redrawn(drawn: DocumentFragment): number {
  const sizes = new Map(Array.from(drawn.querySelectorAll(SHARED), (each) => [each.id, each.getElementsByTagName("*").length + 1]));
  let sum = 0;
  if (sizes.size > 0) for (const each of drawn.querySelectorAll("*")) for (const { value } of each.attributes) if (value.startsWith("url(#")) sum += sizes.get(value.slice(5, -1)) ?? 0;
  return sum;
}

function withMaths(holder: HTMLTemplateElement): void {
  const walker = document.createTreeWalker(holder.content, NodeFilter.SHOW_TEXT);
  const found: Text[] = [];
  while (walker.nextNode()) if (/\$[^$]+\$/.test(walker.currentNode.textContent ?? "") && !walker.currentNode.parentElement?.closest("svg, code, pre")) found.push(walker.currentNode as Text);
  for (const text of found) {
    const words = document.createElement("span");
    words.innerHTML = renderInline(text.data);
    text.replaceWith(words);
  }
}
