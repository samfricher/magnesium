import { chromium } from "playwright-core";
import { createServer } from "vite";

const tries = Number(process.argv[2] ?? 8);
const ANSWER = "0.75";
const OTHER = "LINE WORDS";

const server = await createServer({ server: { port: 1438, strictPort: false }, logLevel: "error" });
await server.listen();
const base = server.resolvedUrls.local[0];
const browser = await chromium.launch({ channel: "chrome", headless: true });

async function once({ state, same: sameMillisecond, during }) {
  const context = await browser.newContext({ viewport: { width: 1040, height: 720 } });
  const page = await context.newPage();
  const problems = [];
  page.on("pageerror", (error) => problems.push(error.message));
  await page.goto(`${base}#${state}`);
  await page.waitForSelector("html[data-shot=ready]", { timeout: 20_000 });
  await page.click("[data-drive='home-answer']");
  await page.keyboard.type(ANSWER, { delay: 15 });
  if (sameMillisecond) {
    await page.evaluate(() => {
      const at = Date.now();
      Date.now = () => at;
    });
  }
  await page.keyboard.press("Enter");
  await page.waitForSelector(".session.in-front article.turn", { timeout: 10_000 });
  const line = ".session.in-front [data-drive='composer']";
  if (during === "send" || during === "draft") {
    await page.waitForSelector(line, { timeout: 10_000 });
    await page.fill(line, OTHER);
    if (during === "send") await page.press(line, "Enter");
  }
  if (during === "stop" || during === "draft") await page.click(".session.in-front [data-drive='stop']", { timeout: 10_000 });
  const where = () =>
    page.evaluate((answer) => {
      const front = document.querySelector(".session.in-front");
      if (!front) return "nowhere";
      const box = front.querySelector("[data-drive='composer']");
      const written = box ? String("value" in box ? box.value : box.textContent) : "";
      const onLine = written.includes(answer);
      const turns = Array.from(front.querySelectorAll("article.turn")).filter((turn) => (turn.querySelector(".you")?.textContent ?? "").includes(answer));
      const waiting = turns.some((turn) => turn.querySelector("[data-role='held']"));
      if (turns.length > 1) return "twice";
      return onLine && turns.length > 0 ? "both" : onLine ? `line (${written})` : turns.length === 0 ? "nowhere" : waiting ? "waiting" : "lesson";
    }, ANSWER);
  const otherSent = () => page.evaluate((other) => Array.from(document.querySelectorAll(".session.in-front article.turn .you")).some((said) => (said.textContent ?? "").includes(other)), OTHER);
  const seen = [];
  const until = Date.now() + 9_000;
  let last = "nowhere";
  let settled = 0;
  while (Date.now() < until && settled < 40) {
    last = await where();
    if (seen[seen.length - 1] !== last) seen.push(last);
    settled = last.startsWith("line") || last === "lesson" ? settled + 1 : 0;
    await page.waitForTimeout(25);
  }
  const sent = await otherSent();
  await context.close();
  return { end: last, seen, sent, problems };
}

const cases = [
  { name: "another question, every stamp in one millisecond", state: "s5-week", same: true, ends: `line (${ANSWER})` },
  { name: "another question, the clock left alone", state: "s5-week", same: false, ends: `line (${ANSWER})` },
  { name: "Home's question, every stamp in one millisecond", state: "s5-week-check", same: true, ends: "lesson" },
  { name: "Home's question, the clock left alone", state: "s5-week-check", same: false, ends: "lesson" },
  { name: "other words sent from the line while Home's question is posed", state: "s5-week-check", same: false, during: "send", ends: `line (${ANSWER})`, sent: true },
  { name: "the same, every stamp in one millisecond", state: "s5-week-check", same: true, during: "send", ends: `line (${ANSWER})`, sent: true },
  { name: "the reply stopped while Home's question is posed", state: "s5-week-check", same: false, during: "stop", ends: `line (${ANSWER})` },
  { name: "the reply stopped with a draft on the line", state: "s5-week-check", same: false, during: "draft", ends: `line (${OTHER} ${ANSWER})` },
];
const problems = [];
for (const each of cases) {
  const runs = [];
  for (let at = 0; at < tries; at++) runs.push(await once(each));
  const count = runs.reduce((all, run) => ({ ...all, [run.end]: (all[run.end] ?? 0) + 1 }), {});
  console.log(`${each.name}: ${JSON.stringify(count)} of ${runs.length}; on the way: ${[...new Set(runs.map((run) => run.seen.join(" → ")))].join(" | ")}`);
  for (const run of runs) {
    if (run.end !== each.ends) problems.push(`${each.name}: the answer from Home ended ${run.end === "nowhere" ? "neither in the lesson nor on its line" : `as "${run.end}"`}, not as "${each.ends}"`);
    if (each.sent && !run.sent) problems.push(`${each.name}: the words sent from the line are not a turn in the lesson`);
    for (const twice of ["both", "twice"]) if (run.seen.includes(twice)) problems.push(`${each.name}: the answer from Home was drawn in two places at once (${twice})`);
    if (run.seen.slice(1).includes("nowhere")) problems.push(`${each.name}: the answer from Home was nowhere on the page for a while`);
    for (const problem of run.problems) problems.push(`${each.name}: ${problem}`);
  }
}
await browser.close();
await server.close();
if (problems.length > 0) {
  for (const problem of [...new Set(problems)]) console.error(problem);
  process.exit(1);
}
console.log("Home's answer: it ended in the lesson or on its line every time");
