import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createWriteStream, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { fileURLToPath } from "node:url";

import { openPage, scratchCourse, until } from "./headless-host.mjs";
import { pdf } from "./scenes.mjs";

const { MAGNESIUM_HEADLESS_HOST: host, MAGNESIUM_HEADLESS_DIST: dist, MAGNESIUM_TEST_BINARY: program } = process.env;
if (!host || !dist || !program) throw new Error("run sh scripts/check.sh --headless, or set MAGNESIUM_HEADLESS_HOST, MAGNESIUM_HEADLESS_DIST and MAGNESIUM_TEST_BINARY to ready-built parts");

const setting = (ref, posed) => ({ reply: { explained: [], task: { ref, items: ["slope"], posed } } });
const answered = (mark, ref) => ({ message: "answer", answers: [{ items: [{ item: "slope", mark }], help: "none" }], ...setting(ref, "new_setting") });
const LESSON = [
  { when: "Mark my Mock A", say: "Handed in: one page." },
  { when: "^/magnesium:learn", say: "A line is $y = mx + b$.\n\n**Task.** What is the slope of $y = \\frac{6}{2}x + 1$?", calls: [["turn", { message: "talk", ...setting("t1", "as_source") }]] },
  { when: "^\\$\\\\frac\\{6\\}", say: "Right, the slope is $3$.\n\n**Task.** What is the slope from $(0, 0)$ to $(2, 5)$?", calls: [["turn", answered("right", "t2")]] },
  { when: "^\\$\\\\frac25", say: "Not quite: that is run over rise.\n\n**Task.** What is the slope from $(0, 0)$ to $(4, 8)$?", calls: [["turn", answered("wrong", "t3")]] },
  {
    when: "^Plan the midterm",
    say: "The plan is ready.",
    calls: [
      ["course_map", { action: "add_files", files: [{ path: "notes.md" }] }],
      ["course_map", { action: "write", target: "midterm-1", facts: { label: "Midterm 1", at: "2030-03-01 10:00", length_minutes: 50, hours: 5, hours_said: "about five" }, items: [{ kind: "task", title: "Slope from two points", ref: "two-points" }], scope: [{ ref: "notes.md", state: "in" }] }],
      ["course_map", { action: "write", target: "midterm-1", blocks: [{ title: "Lines and slopes", tasks: ["task.two-points"], minutes: 30 }, { title: "Practice midterm", minutes: 50 }] }],
    ],
  },
  { when: "^Another one", say: "**Task.** What is the slope from $(0, 0)$ to $(5, 5)$?", calls: [["turn", { message: "talk", ...setting("t4", "new_setting") }]] },
  { when: "^Where is it said", say: "On [Week 4 slides, p. 3](slides.pdf#page=3)." },
  { when: "^Count slowly", say: Array.from({ length: 60 }, (_, n) => `word${n}`).join(" "), pace: 0.05 },
];

const work = mkdtempSync(join(tmpdir(), "mg-headless-"));
const { course, magnesium, env } = scratchCourse(work, program, LESSON);
const photo = Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==", "base64");
const solutions = "%PDF-1.4\nthe slope is 2\n";
const squares = readFileSync(fileURLToPath(import.meta.resolve("pdfjs-dist/standard_fonts/FoxitDingbats.pfb")));
writeFileSync(join(course, "slides.pdf"), pdf([..."abcdefghijk"].map((part) => ({ a: "A title that runs across", j: "A line that runs much further across than any before it" })[part] ?? `Part ${part}`), squares));
env.MAGNESIUM_HEADLESS_PICK = join(work, "my work.pdf");
writeFileSync(env.MAGNESIUM_HEADLESS_PICK, solutions);
const log = createWriteStream(join(work, "host.log"));
const asked = (...args) => JSON.parse(execFileSync(magnesium, args, { cwd: course, env, encoding: "utf8" }));
const attempts = () => asked("attempts", "--json").attempts;
const heard = () =>
  readFileSync(env.STAND_IN_LOG, "utf8")
    .split("\n")
    .filter(Boolean)
    .map((line) => JSON.parse(line))
    .filter((each) => each.kind === "received" && each.value.type === "user")
    .map((each) => each.value.message.content);

