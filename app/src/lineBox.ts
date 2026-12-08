export type LineBox = {
  el: HTMLElement;
  value: () => string;
  from: () => number;
  to: () => number;
  select: (from: number, to?: number) => void;
  focus: () => void;
  focused: () => boolean;
  blur: () => void;
  put: (value: string) => void;
};

const boxes = new WeakMap<Element, LineBox>();

export const boxOf = (el: Element | null): LineBox | null => (el ? (boxes.get(el) ?? null) : null);

export function keepBox(box: LineBox): () => void {
  const el = box.el;
  boxes.set(el, box);
  return () => {
    boxes.delete(el);
  };
}
