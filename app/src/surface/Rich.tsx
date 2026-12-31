import { memo, useLayoutEffect, useMemo, useRef } from "react";
import "temml/dist/Temml-Local.css";

import { askAt } from "../ask";
import { drawBlocks } from "../blocks";
import { api } from "../bridge";
import { drawDiagrams, useDark } from "../diagrams";
import { isPaper } from "../docs";
import { holdBack, markSources, renderMarkdown } from "../render";
import { decode, isLocalHref, sourceRef, type SourceRef } from "../sources";

const localPath = (href: string) => decode(href.replace(/^file:\/\//, ""));

async function pictureAt(src: string, folder: string, within: string): Promise<string> {
  if (src.startsWith("data:image/")) return src;
  if (/^(?!file:)[a-z][a-z0-9+.-]*:/i.test(src)) throw "images from the web are not loaded";
  const local = localPath(src);
  return api.image(within === "" || local.startsWith("/") ? local : `${within}/${local}`, folder);
}

export function loadImages(root: HTMLElement, folder: string, within = "") {
  root.querySelectorAll<HTMLImageElement>("img[data-src]").forEach((image) => {
    const src = image.dataset.src ?? "";
    delete image.dataset.src;
    const missing = (why: unknown) => {
      const note = document.createElement("span");
      note.className = "missing";
      note.textContent = `[${image.alt || "image"}: ${String(why)}]`;
      image.replaceWith(note);
    };
    void pictureAt(src, folder, within).then((picture) => (image.src = picture), missing);
  });
}

export async function openLink(href: string, folder: string): Promise<void> {
  if (/^https?:\/\//i.test(href)) await api.openUrl(href);
  else if (isLocalHref(href)) await api.openFile(localPath(href), folder);
}

function withCaret(html: string): string {
  const caret = '<span class="cursor" aria-hidden="true"></span>';
  const holder = document.createElement("template");
  holder.innerHTML = html;
  let last = holder.content.lastElementChild;
  while (last?.lastElementChild && last.matches("div, ul, ol, blockquote")) last = last.lastElementChild;
  if (!last || last.matches("pre, table, hr, div, .formula-display")) return `${html}<p>${caret}</p>`;
  last.insertAdjacentHTML("beforeend", caret);
  return holder.innerHTML;
}

type Props = {
  folder: string;
  text: string;
  state: "writing" | "stopped" | "whole";
  asks?: boolean;
  linksOpen?: boolean;
  onSource: (source: SourceRef) => void;
  onNote: (note: string) => void;
};

export const Rich = memo(function Rich({ folder, text, state, asks = false, linksOpen = true, onSource, onNote }: Props) {
  const ref = useRef<HTMLDivElement>(null);
  const dark = useDark();
  const writing = state === "writing";
  const held = useMemo(() => (state === "whole" ? { text, wait: false } : holdBack(text)), [text, state]);
  const html = useMemo(() => {
    if (writing) return withCaret(renderMarkdown(held.text));
    const at = asks ? askAt(held.text) : 0;
    const from = renderMarkdown(held.text.slice(at), true);
    return at === 0 ? from : `${renderMarkdown(held.text.slice(0, at), true)}<div class="task">${from}</div>`;
  }, [held.text, writing, asks]);
  const opens = (path: string) => linksOpen || isPaper(path);

  const wrote = useRef(writing);
  useLayoutEffect(() => {
    const root = ref.current;
    if (!root) return;
    drawBlocks(root, html, wrote.current && !writing);
    wrote.current = writing;
    loadImages(root, folder);
  }, [html, writing]);
  useLayoutEffect(() => {
    if (ref.current) markSources(ref.current, opens);
  }, [html, linksOpen]);
  useLayoutEffect(() => {
    const fences = held.text.match(/^ {0,3}(?:```|~~~)/gm) ?? [];
    if (ref.current) drawDiagrams(ref.current, writing && fences.length % 2 === 1 ? ref.current.lastElementChild : null);
  }, [html, dark]);

  const onClick = (event: React.MouseEvent<HTMLDivElement>) => {
    if (!(event.target instanceof Element)) return;
    const link = event.target.closest<HTMLElement>("code.path, a");
    if (!link) return;
    event.preventDefault();
    const href = link.dataset.href ?? link.getAttribute("href") ?? "";
    const source = sourceRef(href);
    if (!source) openLink(href, folder).catch((problem: unknown) => onNote(String(problem)));
    else if (opens(source.path)) onSource(source);
  };

  return (
    <>
      <div className="prose" ref={ref} onClick={onClick} />
      {held.wait && writing && <div className="math-wait" aria-hidden="true" />}
    </>
  );
});
