import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { constants, copyFileSync, existsSync, mkdirSync, mkdtempSync, realpathSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, join } from "node:path";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";

const here = (name) => fileURLToPath(new URL(name, import.meta.url));
const sleep = (ms) => new Promise((done) => setTimeout(done, ms));
const STAY = ["-e", "setTimeout(() => {}, 20_000)"];
const DRIVER = `
const { ownCopy, startWindow } = await import(${JSON.stringify(new URL("./window.mjs", import.meta.url).href)});
const [program, ...stay] = process.argv.slice(1);
const copy = ownCopy(program);
const pids = [copy, copy, program].map((each) => startWindow(each, stay, { stdio: "ignore" }).pid);
console.log(JSON.stringify({ copy, pids }));
setTimeout(() => {}, 20_000);
`;

const alive = (pid) => {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
};
async function until(what, holds) {
  const deadline = Date.now() + 8_000;
  while (!holds()) {
    if (Date.now() > deadline) throw new Error(`${what}: not within 8 s`);
    await sleep(20);
  }
}

const scratch = realpathSync(mkdtempSync(join(tmpdir(), "mg-reaper-")));
const home = join(scratch, "home");
const started = [];
try {
  const program = join(scratch, "window");
  copyFileSync(process.execPath, program, constants.COPYFILE_FICLONE);
  const bystander = spawn(program, STAY, { stdio: "ignore" });
  started.push(bystander);

  const driver = spawn(process.execPath, ["--input-type=module", "-e", DRIVER, program, ...STAY], { env: { ...process.env, HOME: home }, stdio: ["ignore", "pipe", "inherit"] });
  started.push(driver);
  let said = null;
  createInterface({ input: driver.stdout }).once("line", (line) => (said = JSON.parse(line)));
  await until("the driver starts its windows", () => said);
  const { copy, pids } = said;
  const reapers = execFileSync("ps", ["-axww", "-o", "pid=", "-o", "ppid=", "-o", "args="], { encoding: "utf8" })
    .split("\n")
    .map((line) => line.trim().split(/\s+/))
    .filter(([, parent, ...args]) => Number(parent) === driver.pid && args.join(" ").endsWith("reaper.mjs"))
    .map(([pid]) => Number(pid));
  assert.equal(reapers.length, 1, "one watcher for all of a driver's windows");
  assert.notEqual(copy, program);
  assert.ok(existsSync(copy) && pids.every(alive), "the windows are up while their driver is");
  const folders = ["WebKit", "Caches"].map((folder) => join(home, "Library", folder, basename(copy)));
  for (const folder of folders) mkdirSync(join(folder, "WebsiteData"), { recursive: true });

  driver.kill("SIGKILL");
  await until("the windows and the watcher end with a killed driver", () => ![...pids, ...reapers].some(alive));
  assert.deepEqual([copy, ...folders].filter(existsSync), [], "the run's copy and its folders are removed");
  assert.ok(alive(bystander.pid), "a program the driver did not start is left alone");

  const reaper = spawn(process.execPath, [here("reaper.mjs")], { env: { ...process.env, HOME: home }, stdio: ["pipe", "ignore", "inherit"] });
  started.push(reaper);
  reaper.stdin.end(`${JSON.stringify({ pid: bystander.pid, program: copy })}\n`);
  await until("the watcher ends", () => reaper.exitCode !== null);
  assert.equal(reaper.exitCode, 0);
  assert.ok(alive(bystander.pid), "a pid that is now another program is left alone");
} finally {
  for (const child of started) child.kill("SIGKILL");
  rmSync(scratch, { recursive: true, force: true, maxRetries: 5 });
}
console.log("a killed driver's windows end with it, and nothing else does");
