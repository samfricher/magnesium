#!/usr/bin/env node
import { dirname } from "node:path";

import { openPage, scratchEnv } from "./headless-host.mjs";

const LIMIT_MS = 300_000;
for (const signal of ["SIGINT", "SIGTERM"]) process.on(signal, () => process.exit(130));
const asked = Object.fromEntries(Object.entries(process.env).filter(([key]) => key.startsWith("MAGNESIUM_APP_")));
const env = { ...scratchEnv(dirname(asked.MAGNESIUM_APP_SELFTEST)), ...asked };
setTimeout(() => {
  console.error(`headless: stopped after ${LIMIT_MS / 1000} s`);
  process.exit(1);
}, LIMIT_MS);
const { exited } = await openPage(process.env.MAGNESIUM_HEADLESS_HOST, { env, log: process.stdout });
process.exit((await exited) ?? 1);
