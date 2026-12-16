const FLOOR_MS = 300;
let factor = 1;

export function setClock(given: unknown): void {
  factor = typeof given === "number" && Number.isFinite(given) && given > 0 && given < 1 ? given : 1;
}

export function scaled(ms: number): number {
  if (factor >= 1) return ms;
  return Math.min(ms, Math.max(FLOOR_MS, Math.round(ms * factor)));
}
