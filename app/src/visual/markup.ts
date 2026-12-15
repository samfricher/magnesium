import DOMPurify from "dompurify";

import { renderInline } from "../render";

const purify = DOMPurify();
let made = 0;
let prefix = "";

const PLAIN_VALUE = /^(?:[^\\@]*)$/;

function styles(given: string): string {
  return given
    .split(";")
    .filter((each) => PLAIN_VALUE.test(each) && !/url\s*\(|image|expression|^\s*(?:position|z-index|-webkit-app|app-region)/i.test(each))
    .join(";");
}

purify.addHook("uponSanitizeAttribute", (node, data) => {
  const name = data.attrName;
  const value = data.attrValue;
  if (name === "style") data.attrValue = styles(value);
  else if (name === "id") data.attrValue = `${prefix}${value}`;
  else if (/url\s*\(/i.test(value)) {
    const own = /^\s*url\(\s*["']?#([\w-]+)["']?\s*\)\s*$/i.exec(value);
    if (own) data.attrValue = `url(#${prefix}${own[1]})`;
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
    FORBID_ATTR: ["class", "srcset", "src", "tabindex", "name", "contenteditable", "autofocus", "popover", "is", "slot", "draggable", "accesskey", "background"],
    ALLOW_DATA_ATTR: false,
  });
  return /\$[^$]+\$/.test(clean) ? withMaths(clean) : clean;
}

function withMaths(html: string): string {
  const holder = document.createElement("template");
  holder.innerHTML = html;
  const walker = document.createTreeWalker(holder.content, NodeFilter.SHOW_TEXT);
  const found: Text[] = [];
  while (walker.nextNode()) if (/\$[^$]+\$/.test(walker.currentNode.textContent ?? "") && !walker.currentNode.parentElement?.closest("svg, code, pre")) found.push(walker.currentNode as Text);
  for (const text of found) {
    const words = document.createElement("span");
    words.innerHTML = renderInline(text.data);
    text.replaceWith(words);
  }
  return holder.innerHTML;
}
