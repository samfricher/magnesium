import DOMPurify from "dompurify";

import { renderInline } from "../render";
import { TOO_MANY } from "./read";

const REDRAWN_AT_MOST = 20_000;
const REACHES = /[\\@]|\/\*|(?:url|src|image|image-set|cross-fade|element|paint|attr|env|expression)\(/i;
const LEAVES = /^\s*(?:-webkit-)?(?:position|z-index|(?:backdrop-)?filter|animation|transition|will-change|mask|clip-path|pointer-events|content)/i;
const WORDS = /^(?:aria-|title$|alt$)/;
const SHARED = "marker, pattern, mask, clipPath";
const MATHS = /\$[^$]+\$/;
const ALLOWED = {
  RETURN_DOM: true,
  USE_PROFILES: { html: true, svg: true },
  FORBID_TAGS: "style a form input button textarea select option label iframe video audio source object embed img image picture map area dialog template slot feimage animate animatetransform animatemotion set".split(" "),
  FORBID_ATTR: "class srcset src tabindex name contenteditable autofocus popover is slot draggable accesskey background marker-mid".split(" "),
  ALLOW_DATA_ATTR: false,
};

const purify = DOMPurify();
let made = 0;

purify.addHook("uponSanitizeAttribute", (node, data) => {
  const { attrName: name, attrValue: value } = data;
  const own = (id: string) => `vis${made}-${id}`;
  if (name === "style")
    data.attrValue = value
      .split(";")
      .filter((each) => !REACHES.test(each) && !LEAVES.test(each))
      .join(";");
  else if (name === "id") data.attrValue = own(value);
  else if (WORDS.test(name)) return;
  else if (REACHES.test(value)) {
    const shared = /^\s*url\(\s*["']?#([\w-]+)["']?\s*\)\s*$/i.exec(value);
    if (shared && !node.closest(SHARED)) data.attrValue = `url(#${own(shared[1])})`;
    else data.keepAttr = false;
  } else if (/^(?:xlink:)?href$/.test(name)) {
    if (/^textpath$/i.test(node.nodeName) && value.startsWith("#")) data.attrValue = `#${own(value.slice(1))}`;
    else data.keepAttr = false;
  }
});

export function cleanMarkup(html: string): string {
  made += 1;
  const drawn = purify.sanitize(html, ALLOWED) as unknown as HTMLElement;
  const uses = drawn.innerHTML.split("url(#").length - 1;
  if (uses * drawn.querySelectorAll(`:is(${SHARED}) *`).length > REDRAWN_AT_MOST) throw new Error(TOO_MANY);
  for (const each of [drawn, ...drawn.querySelectorAll(":not(svg, svg *, code, code *, pre, pre *)")])
    for (const child of [...each.childNodes]) {
      if (!(child instanceof Text) || !MATHS.test(child.data)) continue;
      const words = document.createElement("span");
      words.innerHTML = renderInline(child.data);
      child.replaceWith(words);
    }
  return drawn.innerHTML;
}
