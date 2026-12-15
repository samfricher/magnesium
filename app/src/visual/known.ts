const PATH = "visual:";

type Open = { source: string; title: () => string };

const open = new Map<string, Open>();
let tell: ((root: HTMLElement) => string | null) | null = null;

export const isVisual = (path: string): boolean => path.startsWith(PATH);

export function pathFor(key: string, about: Open): string {
  open.set(key, about);
  return `${PATH}${key}`;
}

const at = (path: string): Open | null => (isVisual(path) ? (open.get(path.slice(PATH.length)) ?? null) : null);

export const sourceAt = (path: string): string | null => at(path)?.source ?? null;
export const visualTitle = (path: string): string => at(path)?.title() || "Picture";

export function tellsNews(teller: (root: HTMLElement) => string | null): void {
  tell = teller;
}

export const visualNews = (root: HTMLElement | null): string | null => (root && tell?.(root)) || null;
