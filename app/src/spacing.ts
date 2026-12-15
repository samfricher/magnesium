import temml from "temml";

const SCRIPTED = /<(msub|msup|msubsup)((?: [^>]*)?)><mo((?: [^>]*)?)>([^<]+)<\/mo>/g;
const GIVEN: Record<string, string> = { "0.2778em": "rel", "0.2222em": "bin", "0.22em": "bin" };
const kinds = new Map<string, string>(Array.from("∥∣⊲⊳⊴⊵⋪⋫", (sign) => [sign, "rel"]));

function kindOf(sign: string): string {
  let kind = kinds.get(sign);
  if (kind === undefined) {
    try {
      const read = temml.__parse(`a ${sign.replace("&lt;", "<").replace("&gt;", ">")} b`, {})[1] as { type: string; family?: string } | undefined;
      kind = read?.type === "atom" && (read.family === "rel" || read.family === "bin") ? read.family : "";
    } catch {
      kind = "";
    }
    kinds.set(sign, kind);
  }
  return kind;
}

export function closeScripts(drawn: string): string {
  return drawn.replace(SCRIPTED, (whole, tag: string, outer: string, inner: string, sign: string) => {
    const given = / lspace="([^"]*)"/.exec(inner)?.[1];
    const kind = given === undefined ? kindOf(sign) : (GIVEN[given] ?? "");
    if (!kind) return whole;
    const named = outer.includes(' class="') ? outer.replace(' class="', ` class="spaced-${kind} `) : `${outer} class="spaced-${kind}"`;
    return `<${tag}${named}><mo${inner.replace(/ [lr]space="[^"]*"/g, "")} lspace="0em" rspace="0em">${sign}</mo>`;
  });
}
