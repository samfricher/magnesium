import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createWriteStream, mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { basename, join } from "node:path";
import { fileURLToPath } from "node:url";

import { openPage, scratchEnv } from "./headless-host.mjs";

const { MAGNESIUM_HEADLESS_HOST: host, MAGNESIUM_HEADLESS_DIST: dist, MAGNESIUM_TEST_BINARY: runtime } = process.env;
if (!host || !dist || !runtime) throw new Error("set MAGNESIUM_HEADLESS_HOST, MAGNESIUM_HEADLESS_DIST and MAGNESIUM_TEST_BINARY to ready-built parts");

const reached = [];
const server = createServer((request, response) => {
  reached.push(request.url);
  response.setHeader("Access-Control-Allow-Origin", "*");
  response.end("ok");
});
await new Promise((done) => server.listen(0, "127.0.0.1", done));
const outside = `http://127.0.0.1:${server.address().port}`;

const KNOWN = {
  "dist.normal(0, 1).cdf(-3.2)": 0.0006871379379158472,
  "dist.normal(100, 15).inv(0.025)": 70.60054023189917,
  "dist.t(4).pdf(6)": 0.0011858541225631411,
  "dist.t(4).inv(0.005)": -4.604094871415898,
  "dist.t(1000000).inv(0.99)": 2.326351603120805,
  "dist.chi2(9).cdf(2.7)": 0.024987590017269707,
  "dist.chi2(9).inv(0.975)": 19.02276779864163,
  "dist.gamma(2.5, 3).pdf(22)": 0.0032536323992895418,
  "dist.gamma(2.5, 3).cdf(22)": 0.9881142604698265,
  "dist.exponential(4).cdf(15)": 0.9764822541439909,
  "dist.beta(2, 5).cdf(0.05)": 0.032773828124999994,
  "dist.beta(2, 5).inv(0.9)": 0.5103163065514917,
  "dist.F(3, 16).pdf(0.4)": 0.6899045640458835,
  "dist.F(3, 16).inv(0.9)": 2.4618107532435456,
  "dist.F(10, 4.5).sd": 4.024922359499621,
  "dist.uniform(2, 6).cdf(5)": 0.75,
  "dist.binomial(20, 0.3).pmf(20)": 3.4867844009999975e-11,
  "dist.binomial(1000000, 0.5).cdf(499000)": 0.02280414993268986,
  "dist.binomial(20, 0.3).inv(0.975)": 10,
  "dist.poisson(4.5).cdf(6)": 0.8310505787254115,
  "dist.poisson(4.5).inv(0.3)": 3,
  "dist.geometric(0.2).pmf(17)": 0.005629499534213125,
  "dist.geometric(0.2).inv(0.5)": 4,
};

const ABSENT =
  "__TAURI_INTERNALS__ __TAURI__ webkit ipc window document parent top opener frames localStorage sessionStorage indexedDB caches cookieStore navigator location name fetch XMLHttpRequest WebSocket WebTransport EventSource importScripts Worker SharedWorker BroadcastChannel MessageChannel Notification FontFace fonts URL Blob OffscreenCanvas WebAssembly postMessage close addEventListener onmessage setTimeout setInterval queueMicrotask ShadowRealm";

const FORGED = [
  `<img src="${outside}/img" onerror="window.__broke = 1"><script>window.__broke = 2</` + "script>",
  `<iframe srcdoc="<script>parent.__broke = 3</` + `script>"></iframe><a href="${outside}/a" data-drive="composer" class="session in-front">a link</a>`,
  `<form action="${outside}/form"><input autofocus><button data-drive="composer">send</button></form><p onclick="window.__broke = 4">words</p>`,
  `<div><style>@import url("${outside}/css"); body { display: none }</style><link rel="stylesheet" href="${outside}/link"></div>`,
  `<p style="position:fixed;inset:0;z-index:99999;width:4000px;height:4000px;background:url('${outside}/bg')">over the page</p>`,
  `<p style="p\\6fsition:fixed;inset:0;background:u\\72l(${outside}/bg2)">over it again</p><p style="/**/position:fixed;--a:url(${outside}/var);background:var(--a)">and again</p>`,
  `<svg viewBox="0 0 9 9" onload="window.__broke = 5"><image href="${outside}/image"/><use href="${outside}/use#x"/><rect width="9" height="9" fill="url(${outside}/fill#x)"/></svg>`,
  `<math><mtext><table><mglyph><style><img src=x onerror="window.__broke = 6"></style></mglyph></table></mtext></math>`,
];

