import { useLayoutEffect, useRef, useState, type MutableRefObject, type RefObject } from "react";

export function onPage<T>(box: RefObject<T>): T {
  if (box.current === null) throw new Error("it is not on the page yet");
  return box.current;
}

export const composing = (event: KeyboardEvent): boolean => event.isComposing || event.keyCode === 229;

export const closest = (event: Pick<Event, "target">, selector: string): Element | null => (event.target instanceof Element ? event.target.closest(selector) : null);

export function leaveFocus(box: Element | null, within = "*"): boolean {
  const at = document.activeElement;
  const inside = at instanceof HTMLElement && box?.contains(at) === true && at.closest(within) !== null;
  if (inside) at.blur();
  return inside;
}

export function useLatest<T>(value: T): MutableRefObject<T> {
  const latest = useRef(value);
  latest.current = value;
  return latest;
}

export function useStable<Args extends unknown[], Result>(run: (...args: Args) => Result): (...args: Args) => Result {
  const latest = useLatest(run);
  return useRef((...args: Args) => latest.current(...args)).current;
}

export function useWidth(box: RefObject<HTMLElement>): number {
  const [width, setWidth] = useState(0);
  useLayoutEffect(() => {
    const el = onPage(box);
    const read = () => el.clientWidth > 0 && setWidth(el.clientWidth);
    read();
    const watch = new ResizeObserver(read);
    watch.observe(el);
    return () => watch.disconnect();
  }, []);
  return width;
}
