const PATH = "visual:";

type Open = { source: string; place: string; title: () => string };
export type News = { line: string; told: () => void };

const open = new Map<string, Open>();
let tell: ((root: HTMLElement) => News | null) | null = null;

export const isVisual = (path: string): boolean => path.startsWith(PATH);

export function pathFor(key: string, about: Open): string {
  open.set(key, about);
  return `${PATH}${key}`;
}

const at = (path: string): Open | null => (isVisual(path) ? (open.get(path.slice(PATH.length)) ?? null) : null);

export const sourceAt = (path: string): string | null => at(path)?.source ?? null;
export const pictureAt = (path: string): { source: string; place: string } | null => at(path);
export const visualTitle = (path: string): string => at(path)?.title() || "Picture";

export function tellsNews(teller: (root: HTMLElement) => News | null): void {
  tell = teller;
}

export const visualNews = (root: HTMLElement | null): News | null => (root && tell?.(root)) || null;
