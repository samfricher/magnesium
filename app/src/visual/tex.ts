const CODE = /\/\/.*|\/\*[^]*?\*\/|String\.raw`|(?:return|typeof|case)\b\s*|[\w$.)\]]+\s*(?:\/(?![/*]))?|\/(?:\\.|\[(?:\\.|[^\]\\\n])*\]|[^/\\\n[])+\/[a-z]*|[^]/y;
const COMMAND = /\\(?=[a-z])(?!u[0-9a-f]{4}|u\{)/iy;
const LETTER = /\\[^]|[^]/y;

export function wholeTex(source: string): string {
  let at = 0;
  let out = "";
  const take = (kind: RegExp): string => {
    kind.lastIndex = at;
    const found = kind.exec(source)?.[0] ?? "";
    at += found.length;
    out += found;
    return found;
  };
  const words = (quote: string, raw: boolean): void => {
    let maths = false;
    while (at < source.length) {
      if (quote === "`" && source.startsWith("${", at)) {
        take(LETTER);
        take(LETTER);
        code();
      } else if (maths && !raw && take(COMMAND)) out += "\\";
      else {
        const one = take(LETTER);
        if (one === quote || (one === "\n" && quote !== "`")) return;
        if (one === "$") maths = !maths;
      }
    }
  };
  const code = (): void => {
    for (let deep = 0; at < source.length; ) {
      const part = take(CODE);
      if (part === "{") deep += 1;
      if (part === "}" && --deep < 0) return;
      if (/^["'`]$/.test(part)) words(part, false);
      if (part === "String.raw`") words("`", true);
    }
  };
  while (at < source.length) code();
  return out;
}
