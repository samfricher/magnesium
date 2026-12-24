import { readFileSync } from "node:fs";
import { createRequire } from "node:module";

const need = createRequire(new URL("../app/package.json", import.meta.url));
const { marked } = need("marked");
const loaded = need("temml");
const temml = loaded.default ?? loaded;
const safe = (text) => text.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
const formulas = /(```[\s\S]*?(?:```|$)|`[^`\n]+`)|\$\$([\s\S]+?)\$\$|\\\[([\s\S]+?)\\\]|\\\(([\s\S]+?)\\\)|(?<!\\)\$(?!\s)((?:\\.|[^$\\\n])+?)(?<!\s)\$(?!\d)/g;

marked.use({
  renderer: {
    html: ({ text }) => safe(text),
    image: ({ text }) => safe(text),
    link({ tokens }) {
      return `<span class="link">${this.parser.parseInline(tokens)}</span>`;
    },
  },
});

function draw(text) {
  const math = [];
  const lifted = text.replace(formulas, (whole, code, a, b, c, inline) => {
    if (code) return code;
    const display = a !== undefined || b !== undefined;
    const drawn = temml.renderToString((a ?? b ?? c ?? inline).trim(), { displayMode: display, throwOnError: false });
    math.push(display ? `<span class="wide">${drawn}</span>` : drawn);
    const token = `MATHS${math.length - 1}END`;
    return display ? `\n\n${token}\n\n` : token;
  });
  return marked.parse(lifted, { async: false, gfm: true }).replace(/MATHS(\d+)END/g, (_, n) => math[Number(n)]);
}

process.stdout.write(JSON.stringify(JSON.parse(readFileSync(0, "utf8")).map(draw)));
