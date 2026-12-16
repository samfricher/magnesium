const LETTER = /[a-zA-Z]/;

export function wholeTex(source: string): string {
  let out = "";
  let i = 0;
  const depth: number[] = [];
  let braces = 0;
  let lastWord = "";

  const literal = (quote: string, raw: boolean): void => {
    let math = false;
    while (i < source.length) {
      const c = source[i];
      if (c === "\\") {
        const next = source[i + 1] ?? "";
        if (!raw && math && LETTER.test(next) && !/^\\u(?:[0-9a-f]{4}|\{)/i.test(source.slice(i, i + 6))) out += "\\\\";
        else {
          out += c + next;
          i += 2;
          continue;
        }
        i += 1;
        continue;
      }
      if (quote === "`" && c === "$" && source[i + 1] === "{") {
        out += "${";
        i += 2;
        depth.push(braces);
        braces = 0;
        code(true);
        out += "}";
        i += 1;
        braces = depth.pop() ?? 0;
        continue;
      }
      if (c === quote) {
        out += c;
        i += 1;
        return;
      }
      if (c === "\n" && quote !== "`") return;
      if (c === "$") math = !math;
      out += c;
      i += 1;
    }
  };

  const regexAllowed = () => /(?:^|[=(,;:!&|?{}[+\-*%<>~^]|return|typeof|case|=>)\s*$/.test(out.slice(-12));

  const code = (inside: boolean): void => {
    while (i < source.length) {
      const c = source[i];
      if (inside && c === "}" && braces === 0) return;
      if (c === "{") braces += 1;
      if (c === "}") braces -= 1;
      if (c === "/" && source[i + 1] === "/") {
        const end = source.indexOf("\n", i);
        const stop = end === -1 ? source.length : end;
        out += source.slice(i, stop);
        i = stop;
        continue;
      }
      if (c === "/" && source[i + 1] === "*") {
        const end = source.indexOf("*/", i + 2);
        const stop = end === -1 ? source.length : end + 2;
        out += source.slice(i, stop);
        i = stop;
        continue;
      }
      if (c === "/" && regexAllowed()) {
        const found = /^\/(?:\\.|\[(?:\\.|[^\]\\\n])*\]|[^/\\\n[])+\/[a-z]*/.exec(source.slice(i));
        if (found) {
          out += found[0];
          i += found[0].length;
          continue;
        }
      }
      if (c === '"' || c === "'" || c === "`") {
        const raw = c === "`" && lastWord === "String.raw";
        out += c;
        i += 1;
        literal(c, raw);
        lastWord = "";
        continue;
      }
      const word = /^[A-Za-z_$][\w$.]*/.exec(source.slice(i, i + 80));
      if (word) {
        lastWord = word[0];
        out += word[0];
        i += word[0].length;
        continue;
      }
      if (!/\s/.test(c)) lastWord = "";
      out += c;
      i += 1;
    }
  };

  code(false);
  return out;
}
