type Call = { cmd: string; start: number; end: number; failed: boolean; result: unknown };
export type IpcCall = { cmd: string; start: number; end: number; ms: number; bytes: number; failed: boolean };

const LIMIT = 4000;
let calls: Call[] | null = [];

const epoch = (at: number) => performance.timeOrigin + at;

export function stopIpcLog(): void {
  calls = null;
}

function size(result: unknown): number {
  if (result === undefined) return 0;
  try {
    return new TextEncoder().encode(JSON.stringify(result) ?? "").length;
  } catch {
    return -1;
  }
}

export function takeIpcLog(): IpcCall[] {
  const taken = (calls ?? []).map(({ cmd, start, end, failed, result }) => ({
    cmd,
    start: Math.round(epoch(start) * 10) / 10,
    end: Math.round(epoch(end) * 10) / 10,
    ms: Math.round((end - start) * 100) / 100,
    bytes: size(result),
    failed,
  }));
  if (calls) calls = [];
  return taken;
}

export function logged<F extends (cmd: string, args?: never) => Promise<unknown>>(invoke: F): F {
  return ((cmd: string, args?: never) => {
    if (!calls) return invoke(cmd, args);
    const start = performance.now();
    const keep = (failed: boolean, result: unknown) => {
      if (!calls) return;
      calls.push({ cmd, start, end: performance.now(), failed, result });
      if (calls.length > LIMIT) calls.shift();
    };
    return invoke(cmd, args).then(
      (result) => {
        keep(false, result);
        return result;
      },
      (error: unknown) => {
        keep(true, String(error));
        throw error;
      },
    );
  }) as F;
}