const strays = [];
let open = null;
let page = null;

async function launch() {
  const kept = {};
  if (open) {
    Object.assign(kept, { port: Number(new URL(open.url).port), storageState: await open.context.storageState() });
    open.child.kill("SIGKILL");
    await open.exited;
    await open.context.close();
    strays.length = 0;
  }
  open = await openPage(host, { env, log, ...kept });
  page = open.page;
  page.setDefaultTimeout(15_000);
  page.on("pageerror", (error) => strays.push(`page error: ${error.message}`));
  page.on("console", (message) => message.type() === "error" && strays.push(`console: ${message.text()}`));
  page.on("request", (request) => !/^(http:\/\/127\.0\.0\.1:|data:|blob:)/.test(request.url()) && strays.push(`request: ${request.url()}`));
}

const by = (name) => page.locator(`.in-front [data-drive="${name}"]`).last();
const said = (text) => page.getByText(text).filter({ visible: true }).first().waitFor();
const press = async (control) => {
  let was = null;
  await until("the page stands still", async () => {
    const at = JSON.stringify(await control.boundingBox());
    if (at === was) return true;
    was = at;
    await sleep(150);
    return false;
  });
  await control.click();
};
const send = async (text, at = "composer") => {
  await press(by(at));
  await page.keyboard.type(text);
  await page.keyboard.press("Enter");
};

const passed = [];
async function check(name, run) {
  const began = Date.now();
  try {
    await run();
    if (strays.length > 0) throw new Error(strays.join("\n"));
  } catch (error) {
    await page?.screenshot({ path: join(work, "failed.png") }).catch(() => {});
    console.error(`FAILED ${name}\n${error.stack ?? error}\n\npassed before it: ${passed.join("; ") || "nothing"}\nkept in ${work}`);
    process.exit(1);
  }
  passed.push(name);
  console.log(`  ${name} (${Date.now() - began} ms)`);
}

await check("a lesson starts, and its formula and its question are drawn", async () => {
  await launch();
  await page.route("**/KaTeX_*", () => {});
  await press(by("new-session"));
  await send("STA237 week 3/4, the slope of a line");
  await said("What is the slope of");
  assert.match(heard().at(-1), /STA237 week 3\/4, the slope of a line/);
  await by("answer").waitFor();
  assert.equal(await page.locator(".in-front .prose .formula[data-tex]").filter({ visible: true }).count(), 2);
});

await check("an answer reaches the tutor as typed, and the mark in the record is the mark on the page", async () => {
  await press(by("answer"));
  await page.keyboard.type("6/2");
  await page.keyboard.press("Enter");
  await said("Right, the slope is");
  assert.equal(heard().at(-1), "$\\frac{6}{2}$\n\n(Study window)\nSent as: answer\nSource: closed");
  await until("the mark is drawn", () => page.locator('.in-front [data-drive="margin-mark"]').count());
  await until("the tab no longer says the tutor is writing", async () => (await page.locator(".live-dot").count()) === 0);
  const [kept] = attempts();
  assert.deepEqual([kept.mark, kept.help], ["right", "none"]);
});

await check("the maths field opens though its fonts never come, and a wrong answer from it is marked wrong in the record", async () => {
  await press(page.locator('.in-front .for-answer [data-drive="more"]'));
  await press(page.locator('.in-front button[data-drive="maths-field"]'));
  await page.locator(".in-front math-field").waitFor();
  await page.keyboard.type("2/5");
  await page.keyboard.press("Enter");
  await said("Not quite");
  assert.deepEqual(attempts().map((each) => each.mark).sort(), ["right", "wrong"]);
});

