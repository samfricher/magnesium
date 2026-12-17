export function titleIn(source: string): string {
  const found = /\btitle\s*:\s*(["'`])((?:\\.|(?!\1)[^\\\n])*)\1/.exec(source);
  return found ? found[2].replace(/\\(["'`\\])/g, "$1") : "";
}
