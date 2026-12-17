import { writeFile } from "node:fs/promises";
import { chromium } from "playwright-core";
import { createServer } from "vite";

const out = process.argv[2] ?? null;
const ASK = "stream the fixed reply";

const server = await createServer({ server: { port: 1437, strictPort: false }, logLevel: "error" });
await server.listen();
const base = server.resolvedUrls.local[0];
const browser = await chromium.launch({ channel: "chrome", headless: true });
const page = await browser.newPage({ viewport: { width: 1040, height: 720 }, deviceScaleFactor: 2 });
const problems = [];
page.on("pageerror", (error) => problems.push(error.message));

await page.goto(`${base}#s2-start`);
await page.waitForSelector("html[data-shot=ready]", { timeout: 20_000 });
await page.waitForTimeout(700);

await page.evaluate(() => {
  const seen = { frames: [], shifts: [], next: 1 };
  window.__stream = seen;
  new PerformanceObserver((list) => {
    for (const entry of list.getEntries())
      seen.shifts.push({
        value: entry.value,
        input: entry.hadRecentInput,
        at: Math.round(entry.startTime),
        moved: (entry.sources ?? []).map((source) => ({
          what: source.node instanceof Element ? `${source.node.tagName.toLowerCase()}.${source.node.className}`.slice(0, 60) : String(source.node?.nodeName),
          from: [Math.round(source.previousRect.x), Math.round(source.previousRect.y), Math.round(source.previousRect.height)],
          to: [Math.round(source.currentRect.x), Math.round(source.currentRect.y), Math.round(source.currentRect.height)],
        })),
      });
  }).observe({ type: "layout-shift" });
  const turns = () => Array.from(document.querySelectorAll("article.turn"));
  const before = turns().length;
  const record = () => {
    const turn = turns()[before];
    const root = turn?.querySelector(".tutor > div");
    if (!root) return;
    const top = root.getBoundingClientRect().top;
    const open = (child) => child.tagName === "P" && child.children.length === 1 && child.firstElementChild.classList.contains("cursor") && child.textContent === "";
    const blocks = Array.from(root.children).filter((child) => !open(child)).map((child) => {
      const box = child.getBoundingClientRect();
      const made = child.__made === undefined;
      if (made) child.__made = seen.next++;
      return { tag: child.tagName, words: (child.textContent ?? "").slice(0, 24), top: box.top - top, height: box.height, left: box.left, width: box.width, made };
    });
    seen.frames.push({ at: Math.round(performance.now()), final: !root.querySelector(".cursor"), blocks });
  };
  let waiting = false;
  new MutationObserver(() => {
    if (waiting) return;
    waiting = true;
    requestAnimationFrame(() => {
      waiting = false;
      record();
    });
  }).observe(document.body, { childList: true, subtree: true, characterData: true });
});

await page.waitForTimeout(700);
await page.fill("[data-drive='composer']", ASK);
await page.keyboard.press("Enter");
await page.waitForFunction(() => window.__stream.frames.filter((frame) => !frame.final).length >= 6, null, { timeout: 30_000 });
const picked = await page.evaluate(() => {
  const first = Array.from(document.querySelectorAll("article.turn")).pop()?.querySelector(".tutor > div > p");
  if (!first?.firstChild) return null;
  const range = document.createRange();
  range.setStart(first.firstChild, 2);
  range.setEnd(first.firstChild, 14);
  const selection = window.getSelection();
  selection.removeAllRanges();
  selection.addRange(range);
  return selection.toString();
});
await page.waitForFunction(() => window.__stream.frames.some((frame) => frame.final && frame.blocks.length > 8), null, { timeout: 30_000 });
const stillPicked = await page.evaluate(() => window.getSelection().toString());
await page.waitForTimeout(1500);

const seen = await page.evaluate(() => window.__stream);

