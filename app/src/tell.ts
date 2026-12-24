export function byFolder<Said = void>() {
  const listeners = new Map<string, Set<(said: Said) => void>>();
  return {
    on: (folder: string, listener: (said: Said) => void) => {
      const here = listeners.get(folder) ?? new Set();
      listeners.set(folder, here.add(listener));
      return () => void here.delete(listener);
    },
    tell: (folder: string, said: Said) => listeners.get(folder)?.forEach((listener) => listener(said)),
  };
}
