import { execFileSync } from "node:child_process";
import { readFileSync, readlinkSync, rmSync } from "node:fs";
import { homedir } from "node:os";
import { basename, join } from "node:path";
import { createInterface } from "node:readline";

const sleep = (ms) => new Promise((done) => setTimeout(done, ms));
const copies = new Set();
const windows = [];

function fromProc(pid) {
  try {
    const stat = readFileSync(`/proc/${pid}/stat`, "utf8");
    return { pid, started: stat.slice(stat.lastIndexOf(")") + 2).split(" ")[19], path: readlinkSync(`/proc/${pid}/exe`) };
  } catch {
    return { pid, started: null, path: null };
  }
}

function running() {
  let listed;
  try {
    listed = execFileSync("ps", ["-axww", "-o", "pid=", "-o", "lstart=", "-o", "comm="], {
      encoding: "utf8",
      env: { ...process.env, LC_ALL: "C", TZ: "UTC" },
      maxBuffer: 16 * 1024 * 1024,
      stdio: ["ignore", "pipe", "ignore"],
      timeout: 5_000,
    });
  } catch {
    return null;
  }
  return listed
    .split("\n")
    .map((line) => /^\s*(\d+)\s+(\S+\s+\S+\s+\d+\s+[\d:]+\s+\d+)\s+(.*)$/.exec(line))
    .filter(Boolean)
    .map(([, pid, started, path]) => (process.platform === "linux" ? fromProc(Number(pid)) : { pid: Number(pid), started, path }));
}

const ours = (each) =>
  copies.has(each.path) || windows.some((window) => window.pid === each.pid && window.path === each.path && window.started === each.started);

async function stopAll() {
  const deadline = Date.now() + 10_000;
  while (Date.now() < deadline) {
    const now = running();
    const left = now?.filter(ours);
    if (left?.length === 0) return true;
    for (const { pid } of left ?? []) {
      try {
        process.kill(pid, "SIGKILL");
      } catch {
      }
    }
    await sleep(25);
  }
  return false;
}

for await (const line of createInterface({ input: process.stdin })) {
  const { copy, pid, program } = JSON.parse(line);
  if (copy) copies.add(copy);
  const window = pid && running()?.find((each) => each.pid === pid && each.path === program);
  if (window) windows.push(window);
}
if (await stopAll()) {
  for (const copy of copies) {
    const name = basename(copy);
    for (const path of [copy, join(homedir(), "Library", "WebKit", name), join(homedir(), "Library", "Caches", name)]) {
      rmSync(path, { recursive: true, force: true, maxRetries: 5 });
    }
  }
}
