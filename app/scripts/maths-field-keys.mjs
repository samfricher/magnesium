import { readFileSync, writeFileSync } from "node:fs";
import { chromium } from "playwright-core";
import { createServer } from "vite";

const write = process.argv.includes("--write");
const path = new URL("../../tests/fixtures/typed-maths-answers.json", import.meta.url);
const held = JSON.parse(readFileSync(path, "utf8"));

const server = await createServer({ server: { port: 1438, strictPort: false }, logLevel: "error" });
await server.listen();
const browser = await chromium.launch({ channel: "chrome", headless: true });
const page = await browser.newPage({ viewport: { width: 1040, height: 720 } });
await page.addInitScript(() => window.localStorage.setItem("mg.prefs.2", JSON.stringify({ line: "bare" })));
await page.goto(`${server.resolvedUrls.local[0]}#s2-answer`);
await page.waitForSelector("html[data-shot=ready]", { timeout: 15_000 });
await page.click(".line.lesson [data-drive='composer']");
await page.keyboard.press("Meta+Shift+m");
await page.waitForSelector(".maths-find");
await page.keyboard.press("Tab");
await page.waitForSelector("math-field");

const problems = [];
for (const answer of held.answers) {
  await page.evaluate(() => {
    const field = document.querySelector("math-field");
    field.setValue("");
    field.focus();
  });
  await page.waitForTimeout(150);
  for (const part of answer.field.keys) {
    if (/^<[A-Z][A-Za-z+]*>$/.test(part)) await page.keyboard.press(part.slice(1, -1));
    else await page.keyboard.type(part, { delay: 40 });
  }
  await page.waitForTimeout(900);
  const latex = await page.evaluate(() => document.querySelector("math-field").getValue("latex"));
  if (write) answer.field.latex = latex;
  else if (latex !== answer.field.latex) problems.push(`${answer.name}: the keys gave ${latex}, the file holds ${answer.field.latex}`);
}
await browser.close();
await server.close();

if (write) {
  const rows = held.answers.map((answer) => `    ${JSON.stringify(answer)}`);
  writeFileSync(path, `{\n  "answers": [\n${rows.join(",\n")}\n  ]\n}\n`);
  console.log(`wrote the field's TeX for ${held.answers.length} answers`);
} else if (problems.length > 0) {
  console.error(problems.join("\n"));
  process.exit(1);
} else console.log(`the keys give the held TeX for all ${held.answers.length} answers`);
