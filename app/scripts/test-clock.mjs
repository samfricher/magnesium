import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const { scaled, setClock } = await import("../src/clock.ts");

assert.equal(scaled(2000), 2000, "before any config, a timer keeps its length");
setClock(undefined);
assert.equal(scaled(12_000), 12_000, "a config with no clock, as a normal launch sends, keeps every timer");
setClock(1);
assert.equal(scaled(2000), 2000);
for (const odd of [0, -1, 2, Number.NaN, Infinity, "0.2", null]) {
  setClock(odd);
  assert.equal(scaled(2000), 2000, String(odd));
}
setClock(0.2);
assert.equal(scaled(12_000), 2400);
assert.equal(scaled(2000), 400);
assert.equal(scaled(1000), 300, "a scaled timer keeps a floor");
assert.equal(scaled(200), 200, "a timer under the floor is not lengthened");
setClock(1);
assert.equal(scaled(12_000), 12_000);

const scratch = mkdtempSync(join(tmpdir(), "mg-test-clock-"));
const window = join(scratch, "window");
writeFileSync(window, '#!/bin/sh\nprintf \'{"ok": true, "clock": "%s"}\' "${MAGNESIUM_TEST_CLOCK:-}" > "$MAGNESIUM_APP_SELFTEST"\n', { mode: 0o755 });
const selftest = (more) => {
  const env = { ...process.env, TMPDIR: scratch, MAGNESIUM_TEST_BINARY: "/usr/bin/true", MAGNESIUM_APP_BIN: window, MAGNESIUM_TEST_CLOCK: "0.1" };
  delete env.MAGNESIUM_HEADLESS_HOST;
  Object.assign(env, more);
  const out = execFileSync("sh", [join(dirname(fileURLToPath(import.meta.url)), "selftest.sh"), "--quick"], { encoding: "utf8", env, stdio: ["ignore", "pipe", "ignore"] });
  return JSON.parse(out).clock;
};
try {
  assert.equal(selftest({}), "", "the real window's self-test runs in real time whatever the shell exports");
  assert.equal(selftest({ MAGNESIUM_HEADLESS_HOST: "/headless/host" }), "0.1", "the headless driver passes its factor through");
} finally {
  rmSync(scratch, { recursive: true, force: true });
}
console.log("clock: ok");
