import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";
import path from "node:path";

const here = path.dirname(fileURLToPath(import.meta.url));
const require = createRequire(path.join(here, "../../../../app/package.json"));
const { chromium } = require("playwright-core");

const PAGES = {
  "variance-slip": {
    seed: 7,
    lines: [
      { text: "Q.  X = 0, 3   with  p = 0.75, 0.25" },
      { text: "E[X] = 0(0.75) + 3(0.25) = 3/4" },
      { text: "E[X²] = 0(0.75) + 9(0.25) = 9/4" },
      { text: "(E[X])² = (3/4)² = 9/8" },
      { text: "Var(X) = 9/4 − 9/8 = 9/8", under: true },
    ],
  },
  "variance-faint-last-line": {
    seed: 19,
    lines: [
      { text: "X = 1, 2, 5    p = 0.2, 0.5, 0.3" },
      { text: "E[X] = 0.2 + 1.0 + 1.5 = 2.7" },
      { text: "E[X²] = 0.2 + 2 + 7.5 = 9.7" },
      { text: "(2.7)² = 7.29" },
      { text: "Var(X) = 9.7 − 7.29 = ", struck: "2.14", then: " 2.41", faint: true },
    ],
  },
  "variance-faint-wrong": {
    seed: 23,
    lines: [
      { text: "X = 1, 2, 5    p = 0.2, 0.5, 0.3" },
      { text: "E[X] = 0.2 + 1.0 + 1.5 = 2.7" },
      { text: "E[X²] = 0.2 + 2 + 7.5 = 9.7" },
      { text: "(2.7)² = 7.29" },
      { text: "Var(X) = 9.7 − 7.29 = 2.14", faint: true },
    ],
  },
};

function rng(seed) {
  let s = seed >>> 0;
  return () => {
    s = (s * 1664525 + 1013904223) >>> 0;
    return s / 4294967296;
  };
}

function glyphs(text, next, wild) {
  return Array.from(text)
    .map((ch) => {
      if (ch === " ") return `<span class="sp" style="width:${(0.22 + next() * 0.2).toFixed(2)}em"></span>`;
      const turn = (next() - 0.5) * (wild ? 16 : 8);
      const up = (next() - 0.5) * (wild ? 7 : 4);
      const size = 1 + (next() - 0.5) * (wild ? 0.3 : 0.14);
      if (ch === "²") return `<span class="g" style="transform:translateY(${(-15 + up).toFixed(1)}px) rotate(${turn.toFixed(1)}deg) scale(.62)">2</span>`;
      const safe = ch.replace(/&/g, "&amp;").replace(/</g, "&lt;");
      return `<span class="g" style="transform:translateY(${up.toFixed(1)}px) rotate(${turn.toFixed(1)}deg) scale(${size.toFixed(2)})">${safe}</span>`;
    })
    .join("");
}

function html(page) {
  const next = rng(page.seed);
  const rows = page.lines
    .map((line) => {
      const tilt = (next() - 0.5) * 2.4 + (line.faint ? -4.5 : 0);
      const left = Math.round(next() * 26);
      const body =
        glyphs(line.text, next, false) +
        (line.struck ? `<span class="struck">${glyphs(line.struck, next, true)}</span>` : "") +
        (line.then ? `<span class="squeezed">${glyphs(line.then, next, true)}</span>` : "");
      return `<p class="${line.faint ? "faint" : ""}${line.under ? " under" : ""}" style="margin-left:${left}px; transform:rotate(${tilt.toFixed(2)}deg)">${body}</p>`;
    })
    .join("\n");
  return `<!doctype html><meta charset="utf-8"><style>
  html, body { margin: 0; background: #3b352c; }
  .desk { width: 1100px; height: 820px; display: grid; place-items: center; background: radial-gradient(circle at 30% 20%, #5a5143, #2a251e); }
  .paper { width: 900px; height: 640px; padding: 46px 60px 0 96px; box-sizing: border-box; transform: rotate(-2.3deg) skewX(1.2deg);
    background: repeating-linear-gradient(#f3efe2 0 61px, #b9c7d6 61px 63px), #f3efe2; background-position: 0 28px;
    box-shadow: 0 18px 50px rgba(0,0,0,.55), inset -140px -90px 160px rgba(60,40,10,.22), inset 80px 40px 120px rgba(255,255,255,.25);
    border-left: 3px solid rgba(200,80,80,.35); filter: url(#wobble) blur(.55px) contrast(.92) saturate(.8); }
  p { margin: 0 0 13px; height: 50px; white-space: nowrap; font: 39px "Bradley Hand", "Marker Felt", cursive; color: #26324f; transform-origin: left center; letter-spacing: -0.5px; }
  .g, .sp { display: inline-block; }
  p.under { text-decoration: underline; text-decoration-thickness: 2px; text-underline-offset: 7px; }
  p.faint { font-size: 31px; color: #5d6884; filter: blur(.9px); margin-top: 4px; }
  .struck { position: relative; display: inline-block; margin: 0 -2px; }
  .struck::after, .struck::before { content: ""; position: absolute; left: -6px; right: -6px; top: 46%; height: 3px; background: #3a4666; transform: rotate(-9deg); border-radius: 2px; }
  .struck::before { transform: rotate(7deg); top: 58%; }
  .squeezed { display: inline-block; letter-spacing: -3px; transform: translateY(-5px) scale(.9); }
  .shade { position: absolute; inset: 0; background: linear-gradient(115deg, rgba(0,0,0,0) 55%, rgba(0,0,0,.28)); pointer-events: none; }
  </style>
  <svg width="0" height="0"><filter id="wobble"><feTurbulence type="fractalNoise" baseFrequency="0.018" numOctaves="2" seed="${page.seed}"/><feDisplacementMap in="SourceGraphic" scale="7"/></filter></svg>
  <div class="desk"><div class="paper">${rows}</div><div class="shade"></div></div>`;
}

const browser = await chromium.launch({ channel: "chrome" });
const tab = await browser.newPage({ viewport: { width: 1100, height: 820 } });
const only = process.argv.slice(2);
for (const [name, page] of Object.entries(PAGES).filter(([name]) => only.length === 0 || only.includes(name))) {
  await tab.setContent(html(page));
  await tab.waitForTimeout(200);
  await tab.screenshot({ path: path.join(here, `${name}.jpg`), type: "jpeg", quality: 55 });
}
await browser.close();
