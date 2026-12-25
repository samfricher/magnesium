import { useEffect, useLayoutEffect, useRef, useState, type MutableRefObject, type RefObject } from "react";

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

export function useWidth(box: RefObject<HTMLElement | null>): number {
  const [width, setWidth] = useState(0);
  useLayoutEffect(() => {
    const el = box.current!;
    const read = () => el.clientWidth > 0 && setWidth(el.clientWidth);
    read();
    const watch = new ResizeObserver(read);
    watch.observe(el);
    return () => watch.disconnect();
  }, []);
  return width;
}

export function useClosing(open: boolean, isOurs: (target: Element) => boolean | undefined, close: (back: boolean) => void): void {
  const onKey = useStable((event: KeyboardEvent) => {
    if (event.key !== "Escape") return;
    event.preventDefault();
    event.stopPropagation();
    close(true);
  });
  const onAway = useStable((event: Event) => {
    if (event.target instanceof Element && !isOurs(event.target)) close(false);
  });
  useEffect(() => {
    if (!open) return;
    document.addEventListener("keydown", onKey, true);
    document.addEventListener("mousedown", onAway);
    document.addEventListener("focusin", onAway);
    return () => {
      document.removeEventListener("keydown", onKey, true);
      document.removeEventListener("mousedown", onAway);
      document.removeEventListener("focusin", onAway);
    };
  }, [open]);
}
