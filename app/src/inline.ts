let full: ((src: string) => string) | null = null;
let loading: Promise<void> | null = null;

const MARKED = /[\\$*_`~<>&[\]^]|https?:|www\./;
const escape = (text: string) => text.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");

export function useFullInline(render: (src: string) => string): void {
  full = render;
}

export function inlineHtml(src: string): string {
  if (full) return full(src);
  return escape(src.replace(/\s*\n+\s*/g, " "));
}

export function waitsForFull(src: string): boolean {
  return full === null && MARKED.test(src);
}

export function loadFullInline(): Promise<void> {
  if (full) return Promise.resolve();
  loading ??= import("./render").then((module) => {
    full = module.renderInline;
  });
  return loading;
}