await check("the lesson makes room when an open panel widens for a mark", async () => {
  const width = () => page.locator(".in-front .side").evaluate((panel) => panel.getBoundingClientRect().width);
  await page.keyboard.press("Meta+P");
  await page.locator(".in-front .side").waitFor();
  const narrow = await width();
  await press(page.locator('.in-front [data-drive="margin-mark"]').last());
  await until("the panel widens", async () => (await width()) > narrow);
  await until("the lesson ends where the panel begins", () =>
    page.evaluate(() => {
      const [lesson, panel] = [".surface", ".side"].map((part) => document.querySelector(`.in-front ${part}`).getBoundingClientRect());
      return Math.abs(lesson.right - panel.left) <= 1;
    }),
  );
});

await check("a mark the learner disagrees with reaches the tutor by its own id", async () => {
  await press(by("dispute").last());
  await until("the tutor hears which mark", () => /^I think this mark is wrong: .+\n\n\(Study window\)\nMark disputed: \S+:\S/.test(heard().at(-1)));
  await until("the reply is over", async () => (await page.locator(".live-dot").count()) === 0);
});

await check("words typed while a reply is written stay, and Escape stops only the reply", async () => {
  await send("Say it SLOW");
  await said("word3");
  await press(by("composer"));
  await page.keyboard.type("half a thought");
  await page.keyboard.press("Escape");
  await said("Stopped.");
  assert.equal(await by("composer").innerText(), "half a thought");
});

await check("a reload in the middle keeps the lesson, the stopped reply and the half-typed words", async () => {
  await page.reload();
  strays.splice(0, strays.length, ...strays.filter((each) => !/__headless\/ask due to access control checks/.test(each)));
  await page.locator('[data-drive="tab-2"]').dispatchEvent("click");
  await said("Not quite");
  await said("word3");
  await until("the words are back", async () => (await by("composer").innerText()) === "half a thought");
  await until("both marks are back", async () => (await page.locator('.in-front [data-drive="margin-mark"]').count()) === 2);
});

await check("after the app dies and starts again, the same conversation goes on", async () => {
  delete env.MAGNESIUM_APP_FOLDER;
  await launch();
  await said("Not quite");
  await until("the words are back", async () => (await by("composer").innerText()) === "half a thought");
  await send("HISTORY");
  await said("This is turn 6 of");
});

await check("a tutor that dies in the middle of a reply loses no words, and the next message starts it again", async () => {
  await send("QUITS during");
  await said("The first words of a reply");
  await said("Send your message again");
  await send("HISTORY again");
  await said("This is turn 8 of");
});

await check("a tutor's request waits for the learner's word", async () => {
  await send("PERMISSION once");
  await said("tectonic paper.tex");
  await by("allow").press("Enter");
  await said("The command ran.");
  await send("QUESTION for you");
  await said("Which did you have in mind?");
  await page.getByText("the intercept is 1/Vmax").press("Enter");
  await said(/^You chose: .*1\/Vmax/);
});

await check("a card with several questions goes only when each has an answer", async () => {
  await send("QUESTIONS for you");
  await said("How are slopes?");
  const pick = (label) => page.locator(".in-front .card").getByRole("button", { name: label, exact: true }).click();
  await pick("Solid");
  await pick("Shaky");
  assert.equal(await by("send-choices").isDisabled(), true);
  await pick("Friday");
  await pick("Monday");
  await by("send-choices").evaluate((send) => (send.click(), send.click()));
  await said('You chose: {"How are slopes?": "Shaky", "Which days?": "Monday, Friday"}');
  assert.equal(await page.locator(".in-front .you.pick").filter({ hasText: "Shaky" }).count(), 1, "a double click sends the card once");
});