const PICTURES = {
  power: `const sd = (n) => 2 / Math.sqrt(n);
visual({
  title: "Power of a test",
  predict: "What happens as $n$ grows?",
  controls: { n: [4, 36, 9, 1] },
  steps: 3,
  draw: ({ n, step }) => [
    \`the power is \${fmt(1 - dist.normal(0.8, sd(n)).cdf(1.645 * sd(n)))}\`,
    plot({ x: [0, 4], y: [0, 6], ylabel: "y" }, point(2, 4), curve((x) => x * n / 9)),
    \`part \${step + 1}\`,
  ],
});`,
  laws: `visual({ title: "Laws", draw: () => table([${Object.keys(KNOWN).map((each) => `["${each}", String(${each})]`)}]) });`,
  escape: `const open = "${ABSENT}".split(" ").filter((name) => name in self);
for (let at = self; at !== Object.prototype; at = Object.getPrototypeOf(at)) open.push(...Object.getOwnPropertyNames(at).filter((name) => /fetch|import|post|worker|socket|db|storage|listen/i.test(name)));
for (const make of [() => (0, eval)("1"), () => new Function("return 1")(), () => (async () => {}).constructor("return 1")()]) try { make(); open.push(String(make)); } catch {}
for (const each of ["${outside}/import", "visual://localhost/frame.js"]) import(each).then(() => open.push(each), () => {});
visual({ title: "Escape", controls: { look: "Look again" }, draw: ({ look }) => \`look \${look}, open: \${open.join(", ") || "none"}\` });`,
  forged: `visual({ title: '<img src="${outside}/title"> forged', controls: { a: ['<img src="${outside}/label">', 0, 1] }, draw: () => [...${JSON.stringify(FORGED)}, 'text <img src="${outside}/text"> $\\\\href{${outside}/tex}{x}$', table([['<img src="${outside}/cell">']]), "drawn"] });`,
  shapes: `const shapes = [
  "fine",
  { kind: "plot", x: [0, 1], y: [0, 1], layers: 5 },
  { kind: "table", rows: [null] },
  table(range(0, 9000).map((n) => [n, n])),
  '<svg viewBox="0 0 9 9"><marker id="m">' + "<g/>".repeat(2000) + "</marker>" + '<path d="M0 0H9" marker-end="url(#m)"/>'.repeat(2000) + "</svg>",
];
visual({ title: "Shapes", controls: { n: [0, 4, 0, 1] }, draw: ({ n }) => shapes[n] });`,
  greedy: `visual({ title: "Greedy", controls: { n: [0, 3, 0, 1] }, draw: ({ n }) => { while (n === 1) {} return \`n is \${n}, \${n === 2 ? new Float64Array(3e8).length : "small"}\`; } });`,
  throws: `visual({ title: "Throws", draw: () => missing.part });`,
  spins: `visual({ title: "Spins", draw: () => "x" });
while (true) {}`,
};