const cost = await page.evaluate(async () => {
  const { renderMarkdown, holdBack } = await import("/src/render.ts");
  const { STREAM_REPLY, STREAM_PIECES } = await import("/src/demo.ts");
  const { drawBlocks } = await import("/src/blocks.ts");
  const like = Array.from(document.querySelectorAll("article.turn")).pop()?.querySelector(".tutor");
  const middle = (list) => [...list].sort((a, b) => a - b)[Math.floor(list.length / 2)];
  const rows = [];
  for (const times of [1, 4, 12]) {
    const text = Array.from({ length: times }, (_each, at) => STREAM_REPLY.replaceAll("plot", `plot ${at}`)).join("\n\n");
    const size = Math.ceil(text.length / STREAM_PIECES);
    const row = { characters: text.length };
    for (const [way, draw] of [
      ["whole", (holder, html) => (holder.innerHTML = html)],
      ["kept", (holder, html) => drawBlocks(holder, html)],
    ]) {
      const holder = document.createElement("div");
      holder.className = "prose";
      like?.append(holder);
      const parse = [];
      const drawn = [];
      for (let end = size; end < text.length + size; end += size) {
        const begun = performance.now();
        const html = renderMarkdown(holdBack(text.slice(0, end)).text);
        const parsed = performance.now();
        draw(holder, html);
        holder.getBoundingClientRect();
        parse.push(parsed - begun);
        drawn.push(performance.now() - parsed);
      }
      row.blocks = holder.children.length;
      row.parse_ms_middle = +middle(parse).toFixed(2);
      row[`draw_${way}_ms_middle`] = +middle(drawn).toFixed(2);
      row[`draw_${way}_ms_last`] = +drawn[drawn.length - 1].toFixed(2);
      holder.remove();
    }
    rows.push(row);
  }
  return rows;
});

await browser.close();
await server.close();

const streaming = seen.frames.filter((frame) => !frame.final);
const closedOf = (frame) => frame.blocks.slice(0, -1);
let topDrift = 0;
let heightDrift = 0;
let widthDrift = 0;
let remade = 0;
let closedSeen = 0;
const worst = [];
for (let at = 1; at < streaming.length; at++) {
  const now = closedOf(streaming[at]);
  const then = streaming[at - 1].blocks;
  now.forEach((block, index) => {
    const was = then[index];
    if (!was || index >= then.length - 1) return;
    closedSeen += 1;
    if (block.made) remade += 1;
    const top = Math.abs(block.top - was.top);
    const height = Math.abs(block.height - was.height);
    const width = Math.abs(block.width - was.width);
    if (top > 0.01 || height > 0.01) worst.push({ frame: at, index, tag: block.tag, words: block.words, top: +top.toFixed(2), height: +height.toFixed(2), wasTag: was.tag });
    topDrift = Math.max(topDrift, top);
    heightDrift = Math.max(heightDrift, height);
    widthDrift = Math.max(widthDrift, width);
  });
}
const last = streaming[streaming.length - 1];
const final = seen.frames.filter((frame) => frame.final).pop();
let settle = 0;
if (last && final) {
  closedOf(last).forEach((block, index) => {
    const now = final.blocks[index];
    if (now) settle = Math.max(settle, Math.abs(now.top - block.top), Math.abs(now.height - block.height));
  });
}
const shifts = seen.shifts.filter((shift) => !shift.input);
const result = {
  browser: "Chrome (headless), the demo page",
  frames_while_streaming: streaming.length,
  blocks_at_the_end: final?.blocks.length ?? 0,
  closed_block_checks: closedSeen,
  closed_block_top_drift_px: +topDrift.toFixed(2),
  closed_block_height_drift_px: +heightDrift.toFixed(2),
  closed_block_width_drift_px: +widthDrift.toFixed(2),
  closed_blocks_remade_share: closedSeen ? +(remade / closedSeen).toFixed(3) : null,
  shift_when_the_reply_ends_px: +settle.toFixed(2),
  selected_while_streaming: picked,
  still_selected_when_the_reply_ended: stillPicked,
  layout_shift_entries: shifts.length,
  cumulative_layout_shift: +shifts.reduce((sum, shift) => sum + shift.value, 0).toFixed(5),
  layout_shift_entries_after_input: seen.shifts.length - shifts.length,
  what_shifted: shifts.flatMap((shift) => shift.moved),
  moved: worst.slice(0, 12),
  problems,
  cost_per_frame_by_reply_length: cost,
};
console.log(JSON.stringify(result, null, 2));
if (out) await writeFile(out, JSON.stringify({ result, frames: seen.frames, shifts: seen.shifts }, null, 1));