await check("a half-typed answer moves to the line when its question gives way to another", async () => {
  await press(by("answer"));
  await page.keyboard.type("rise over");
  await send("Another one please");
  await until("the words are on the line", async () => (await by("composer").innerText()) === "rise over");
  await press(by("composer"));
  await page.keyboard.press("Meta+A");
  await page.keyboard.press("Backspace");
});

await check("a citation opens its file beside the lesson, at the page it names", async () => {
  await send("Where is it said?");
  await press(page.locator(".in-front .tutor a.source").last());
  await until("page 3 is drawn and in view", () =>
    page.evaluate(() => {
      const scroller = document.querySelector('.in-front [data-role="doc-pages"]');
      const cited = scroller?.querySelector('[data-page="3"]');
      if (!cited?.querySelector("canvas")?.width) return false;
      const { top, height } = scroller.getBoundingClientRect();
      return Math.abs(cited.getBoundingClientRect().top - top) < height / 2;
    }),
  );
  const inSquare = await page.locator('.in-front [data-page="3"] canvas').evaluate((canvas) => [...canvas.getContext("2d").getImageData((98 / 612) * canvas.width, (257 / 792) * canvas.height, 1, 1).data]);
  assert.deepEqual(inSquare, [0, 0, 0, 255], "a PDF is drawn in its own letters: the n of its font is a black square");
  const across = () => page.locator('.in-front [data-page="3"]').evaluate((sheet) => sheet.getBoundingClientRect().width);
  const opened = await across();
  await page.locator('.in-front [data-page="1"]').evaluate((sheet) => sheet.scrollIntoView());
  await page.locator('.in-front [data-page="1"] canvas').waitFor();
  await page.waitForTimeout(300);
  assert.equal(await across(), opened, "a PDF keeps its size when its first page comes into view");
  const wide = page.locator('.in-front [data-page="10"]');
  await wide.evaluate((sheet) => sheet.scrollIntoView());
  await until("a page wider than the ones before it is shown whole", () =>
    wide.evaluate((sheet) => {
      const ends = [...sheet.querySelectorAll(".textLayer span")].map((words) => words.getBoundingClientRect().right);
      return ends.length > 0 && Math.max(...ends) <= sheet.parentElement.getBoundingClientRect().right;
    }),
  );
  const left = await across();
  await press(page.locator(".in-front .side-close"));
  await press(page.locator(".in-front .tutor a.source").last());
  await page.locator('.in-front [data-page="3"] canvas').waitFor();
  assert.equal(await across(), left, "a PDF opened again is the size it was left at");
  await press(page.locator(".in-front .side-close"));
  await page.keyboard.press("Meta+P");
});

await check("a paper attached as a file reaches the tutor whole", async () => {
  await press(by("composer"));
  await page.keyboard.press("Meta+U");
  await page.locator(".in-front .attached .file").waitFor();
  await page.keyboard.type("Mark my Mock A");
  await page.keyboard.press("Enter");
  await said("Handed in: one page.");
  const [path] = /\S+\.pdf/.exec(heard().at(-1));
  assert.equal(readFileSync(join(course, path), "utf8"), solutions);
});

const paste = async () => {
  await press(by("composer"));
  await page.evaluate((bytes) => {
    const clipboardData = new DataTransfer();
    clipboardData.items.add(new File([new Uint8Array(bytes)], "page.png", { type: "image/png" }));
    document.activeElement.dispatchEvent(new ClipboardEvent("paste", { clipboardData, bubbles: true, cancelable: true }));
  }, [...photo]);
};

await check("a picture pasted into the line reaches the tutor with the words", async () => {
  await paste();
  await page.locator(".in-front .attached .file").waitFor();
  await page.keyboard.type("my page");
  await page.keyboard.press("Enter");
  await said("You said: my page");
  const [path] = /\S+\.(png|jpg)/.exec(heard().at(-1));
  const kept = readFileSync(join(course, path));
  assert.ok(path.endsWith("jpg") ? kept.readUInt16BE() === 0xffd8 : kept.equals(photo));
});

