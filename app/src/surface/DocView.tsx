import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";

import { api } from "../bridge";
import type { OpenDoc } from "../docs";
import { openPdf, type Pdf } from "../pdf";
import { renderMarkdown } from "../render";
import { useTimer } from "../timer";
import type { Source } from "../types";
import { CITED_FROM_TOP, citedRange, shownOnce } from "./cited";
import { PdfDoc } from "./PdfDoc";
import { drawDiagrams, loadImages, useDiagramsInScheme } from "./Rich";

const CITED_NAME = "doc-cited";
const SAVE_MS = 200;

export type Cited = { path: string; text: string };
export type DocHandle = { zoom: (by: 1 | -1 | 0) => void; focus: () => void };
export type DocState = { zoom: number | null; refused: boolean };

function onLink(event: React.MouseEvent) {
  const link = (event.target as Element).closest("a");
  if (!link) return;
  event.preventDefault();
  const href = link.getAttribute("href") ?? "";
  if (/^https?:\/\//i.test(href)) void api.openUrl(href);
}

function FlowDoc({ source, doc, folder, find, onPlace }: { source: Source; doc: OpenDoc; folder: string; find: Cited | null; onPlace: (change: Partial<OpenDoc>) => void }) {
  const box = useRef<HTMLDivElement>(null);
  const saveSoon = useTimer();
  const page = useMemo(() => (/\.(md|markdown)$/i.test(doc.path) ? renderMarkdown(source.text ?? "") : null), [source]);
  const toPlace = () => {
    const el = box.current!;
    if (el.scrollTop === 0) el.scrollTop = doc.scroll * Math.max(0, el.scrollHeight - el.clientHeight);
  };
  useLayoutEffect(toPlace, []);
  useEffect(() => {
    if (page === null) return;
    void drawDiagrams(box.current!, false);
    loadImages(box.current!, true, { folder, within: doc.path.split("/").slice(0, -1).join("/") });
  }, [page]);
  useDiagramsInScheme(box);
  useLayoutEffect(() => {
    const el = box.current!;
    const range = find && citedRange(el, find.text);
    if (!range) return;
    CSS.highlights?.set(CITED_NAME, new Highlight(range));
    if (!shownOnce.has(find)) {
      shownOnce.add(find);
      el.scrollTop += range.getBoundingClientRect().top - el.getBoundingClientRect().top - el.clientHeight * CITED_FROM_TOP;
    }
    return () => void CSS.highlights?.delete(CITED_NAME);
  }, [find]);
  const onScroll = () =>
    saveSoon(() => {
      const el = box.current!;
      const most = el.scrollHeight - el.clientHeight;
      onPlace({ scroll: most > 0 ? Math.min(1, Math.max(0, el.scrollTop / most)) : 0 });
    }, SAVE_MS);
  return (
    <div className="doc-holder">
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
    </div>
  );
}

type Props = {
  doc: OpenDoc;
  folder: string;
  goTo: number;
  find?: Cited | null;
  onPlace: (change: Partial<OpenDoc>) => void;
  onNote: (note: string) => void;
  onState: (state: DocState) => void;
  onReady: () => void;
};

export function DocView({ doc, folder, goTo, find, onPlace, onNote, onState, onReady }: Props) {
  const [shown, setShown] = useState<{ source?: Source; pdf?: Pdf; failed?: string }>({});
  const { source, pdf, failed } = shown;
  const cited = find?.path === doc.path ? find : null;

  useEffect(() => {
    let left = false;
    let opened: Pdf | undefined;
    void (async () => {
      try {
        const source = await api.source(doc.path, folder);
        if (!left && source.kind === "pdf") opened = await openPdf(await api.sourcePdf(doc.path, folder));
        if (left) return void opened?.destroy();
        if (!opened) onState({ zoom: null, refused: false });
        setShown({ source, pdf: opened });
      } catch (problem) {
        if (left) return;
        const failed = String(problem).replace(/^Error: /, "");
        setShown({ failed });
        onState({ zoom: null, refused: /answer key/i.test(failed) });
      }
    })();
    return () => {
      left = true;
      void opened?.destroy();
    };
  }, []);

  const ready = pdf !== undefined || source !== undefined;
  useEffect(() => {
    if (ready) onReady();
  }, [ready]);

  const onZoom = useMemo(() => (zoom: number) => onState({ zoom, refused: false }), [onState]);

  if (failed !== undefined) return <p className="doc-note">{failed}</p>;
  if (pdf) return <PdfDoc pdf={pdf} doc={doc} goTo={goTo} find={cited} onPlace={onPlace} onNote={onNote} onZoom={onZoom} />;
  if (source) return <FlowDoc source={source} doc={doc} folder={folder} find={cited} onPlace={onPlace} />;
  return <p className="doc-note">Opening…</p>;
}
