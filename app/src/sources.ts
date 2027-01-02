export type SourceRef = { path: string; page: number | null; find: string | null };

const TEXT = "txt md markdown mdx qmd rmd tex csv html htm json rst adoc ipynb toml xml yaml yml".split(" ");
const CODE = "hs lhs elm ml mli rkt scm lisp clj ex exs erl scala lean v agda pl py r jl m java kt c h cc cpp hpp cs go rs swift js jsx ts tsx rb php sql s asm bib bash cjs css cts fish kts less mjs mts ps1 scss sh zsh cabal".split(" ");
export const SHOWN = ["pdf", "png", "jpg", "jpeg", "gif", "webp", ...TEXT, ...CODE];

export function isLocalHref(href: string): boolean {
  if (href === "" || href.startsWith("#")) return false;
  return !/^[a-z][a-z0-9+.-]*:/i.test(href) || href.startsWith("file:");
}

export function decode(text: string): string {
  return text.replace(/(?:%[0-9a-f]{2})+/gi, (run) => {
    try {
      return decodeURIComponent(run);
    } catch {
      return run;
    }
  });
}

const SPLIT = new RegExp(`^(.*?\\.(?:${SHOWN.join("|")}))(?:#(.*))?$`, "i");

export function sourceRef(href: string): SourceRef | null {
  if (!isLocalHref(href)) return null;
  const found = SPLIT.exec(href.replace(/^file:\/\//, "").trim());
  if (!found) return null;
  const path = decode(found[1] ?? "").trim();
  const place = found[2] ?? "";
  if (path === "" || /^\.[a-z0-9]+$/i.test(path)) return null;
  const page = /(?:^|&)page=(\d{1,5})(?:&|$)/.exec(place)?.[1];
  const number = page ? Number(page) : null;
  const cited = /(?:^|&)q=([^&]*)/.exec(place)?.[1];
  const find = cited ? decode(cited.replace(/\+/g, " ")).replace(/\s+/g, " ").trim().slice(0, 300) : "";
  return { path, page: number !== null && number >= 1 ? number : null, find: find === "" ? null : find };
}