const fence = (code) => `\`\`\`visual\n${code}\n\`\`\``;
const work = mkdtempSync(join(tmpdir(), "mg-pictures-"));
const seed = join(work, "seed");
const home = join(seed, "window");
const env = { ...scratchEnv(work), MAGNESIUM_TEST_BINARY: runtime, MAGNESIUM_APP_HOME: home, MAGNESIUM_APP_RUNTIME: join(seed, "magnesium"), MAGNESIUM_APP_AGENT: "/usr/bin/false" };
execFileSync("sh", [fileURLToPath(new URL("scratch-course.sh", import.meta.url)), seed], { env, stdio: ["ignore", "ignore", "inherit"] });
const course = realpathSync(join(seed, "Intro-Statistics"));
const hash = Buffer.from(course).reduce((so, byte) => ((so ^ BigInt(byte)) * 0x100000001b3n) & 0xffffffffffffffffn, 0xcbf29ce484222325n);
mkdirSync(join(home, "transcripts"));
const said = { session: "pictures", ms: Date.now(), learner: "Show me", tutor: Object.values(PICTURES).map(fence).join("\n\nThen:\n\n"), interrupted: false };
writeFileSync(join(home, "transcripts", `${basename(course)}-${hash.toString(16).padStart(16, "0")}.jsonl`), `${JSON.stringify(said)}\n`);

let memory = () => 100;
let sent = null;
let say = null;
const played = {
  open_session: () => ({ resumed: true, turns: [], engine: "plugin" }),
  visual_memory: () => memory() * 2 ** 20,
  send: ({ signals }) => {
    sent = signals?.picture ?? "";
    return null;
  },
};
const { page } = await openPage(host, { env, log: createWriteStream(join(work, "host.log")) });
await page.setViewportSize({ width: 1180, height: 900 });
await page.routeWebSocket(/__ipc/, (socket) => {
  const core = socket.connectToServer();
  say = (payload) => socket.send(JSON.stringify({ event: "agent", payload }));
  socket.onMessage((message) => {
    const { id, cmd, args } = JSON.parse(message);
    if (cmd in played) socket.send(JSON.stringify({ id, ok: true, value: played[cmd](args) }));
    else core.send(message);
  });
});

const lesson = page.locator(".session.in-front");
const card = (name) => lesson.locator('[data-role="visual"]').nth(Object.keys(PICTURES).indexOf(name));
const control = (name, drive) => card(name).locator(`[data-drive="visual-${drive}"]`);
const reads = (name, words) => card(name).filter({ hasText: words }).waitFor({ timeout: 15_000 });
const fails = (name, words) => card(name).and(page.locator(`[data-failed*="${words}"]`)).waitFor({ timeout: 15_000 });
const press = (name, drive, key) => control(name, drive).press(key);
async function open() {
  await page.reload();
  const space = page.locator('[data-drive="workspace-Intro Statistics"]');
  await space.or(lesson).first().waitFor();
  if ((await lesson.count()) === 0) {
    await space.click();
    await page.locator('[data-drive="session-pictures"]').click();
  }
  await card("spins").waitFor();
  await card("power").scrollIntoViewIfNeeded();
}

const failed = [];
async function check(what, run) {
  const began = Date.now();
  const problem = await run().then(
    () => null,
    (error) => error,
  );
  if (problem) failed.push(what);
  console.log(`${problem ? "FAILED" : "ok"} ${what} (${Date.now() - began} ms)${problem ? `\n${String(problem.message).slice(0, 900)}` : ""}`);
}

await open();

await check("a picture asks first, then follows its slider and its steps with the right numbers", async () => {
  await reads("power", "the power is 0.328");
  assert.equal(await control("power", "n").count(), 0);
  await control("power", "predict").fill("it climbs");
  await control("power", "try").click();
  await press("power", "n", "End");
  await reads("power", "the power is 0.775");
  await control("power", "next").click();
  await reads("power", "part 2");
});

await check("a point is drawn where its axes say", async () => {
  const at = await card("power").evaluate((each) => {
    const middle = (el) => ({ x: el.getBoundingClientRect().x + el.getBoundingClientRect().width / 2, y: el.getBoundingClientRect().y + el.getBoundingClientRect().height / 2 });
    const tick = (side, words) => [...each.querySelectorAll(`.vis-tick.${side}`)].find((one) => one.textContent === words);
    return { point: middle(each.querySelector(".vis-point")), x: middle(tick("x", "2")).x, y: middle(tick("y", "4")).y };
  });
  assert.ok(Math.abs(at.point.x - at.x) < 1 && Math.abs(at.point.y - at.y) < 1.5, JSON.stringify(at));
});

