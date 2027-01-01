export function readJson<T extends object>(name: string, usual: T): T {
  try {
    return { ...usual, ...JSON.parse(window.localStorage.getItem(name) ?? "{}") };
  } catch {
    return usual;
  }
}

export function writeJson(name: string, value: unknown): void {
  try {
    window.localStorage.setItem(name, JSON.stringify(value));
  } catch {
  }
}

export function keptUnder<Value extends object>(name: string, most: number, blank: Value) {
  type Row = Value & { seenMs: number };
  let rows: Record<string, Row> | null = null;
  let timer: number | undefined;
  const listeners = new Set<() => void>();
  const nothing: { by: Record<string, Row> } = { by: {} };
  const read = () => Object.entries(readJson(name, nothing).by).map(([key, row]) => [key, { ...blank, ...row }]);
  const all = (): Record<string, Row> => (rows ??= Object.fromEntries(read()));
  const flush = () => {
    window.clearTimeout(timer);
    if (rows) writeJson(name, { by: rows });
  };
  const changed = () => {
    window.clearTimeout(timer);
    timer = window.setTimeout(flush, 300);
    listeners.forEach((listener) => listener());
  };
  const get = (key: string): Value => all()[key] ?? blank;
  if (typeof window !== "undefined") window.addEventListener("pagehide", flush);
  return {
    get,
    flush,
    listen: (listener: () => void) => {
      listeners.add(listener);
      return () => void listeners.delete(listener);
    },
    keep: (key: string, change: Partial<Value>) => {
      const by = all();
      by[key] = { ...get(key), ...change, seenMs: Date.now() };
      const keys = Object.keys(by);
      if (keys.length > most) delete by[keys.reduce((oldest, each) => ((by[each]?.seenMs ?? 0) < (by[oldest]?.seenMs ?? 0) ? each : oldest))];
      changed();
    },
    move: (from: string, to: string) => {
      const by = all();
      if (!by[from] || by[to]) return;
      by[to] = by[from];
      delete by[from];
      changed();
      flush();
    },
  };
}
