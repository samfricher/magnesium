export type SourceRef = { path: string; page: number | null; find: string | null };

const CODE = "hs lhs elm ml mli rkt scm lisp clj ex exs erl scala lean v agda pl py r jl m java kt c h cc cpp hpp cs go rs swift js jsx ts tsx rb php sql s asm bib".split(" ");
const SHOWN = ["pdf", "txt", "md", "markdown", "qmd", "rmd", "tex", "csv", "json", "rst", "png", "jpg", "jpeg", "gif", "webp", ...CODE];

export function isLocalHref(href: string): boolean {
  if (href === "" || href.startsWith("#")) return false;
  return !/^[a-z][a-z0-9+.-]*:/i.test(href) || href.startsWith("file:");
}

function decode(text: string): string {
  try {
    return decodeURIComponent(text);
  } catch {
    return text;
  }
}

const SPLIT = new RegExp(`^(.*?\\.(?:${SHOWN.join("|")}))(?:#(.*))?$`, "i");

export function sourceRef(href: string): SourceRef | null {
  if (!isLocalHref(href)) return null;
  const found = SPLIT.exec(href.replace(/^file:\/\//, "").trim());
  if (!found) return null;
  const path = decode(found[1]).trim();
  const place = found[2] ?? "";
  if (path === "" || /^\.[a-z0-9]+$/i.test(path)) return null;
  const page = /(?:^|&)page=(\d{1,5})(?:&|$)/.exec(place)?.[1];
  const number = page ? Number(page) : null;
  const cited = /(?:^|&)q=([^&]*)/.exec(place)?.[1];
  const find = cited ? decode(cited.replace(/\+/g, " ")).replace(/\s+/g, " ").trim().slice(0, 300) : "";
  return { path, page: number !== null && number >= 1 ? number : null, find: find === "" ? null : find };
}
