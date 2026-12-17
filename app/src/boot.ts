import { isDemo } from "./bridge";
import { setClock } from "./clock";
import { stopIpcLog } from "./ipcLog";

export type Config = { drive: boolean; perf: boolean; started_ms: number; clock?: number; headless?: boolean };
export type Probe = { session: () => unknown; attach: (paths: string[]) => boolean; prefer: (change: Record<string, unknown>) => boolean };

export const marks: Record<string, number> = {};
export const shared: { probe: Probe | null; readyAt: number | null; config: Config | null } = { probe: null, readyAt: null, config: null };
const readyWaiters: (() => void)[] = [];

export function mark(name: string): void {
  if (!(name in marks)) marks[name] = Date.now();
}

export function setProbe(given: Probe): void {
  shared.probe = given;
}

export function ready(): void {
  if (shared.readyAt !== null) return;
  shared.readyAt = Date.now();
  for (const waiter of readyWaiters.splice(0)) waiter();
}

export function onReady(waiter: () => void): void {
  if (shared.readyAt !== null) waiter();
  else readyWaiters.push(waiter);
}

export function harnessOn(): boolean {
  return !!shared.config && (shared.config.drive || shared.config.perf);
}

if (!isDemo)
  void import("@tauri-apps/api/core")
    .then((tauri) => tauri.invoke<Config>("harness_config"))
    .then((found) => {
      shared.config = found;
      setClock(found.clock);
      if (found.drive || found.perf) void import("./harness").then((harness) => harness.start(found));
      else stopIpcLog();
    })
    .catch(() => stopIpcLog());
