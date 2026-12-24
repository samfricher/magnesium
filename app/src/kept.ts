export function readJson<T>(name: string): T | null {
  try {
    return JSON.parse(window.localStorage.getItem(name) ?? "null") as T | null;
  } catch {
    return null;
  }
}

export function writeJson(name: string, value: unknown): void {
  try {
    window.localStorage.setItem(name, JSON.stringify(value));
  } catch {
  }
}

export function keptUnder<Value extends object>(name: string, most: number) {
  type Row = Value & { seenMs: number };
  let rows: Record<string, Row> | null = null;
  let timer: number | undefined;
  const all = () => (rows ??= readJson<{ by: Record<string, Row> }>(name)?.by ?? {});
  const flush = () => {
    window.clearTimeout(timer);
    if (rows) writeJson(name, { by: rows });
  };
  if (typeof window !== "undefined") window.addEventListener("pagehide", flush);
  return {
    flush,
    keys: () => Object.keys(all()),
    get: (key: string): Row | undefined => all()[key],
    put: (key: string, value: Value | null) => {
      const by = all();
      if (!value && !by[key]) return;
      if (value) by[key] = { ...value, seenMs: Date.now() };
      else delete by[key];
      const oldest = Object.keys(by).sort((a, b) => by[a].seenMs - by[b].seenMs);
      for (const old of oldest.slice(0, -most)) delete by[old];
      window.clearTimeout(timer);
      timer = window.setTimeout(flush, 300);
    },
    move: (from: string, to: string) => {
      const by = all();
      if (!by[from] || by[to]) return;
      by[to] = by[from];
      delete by[from];
      flush();
    },
  };
}