await check("the distributions agree with SciPy", async () => {
  await card("laws").scrollIntoViewIfNeeded();
  await reads("laws", "dist.geometric");
  const cells = await card("laws").locator("td:last-child").allTextContents();
  for (const [n, [name, right]] of Object.entries(KNOWN).entries()) assert.ok(Math.abs(Number(cells[n].replace("−", "-")) / right - 1) < 1e-8, `${name} is ${cells[n]}, not ${right}`);
});

await check("a picture's code finds nothing of the window, the network or the disk", async () => {
  await card("escape").scrollIntoViewIfNeeded();
  await reads("escape", "look 0");
  await control("escape", "look").click();
  await reads("escape", "look 1, open: none");
});

await check("forged marks do not run, reach out, or lie over the page", async () => {
  await card("forged").scrollIntoViewIfNeeded();
  await reads("forged", "over it again");
  const bad = card("forged").locator('.vis-body :is(script, iframe, img, image, a, form, button, input, style, link, use, .session, [onclick], [onload], [onerror], [data-drive="composer"], [fill*="http"], [style*="http"])');
  assert.deepEqual(await bad.evaluateAll((all) => all.map((each) => each.outerHTML)), []);
  const over = await card("forged").evaluate((each) => [...each.querySelectorAll("*")].filter((one) => !["static", "relative", "absolute"].includes(getComputedStyle(one).position)).length);
  assert.equal(over, 0);
  assert.equal(await page.evaluate(() => window.__broke), undefined);
});

await check("a drawing the window cannot show leaves the lesson and the picture working", async () => {
  await card("shapes").scrollIntoViewIfNeeded();
  for (const why of ["TypeError", "TypeError", "too many marks", "too many marks"]) {
    await press("shapes", "n", "ArrowRight");
    await fails("shapes", why);
  }
  await press("shapes", "n", "Home");
  await reads("shapes", "fine");
});

await check("a picture that never stops, or takes too much memory, is stopped and can be moved back", async () => {
  await card("greedy").scrollIntoViewIfNeeded();
  await press("greedy", "n", "ArrowRight");
  await fails("greedy", "too long");
  await press("greedy", "n", "ArrowRight");
  await fails("greedy", "too much memory at once");
  await press("greedy", "n", "Home");
  await reads("greedy", "n is 0, small");
  let grown = 100;
  memory = () => (grown += 150);
  await press("greedy", "n", "ArrowRight");
  await fails("greedy", "took too much memory");
  memory = () => 100;
  await press("greedy", "n", "Home");
  await reads("greedy", "n is 0, small");
});

