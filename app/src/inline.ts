let full: ((src: string) => string) | null = null;

const MARKED = /[\\$*_`~<>&[\]^]|https?:|www\./;

export function useFullInline(render: (src: string) => string): void {
  full = render;
}

export function inlineHtml(src: string): string {
  if (full) return full(src);
  return src.replace(/\s*\n+\s*/g, " ").replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
}

export const waitsForFull = (src: string): boolean => full === null && MARKED.test(src);

export async function loadFullInline(): Promise<void> {
  full ??= (await import("./render")).renderInline;
}
