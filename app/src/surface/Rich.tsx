import { lazy, memo, Suspense, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import { createPortal } from "react-dom";
import "temml/dist/Temml-Local.css";

import { drawBlocks } from "../blocks";
import { api } from "../bridge";
import { holdBack, renderMarkdown, setSourcesApart } from "../render";
import { drawTaskRule } from "../taskRule";
import { docTitle } from "../docs";
import { decode, isLocalHref, sourceRef, type SourceRef } from "../sources";
import { titleIn } from "../visual/store";

const Visual = lazy(() => import("../visual/Visual"));

const OWN = ":not(.visual *)";

const dark = () => {
  const set = document.documentElement.dataset.scheme;
  return set ? set === "dark" : window.matchMedia("(prefers-color-scheme: dark)").matches;
};

function onScheme(changed: () => void): () => void {
  const system = window.matchMedia("(prefers-color-scheme: dark)");
  const chosen = new MutationObserver(changed);
  chosen.observe(document.documentElement, { attributeFilter: ["data-scheme"] });
  system.addEventListener("change", changed);
  return () => {
    chosen.disconnect();
    system.removeEventListener("change", changed);
  };
}

const diagrams = new Map<string, string | Promise<void> | null>();
const keyOf = (source: string) => `${dark() ? "dark" : "light"}:${source}`;
let drawings = 0;

function inkOf(name: string): string {
  const probe = document.body.appendChild(document.createElement("span"));
  probe.style.color = `var(${name})`;
  const colour = getComputedStyle(probe).color;
  probe.remove();
  const scale = colour.startsWith("color(") ? 255 : 1;
  const parts = (colour.match(/[\d.]+/g) ?? []).slice(0, 3).map((part) => Math.round(Math.min(255, Number(part) * scale)));
  return `#${parts.map((part) => part.toString(16).padStart(2, "0")).join("")}`;
}

async function drawDiagram(source: string, room: number): Promise<string> {
  const mermaid = (await import("mermaid")).default;
  const draw = async (text: string) => {
    const id = `mg-diagram-${++drawings}`;
    try {
      const { svg } = await mermaid.render(id, text);
      return { svg, wide: Number(/viewBox="[\d.-]+ [\d.-]+ ([\d.]+)/.exec(svg)?.[1] ?? 0) };
    } finally {
      document.getElementById(`d${id}`)?.remove();
    }
  };
  const text = inkOf("--text");
  const ground = inkOf("--ground");
  mermaid.initialize({
    startOnLoad: false,
    securityLevel: "strict",
    theme: "base",
    fontFamily: '-apple-system, BlinkMacSystemFont, "SF Pro Text", sans-serif',
    flowchart: { useMaxWidth: false },
    sequence: { useMaxWidth: false },
    themeVariables: {
      darkMode: dark(),
      background: "transparent",
      fontSize: "15px",
      primaryColor: inkOf("--raised"),
      primaryTextColor: text,
      primaryBorderColor: inkOf("--faint"),
      lineColor: inkOf("--quiet"),
      secondaryColor: inkOf("--tint"),
      tertiaryColor: ground,
      textColor: text,
      edgeLabelBackground: ground,
    },
  });
  const across = await draw(source);
  const flow = /^(\s*(?:graph|flowchart)\s+)LR\b/i;
  const down = across.wide > room * 1.4 && flow.test(source) ? await draw(source.replace(flow, "$1TB")).catch(() => null) : null;
  return down && down.wide < across.wide ? down.svg : across.svg;
}

function fillDiagram(holder: HTMLElement, drawn: string) {
  holder.innerHTML = drawn;
  const svg = holder.querySelector("svg");
  if (svg) svg.style.minWidth = `${Math.round(parseFloat(svg.getAttribute("width") ?? "0") * 0.8)}px`;
}

function putDiagrams(root: HTMLElement): HTMLElement[] {
  return Array.from(root.querySelectorAll<HTMLElement>(`pre > code.language-mermaid${OWN}`)).filter((code) => {
    const source = code.textContent ?? "";
    const drawn = diagrams.get(keyOf(source));
    if (typeof drawn === "string") {
      const holder = document.createElement("div");
      holder.className = "diagram";
      holder.dataset.source = source;
      fillDiagram(holder, drawn);
      code.parentElement!.replaceWith(holder);
    } else if (drawn === null) code.parentElement!.classList.add("undrawn");
    return drawn === undefined || drawn instanceof Promise;
  });
}

let roomSeen = 0;

async function readyDiagram(root: HTMLElement, source: string) {
  const key = keyOf(source);
  if (roomSeen === 0 || root.checkVisibility()) roomSeen = root.clientWidth - 32;
  if (!diagrams.has(key)) {
    const drawing = drawDiagram(source, roomSeen).catch(() => null);
    diagrams.set(key, drawing.then((svg) => void diagrams.set(key, svg)));
  }
  await diagrams.get(key);
}

async function redrawDiagrams(root: HTMLElement) {
  for (const holder of root.querySelectorAll<HTMLElement>(`.diagram[data-source]${OWN}`)) {
    const source = holder.dataset.source ?? "";
    await readyDiagram(root, source);
    const drawn = diagrams.get(keyOf(source));
    if (typeof drawn === "string") fillDiagram(holder, drawn);
  }
}

export function useDiagramsInScheme(root: { current: HTMLElement | null }) {
  const isDark = useSyncExternalStore(onScheme, dark);
  const drawnDark = useRef(isDark);
  useEffect(() => {
    if (drawnDark.current !== isDark) void redrawDiagrams(root.current!);
    drawnDark.current = isDark;
  }, [isDark]);
}

export async function drawDiagrams(root: HTMLElement, writing: boolean) {
  const last = root.lastElementChild;
  for (const code of putDiagrams(root).filter((each) => !writing || each.parentElement !== last)) {
    await readyDiagram(root, code.textContent ?? "");
    if (root.isConnected) putDiagrams(root);
  }
}

const pictures = new Map<string, Promise<string>>();

export type From = { folder: string; within?: string };

const localPath = (href: string) => decode(href.replace(/^file:\/\//, ""));

async function pictureAt(src: string, final: boolean, { folder, within = "" }: From): Promise<string> {
  if (src.startsWith("data:image/")) return src;
  if (/^(?!file:)[a-z][a-z0-9+.-]*:/i.test(src)) throw "images from the web are not loaded";
  const local = localPath(src);
  const path = within === "" || local.startsWith("/") ? local : `${within}/${local}`;
  const key = `${folder}\u0000${path}`;
  const picture = (final ? undefined : pictures.get(key)) ?? api.image(path, folder);
  if (final) pictures.delete(key);
  else pictures.set(key, picture);
  picture.catch(() => pictures.delete(key));
  return picture;
}

export function loadImages(root: HTMLElement, final: boolean, from: From) {
  root.querySelectorAll<HTMLImageElement>(`img[data-src]${OWN}`).forEach((image) => {
    const src = image.dataset.src ?? "";
    delete image.dataset.src;
    const missing = (why: unknown) => {
      const note = document.createElement("span");
      note.className = "missing";
      note.textContent = `[${image.alt || "image"}: ${why}]`;
      image.replaceWith(note);
    };
    void pictureAt(src, final, from).then((picture) => (image.src = picture), missing);
  });
}

const FILE = /^(?:\.{0,2}\/)?[\w .()+#,'-]+(?:\/[\w .()+#,'-]+)*\.(?:pdf|png|jpe?g|gif|webp|md|tex|txt|csv|html)$/i;

function markPaths(root: HTMLElement, linksOpen: boolean, opensNow?: (path: string) => boolean) {
  root.querySelectorAll<HTMLElement>(`:not(pre) > code${OWN}`).forEach((code) => {
    const path = code.dataset.path ?? (code.textContent ?? "").trim();
    if (path.length >= 200 || !FILE.test(path)) return;
    const open = linksOpen || Boolean(opensNow?.(path));
    code.classList.toggle("path", open);
    if (code.dataset.path) return;
    code.dataset.path = path;
    code.classList.add("titled");
    code.textContent = code.title = docTitle(path);
  });
  root.querySelectorAll<HTMLElement>(`:is(a.source, .source-shut)${OWN}`).forEach((link) => {
    const href = link.getAttribute("href") ?? link.dataset.href ?? "";
    const path = sourceRef(href)?.path;
    const words = (link.textContent ?? "").trim();
    if (path && ([href, path, href.split("#")[0]].includes(words) || (FILE.test(words) && words.includes("/")))) link.textContent = docTitle(path);
  });
}

type Props = {
  folder: string;
  text: string;
  final: boolean;
  onNote: (note: string) => void;
  linksOpen?: boolean;
  opensNow?: (path: string) => boolean;
  onSource: (source: SourceRef, from?: HTMLElement) => void;
  stopped?: boolean;
  task?: string;
  caret?: boolean;
  place: string | undefined;
};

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

type Spot = { holder: HTMLElement; source: string; nth: number };

function visualSpots(root: HTMLElement): Spot[] {
  const seen = new Map<string, number>();
  return Array.from(root.querySelectorAll<HTMLElement>(`.visual[data-source]${OWN}`), (holder) => {
    const source = holder.dataset.source ?? "";
    const nth = seen.get(source) ?? 0;
    seen.set(source, nth + 1);
    return { holder, source, nth };
  });
}

function sayPartial(root: HTMLElement, cut: boolean) {
  root.querySelectorAll<HTMLElement>(`.visual[data-partial]${OWN}`).forEach((holder) => {
    const title = titleIn(holder.dataset.partial ?? "");
    holder.classList.toggle("cut", cut);
    holder.textContent = cut ? "The picture here was cut off." : `Drawing${title ? ` ${title}` : ""}…`;
  });
}

const REM_PER_CHARACTER = 0.035;

export const Rich = memo(function Rich({ folder, text, final, onNote, linksOpen = true, opensNow, onSource, stopped = false, task, caret = false, place = "" }: Props) {
  const whole = final && !stopped;
  const held = useMemo(() => (whole ? { text, wait: false } : holdBack(text)), [text, whole]);
  const html = useMemo(() => {
    const linked = setSourcesApart(renderMarkdown(held.text, whole), linksOpen, opensNow);
    return caret ? withCaret(linked) : linked;
  }, [held.text, whole, linksOpen, opensNow, caret]);
  const ref = useRef<HTMLDivElement>(null);
  const ended = useRef(final);
  const [spots, setSpots] = useState<Spot[]>([]);

  useLayoutEffect(() => {
    const root = ref.current!;
    drawBlocks(root, html, final && !ended.current);
    ended.current = final;
    const next = visualSpots(root);
    setSpots((was) => (was.length === next.length && was.every((spot, n) => spot.holder === next[n].holder && spot.nth === next[n].nth) ? was : next));
    sayPartial(root, final);
    const fences = held.text.match(/^ {0,3}(?:```|~~~)/gm) ?? [];
    void drawDiagrams(root, !final && fences.length % 2 === 1);
  }, [html, final]);

  useLayoutEffect(() => {
    const root = ref.current!;
    if (task && final && !root.querySelector("div.task")) return drawTaskRule(root, task);
  }, [html, task, final]);

  useEffect(() => {
    const root = ref.current!;
    loadImages(root, final, { folder });
    markPaths(root, linksOpen, opensNow);
  }, [html, final, linksOpen, opensNow]);

  useDiagramsInScheme(ref);

  const onBeside = useCallback((path: string) => onSource({ path, page: null, find: null }), [onSource]);

  const onClick = async (event: React.MouseEvent<HTMLDivElement>) => {
    const on = event.target as HTMLElement;
    if (on.closest(".visual")) return;
    const link = on.closest<HTMLElement>("code.path, a");
    if (!link) {
      const blank = on.closest(".fmt-blank");
      if (blank && window.getSelection()?.isCollapsed !== false) blank.closest(".session")?.querySelector<HTMLElement>('.answer-card:not([hidden]) [data-drive="answer"], .foot > .line [data-drive="composer"]')?.focus();
      return;
    }
    event.preventDefault();
    const href = link.dataset.path ?? link.getAttribute("href") ?? "";
    const source = sourceRef(href);
    if (source) {
      if (linksOpen || opensNow?.(source.path)) onSource(source, link);
      return;
    }
    try {
      if (/^https?:\/\//i.test(href)) await api.openUrl(href);
      else if (isLocalHref(href)) await api.openFile(localPath(href), folder);
    } catch (error) {
      onNote(String(error));
    }
  };

  return (
    <>
      <div className="prose" ref={ref} style={{ containIntrinsicBlockSize: `auto ${(text.length * REM_PER_CHARACTER).toFixed(1)}rem` }} onClick={onClick} />
      {held.wait && !final && <div className="math-wait" aria-hidden="true" />}
      {spots.map((spot, n) =>
        createPortal(
          <Suspense fallback={null}>
            <Visual source={spot.source} place={`${place}#${spot.nth}`} onBeside={onBeside} />
          </Suspense>,
          spot.holder,
          `${n}`,
        ),
      )}
    </>
  );
});

export { Line } from "./Line";
