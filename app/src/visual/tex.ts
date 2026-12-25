const CODE = /\/\/.*|\/\*[^]*?\*\/|String\.raw`|(?:return|typeof|case)\b\s*|[\w$.)\]]+\s*(?:\/(?![/*]))?|\/(?:\\.|\[(?:\\.|[^\]\\\n])*\]|[^/\\\n[])+\/[a-z]*|[^]/y;
const ESCAPE_LIKE = [
  "bar beta beth because begin between bf big bigcap bigcup bigg biggl biggr bigl bigoplus bigotimes bigr bigsqcup bigvee bigwedge binom bm bmod boldsymbol bot bowtie boxed bullet",
  "fbox flat forall frac frown",
  "nabla natural ncong ne nearrow neg neq newline nexists ngeq ni nleq nmid nonumber not notin nparallel nsubseteq nu nwarrow",
  "rVert rangle rbrace rbrack rceil rfloor rho right rightarrow rightharpoonup rightleftharpoons rm root rtimes rvert",
  "tag tan tanh tau tbinom text textbf textit textrm texttt tfrac therefore theta thickapprox thinspace tilde times to top triangle triangleq",
  "vDash varepsilon varkappa varnothing varphi varpi varrho varsigma vartheta vdash vdots vec vee vert vphantom vspace",
].join(" ").replaceAll(" ", "|");
const COMMAND = new RegExp(`\\\\(?=[A-Za-z])(?!u[0-9A-Fa-f]{4}|u\\{)(?:(?![bfnrtv])|(?=(?:${ESCAPE_LIKE})(?![A-Za-z])))`, "y");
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
