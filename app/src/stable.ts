import { useLayoutEffect, useRef, type MutableRefObject } from "react";

export function useLatest<T>(value: T): MutableRefObject<T> {
  const latest = useRef(value);
  latest.current = value;
  return latest;
}

export function useStable<Args extends unknown[], Result>(run: (...args: Args) => Result): (...args: Args) => Result {
  const latest = useLatest(run);
  return useRef((...args: Args) => latest.current(...args)).current;
}

export function useMoved(key: string, move: (from: string, to: string) => void): void {
  const was = useRef(key);
  useLayoutEffect(() => {
    if (was.current !== key) move(was.current, key);
    was.current = key;
  }, [key]);
}