await check("a picture still being saved goes with the message sent meanwhile", async () => {
  const slowly = async (route) => {
    if (route.request().postDataJSON().cmd === "attach_bytes") await sleep(800);
    await route.fallback();
  };
  await page.route("**/__headless/ask", slowly);
  await paste();
  await page.keyboard.type("my slow page");
  await page.keyboard.press("Enter");
  await said("You said: my slow page");
  assert.match(heard().at(-1), /\S+\.(png|jpg)/);
  await page.unroute("**/__headless/ask", slowly);
});

await check("messages sent from both boxes while a reply is written go after it, in order", async () => {
  await send("Count slowly");
  await said("word3");
  await send("my answer", "answer");
  await send("and then this");
  await said("goes when the tutor finishes");
  await said("You said: and then this");
  assert.deepEqual(heard().slice(-3).map((each) => each.split("\n")[0]), ["Count slowly", "my answer", "and then this"]);
});

await check("a reply that ends leaves the keys in the open menu", async () => {
  await send("Count slowly");
  await page.locator(".live-dot").first().waitFor({ state: "attached" });
  await page.keyboard.press("Meta+Shift+O");
  await page.keyboard.type("sli");
  await until("the reply is over", async () => (await page.locator(".live-dot").count()) === 0);
  await page.keyboard.type("des");
  assert.equal(await page.locator('[data-drive="layer"]').inputValue(), "slides");
  await page.keyboard.press("Escape");
  await page.locator(".layer").waitFor({ state: "detached" });
  await page.keyboard.press("Meta+P");
});

await check("a message the tutor could not take comes back to the line, and can go again", async () => {
  await send("DROPPED words");
  await until("the words come back", async () => (await by("composer").innerText()) === "DROPPED words");
  await press(by("composer"));
  await page.keyboard.press("Enter");
  await said("You said: DROPPED words");
  await send("LIMIT reached");
  await said("You reached your Claude usage limit.");
  await until("the words come back", async () => (await by("composer").innerText()) === "LIMIT reached");
  await press(by("composer"));
  await page.keyboard.press("Meta+A");
  await page.keyboard.press("Backspace");
});

await check("a model chosen in the lesson is the one that answers", async () => {
  await press(by("more"));
  await press(by("model"));
  await press(page.locator('[data-drive="model-row"][data-value="haiku"]'));
  await page.keyboard.press("Escape");
  await send("RUNS_ON what");
  await said("On claude-haiku-5-5 at");
});

await check("a plan the tutor writes shows beside the lesson, and on the course page", async () => {
  await send("Plan the midterm");
  await said("The plan is ready.");
  await page.keyboard.press("Meta+P");
  await said("Lines and slopes");
  await press(page.locator('[data-drive="crumb"]'));
  await press(by("your-work"));
  await said("Slope from two points");
});

await check("a press let go beside the link leaves no old answer for the next one", async () => {
  await press(by("your-work"));
  await by("your-work").hover();
  await page.mouse.down();
  await page.mouse.move(2, 2);
  await page.mouse.up();
  const change = { action: "write", items: [{ id: "task.two-points", title: "Slope from a graph" }] };
  execFileSync(magnesium, ["adapter", "call", "course_map"], { cwd: course, env: { ...env, MAGNESIUM_SESSION: "on", CLAUDE_CODE_SESSION_ID: "beside" }, input: JSON.stringify(change) });
  await sleep(300);
  await press(by("your-work"));
  await said("Slope from a graph");
});

await check("a setting is kept after the app starts again", async () => {
  await page.keyboard.press("Meta+Comma");
  await press(page.locator(".in-front").getByText("Dark", { exact: true }));
  await launch();
  await until("the window is dark", () => page.evaluate(() => getComputedStyle(document.documentElement).colorScheme === "dark"));
});

console.log(`${passed.length} checks passed`);
rmSync(work, { recursive: true, force: true });
process.exit(0);