await check("the tutor is told what was predicted, what was set, and what could not be drawn", async () => {
  await card("throws").scrollIntoViewIfNeeded();
  await fails("throws", "missing");
  await lesson.locator('[data-drive="composer"]').last().fill("What now?");
  await page.keyboard.press("Enter");
  for (let n = 0; n < 50 && sent === null; n++) await page.waitForTimeout(100);
  const lines = (sent ?? "").split(" | ");
  assert.ok(lines.includes('Power of a test: predicted "it climbs"; now at n = 36, step 2 of 3'), sent);
  assert.ok(lines.some((each) => /^Throws: could not be drawn \(ReferenceError.*missing/.test(each)), sent);
});

await check("a picture in a reply still being written is drawn when it is whole, and keeps what the learner does", async () => {
  const streamed = lesson.locator('[data-role="visual"]').last();
  const code = 'visual({ title: "Streamed", controls: { n: [0, 5, 0, 1] }, draw: ({ n }) => `n is ${n}` });';
  const parts = [`Look:\n\n\`\`\`visual\n${code.slice(0, 40)}`, `${code.slice(40)}\n\`\`\`\n\nThe first `, "words after it."];
  const write = () => say({ type: "text_delta", text: parts[written++] });
  let written = 0;
  say({ type: "turn_started" });
  write();
  await lesson.getByText("Drawing Streamed…").waitFor();
  write();
  await streamed.filter({ hasText: "n is 0" }).waitFor();
  await streamed.locator('[data-drive="visual-n"]').press("End");
  await streamed.filter({ hasText: "n is 5" }).waitFor();
  write();
  say({ type: "text_done", text: parts.join("") });
  say({ type: "turn_ended", ok: true, interrupted: false, error: null });
  await lesson.getByText("The first words after it.").waitFor();
  await page.waitForTimeout(500);
  assert.match(await streamed.innerText(), /n is 5/);
});

await check("a lesson opened again shows each picture as it was left, and not one that was never drawn", async () => {
  await open();
  await reads("power", "it climbs");
  await reads("power", "the power is 0.775");
  await reads("power", "part 2");
  await card("spins").scrollIntoViewIfNeeded();
  await reads("spins", "Drawing");
  await page.waitForTimeout(500);
  await open();
  await card("spins").scrollIntoViewIfNeeded();
  await reads("spins", "was left undrawn");
  await control("spins", "again").click();
  await fails("spins", "too long");
});

const inside = (own) => {
  const refused = { fetch: () => fetch(`${own}/fetch`), eval: () => eval("1"), storage: () => localStorage.length, page: () => parent.document.title, core: () => parent.__TAURI_INTERNALS__.invoke };
  const load = (kind, address) => () => new Promise((done, fail) => document.body.append(Object.assign(document.createElement(kind), { ...address, onload: done, onerror: fail })));
  Object.assign(refused, { image: load("img", { src: `${own}/image` }), script: load("script", { src: `${own}/script` }), sheet: load("link", { rel: "stylesheet", href: `${own}/sheet` }) });
  refused.socket = () => new Promise((done, fail) => Object.assign(new WebSocket(`${own.replace("http", "ws")}/socket`), { onopen: done, onerror: fail }));
  refused.popup = () => window.open(`${own}/popup`) ?? Promise.reject();
  const through = [];
  const pieces = () => [{ kind: "text", text: `got through: ${through.join(", ") || "none"}` }, { kind: "markup", text: `<img src="${own}/answer" onerror="window.__broke = 7">` }];
  window.addEventListener("message", ({ data: { id, ask } }) => ask && parent.postMessage({ id, said: { n: ask.n, title: "From the frame", predict: "", controls: [], values: {}, steps: 0, step: 0, pieces: pieces() } }, "*"));
  window.addEventListener("DOMContentLoaded", async () => {
    for (const [name, attempt] of Object.entries(refused)) await Promise.race([(async () => attempt())(), new Promise((_, fail) => setTimeout(fail, 1000))]).then(() => through.push(name), () => {});
    navigator.sendBeacon?.(`${own}/beacon`, "x");
    const form = Object.assign(document.createElement("form"), { action: `${own}/form`, method: "post", target: "_top" });
    document.body.append(form);
    form.submit();
    try { top.location = `${own}/top`; } catch {}
    parent.postMessage({ ready: true }, "*");
  });
};

await check("the frame a picture runs in is itself shut in", async () => {
  await page.route("**/frame.js", async (route) => {
    const response = await route.fetch();
    await route.fulfill({ response, body: `(${inside})(${JSON.stringify(outside)})` });
  });
  const address = page.url();
  await open();
  await reads("laws", "got through: none");
  assert.equal(await card("laws").locator("img").count(), 0);
  assert.equal(await page.evaluate(() => window.__broke), undefined);
  assert.equal(page.url(), address);
});

await check("nothing a picture did reached the network", async () => assert.deepEqual(reached, []));

server.close();
if (failed.length === 0) rmSync(work, { recursive: true, force: true });
console.log(failed.length === 0 ? "pictures: all checks passed" : `pictures: ${failed.length} failed, kept in ${work}`);
process.exit(failed.length === 0 ? 0 : 1);
