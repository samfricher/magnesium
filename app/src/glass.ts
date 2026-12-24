import { useEffect, useSyncExternalStore } from "react";

import { api } from "./bridge";
import type { GlassState } from "./types";

let level = 0;
let state: GlassState | null = null;
let asked = "off";
const listeners = new Set<() => void>();

function sync(): void {
  const root = document.documentElement;
  const on = level !== 0 && state !== null && state.can && !state.reduce;
  const material = !on ? null : level < 0 || !state!.liquid ? "frosted" : "liquid";
  root.style.setProperty("--glass", material && String(Math.abs(level) / 10));
  if (material) root.dataset.glass = material;
  else delete root.dataset.glass;
  const { scheme } = root.dataset;
  const ask = material ? `${material}:${scheme}` : "off";
  if (ask === asked) return;
  asked = ask;
  void api.setGlass(material, scheme ? scheme === "dark" : null).catch(() => delete root.dataset.glass);
}

async function readState(): Promise<void> {
  state = await api.glassState().catch(() => ({ can: false, liquid: false, reduce: false }));
  sync();
  listeners.forEach((listener) => listener());
}

export function wantGlass(chosen: number): void {
  level = chosen;
  if (level !== 0 && state === null) void readState();
  else sync();
}

window.addEventListener("focus", () => {
  if (state !== null) void readState();
});

function listen(listener: () => void) {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

export function useGlassState(): GlassState | null {
  useEffect(() => {
    if (state === null) void readState();
  }, []);
  return useSyncExternalStore(listen, () => state);
}
