import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";

import { api } from "../bridge";
import { drawDiagrams, useDark } from "../diagrams";
import type { OpenDoc } from "../docs";
import { openPdf, type Pdf } from "../pdf";
import { renderMarkdown } from "../render";
import { closest, onPage } from "../stable";
import { useTimer } from "../timer";
import type { Source } from "../types";
import { CITED_FROM_TOP, citedRange, shownOnce } from "./cited";
import { PdfDoc } from "./PdfDoc";
import { loadImages } from "./Rich";

const CITED_NAME = "doc-cited";
const SAVE_MS = 200;

export type Cited = { path: string; text: string };
export type DocHandle = { zoom: (by: 1 | -1 | 0) => void; focus: () => void };
export type DocState = { zoom: number | null; refused: boolean };

function onLink(event: React.MouseEvent) {
  const link = closest(event.nativeEvent, "a");
  if (!link) return;
  event.preventDefault();
  const href = link.getAttribute("href") ?? "";
  if (/^https?:\/\//i.test(href)) void api.openUrl(href);
}

function FlowDoc({ source, doc, folder, find, onPlace }: { source: Source; doc: OpenDoc; folder: string; find: Cited | null; onPlace: (change: Partial<OpenDoc>) => void }) {
  const box = useRef<HTMLDivElement>(null);
  const saveSoon = useTimer();
  const dark = useDark();
  const page = useMemo(() => (/\.(md|markdown)$/i.test(doc.path) ? renderMarkdown(source.text ?? "") : null), [source]);
  const toPlace = () => {
    const el = onPage(box);
    if (el.scrollTop === 0) el.scrollTop = doc.scroll * Math.max(0, el.scrollHeight - el.clientHeight);
  };
  useLayoutEffect(toPlace, []);
  useEffect(() => {
    if (page === null) return;
    loadImages(onPage(box), folder, doc.path.slice(0, Math.max(0, doc.path.lastIndexOf("/"))));
  }, [page]);
  useEffect(() => drawDiagrams(onPage(box)), [page, dark]);
  useLayoutEffect(() => {
    const el = onPage(box);
    const range = find && citedRange(el, find.text);
    if (!range) return;
    CSS.highlights.set(CITED_NAME, new Highlight(range));
    if (!shownOnce.has(find)) {
      shownOnce.add(find);
      el.scrollTop += range.getBoundingClientRect().top - el.getBoundingClientRect().top - el.clientHeight * CITED_FROM_TOP;
    }
    return () => void CSS.highlights.delete(CITED_NAME);
  }, [find]);
  const onScroll = () =>
    saveSoon(() => {
      const el = onPage(box);
      const most = el.scrollHeight - el.clientHeight;
      onPlace({ scroll: most > 0 ? Math.min(1, Math.max(0, el.scrollTop / most)) : 0 });
    }, SAVE_MS);
  return (
    <div className="doc-scroll doc-flow" ref={box} tabIndex={0} onScroll={onScroll} data-role="doc-flow" data-drive="doc-flow">
      {source.kind === "image" && source.image ? (
        <img className="doc-image" src={source.image} alt="" onLoad={toPlace} />
      ) : page !== null ? (
        <div className="prose doc-prose" onClick={onLink} dangerouslySetInnerHTML={{ __html: page }} />
      ) : (
        <pre className="doc-text">{source.text}</pre>
      )}
      {source.truncated && <p className="doc-note">Only the start of this file is shown.</p>}
    </div>
  );
}

type Props = {
  doc: OpenDoc;
  folder: string;
  goTo: number;
  find: Cited | null;
  onPlace: (change: Partial<OpenDoc>) => void;
  onNote: (note: string) => void;
  onState: (state: DocState) => void;
  onReady: () => void;
};

type Shown = { kind: "opening" } | { kind: "failed"; why: string } | { kind: "pdf"; pdf: Pdf } | { kind: "flow"; source: Source };

export function DocView({ doc, folder, goTo, find, onPlace, onNote, onState, onReady }: Props) {
  const [shown, setShown] = useState<Shown>({ kind: "opening" });
  const cited = find?.path === doc.path ? find : null;

  useEffect(() => {
    let left = false;
    const read = async (): Promise<Shown> => {
      const source = await api.source(doc.path, folder);
      return source.kind === "pdf" ? { kind: "pdf", pdf: await openPdf(await api.sourcePdf(doc.path, folder)) } : { kind: "flow", source };
    };
    const reading = read().catch((problem: unknown): Shown => ({ kind: "failed", why: String(problem).replace(/^Error: /, "") }));
    void reading.then((found) => {
      if (left) return;
      setShown(found);
      if (found.kind !== "pdf") onState({ zoom: null, refused: found.kind === "failed" && /answer key/i.test(found.why) });
    });
    return () => {
      left = true;
      void reading.then((found) => (found.kind === "pdf" ? found.pdf.destroy() : undefined));
    };
  }, []);
  useEffect(() => {
    if (shown.kind === "pdf" || shown.kind === "flow") onReady();
  }, [shown]);

  switch (shown.kind) {
    case "opening":
      return <p className="doc-note">Opening…</p>;
    case "failed":
      return <p className="doc-note">{shown.why}</p>;
    case "pdf":
      return <PdfDoc pdf={shown.pdf} doc={doc} goTo={goTo} find={cited} onPlace={onPlace} onNote={onNote} onZoom={(zoom) => onState({ zoom, refused: false })} />;
    case "flow":
      return <FlowDoc source={shown.source} doc={doc} folder={folder} find={cited} onPlace={onPlace} />;
  }
}
