import { lazy, Suspense, useEffect, useRef, useState, type ReactNode } from "react";

import { api } from "../bridge";
import { docTitle, PANEL_MIN, stepZoom, withClosed, withOpened, withPlace, type Docs, type OpenDoc } from "../docs";
import { sourceRef } from "../sources";
import { pictureAt } from "../visual/store";
import { materialKind, materialTitle } from "../words";
import { MemorySwitch, type MemoryControl } from "./AnswerRow";
import { DocView, type Cited, type DocHandle, type DocState } from "./DocView";
import { Layer, type Row } from "./Layer";

const Visual = lazy(() => import("../visual/Visual"));

const MATERIAL = "Study/materials/";
const USUAL_WIDTH = PANEL_MIN + 28;

type Openable = { path: string; title: string; kind: string };

async function openableIn(folder: string): Promise<Openable[]> {
  const [home, material] = await Promise.all([api.home(folder).catch(() => null), api.materialList(folder).catch(() => null)]);
  if (!home && !material) throw new Error("the space could not be read");
  const papers = (home?.papers ?? []).map(({ path, name }) => ({ path, title: name, kind: "paper" }));
  const notes = (material?.names ?? []).map((name) => ({ path: MATERIAL + name, title: materialTitle(name), kind: materialKind(name) }));
  const others = notes.filter((each) => !papers.some((paper) => paper.path === each.path));
  return [...papers, ...others].filter((each) => sourceRef(each.path) !== null);
}

function Picker({ folder, docs, onOpen, onClose }: { folder: string; docs: Docs; onOpen: (path: string) => void; onClose: () => void }) {
  const [found, setFound] = useState<Openable[] | "failed" | null>(null);
  useEffect(() => void openableIn(folder).then(setFound, () => setFound("failed")), []);
  const rows = (found === "failed" ? [] : (found ?? [])).map(({ path, title, kind }): Row => {
    const hint = docs.open.some((doc) => doc.path === path) ? "open" : kind;
    return { id: path, thing: true, label: title, text: `${title} ${kind}`, hint, drive: `open-${title}`, run: () => onOpen(path) };
  });
  const placeholder = found === null ? "Reading the space…" : found === "failed" ? "This space could not be read" : found.length === 0 ? "Nothing to open in this space yet" : "A paper or a note";
  return <Layer name="Open a document" placeholder={placeholder} rows={rows} onClose={onClose} />;
}

function Grip({ width, onWidth }: { width: number; onWidth: (width: number) => void }) {
  const from = useRef<{ x: number; width: number } | null>(null);
  const onDown = (event: React.PointerEvent) => {
    if (event.button !== 0) return;
    event.preventDefault();
    event.currentTarget.setPointerCapture(event.pointerId);
    from.current = { x: event.clientX, width };
    document.documentElement.dataset.dragging = "panel";
  };
  const onMove = (event: React.PointerEvent) => from.current && onWidth(from.current.width + from.current.x - event.clientX);
  const onUp = () => {
    from.current = null;
    delete document.documentElement.dataset.dragging;
  };
  const onKeyDown = (event: React.KeyboardEvent) => {
    const by = event.key === "ArrowLeft" ? 24 : event.key === "ArrowRight" ? -24 : 0;
    if (by === 0) return;
    event.preventDefault();
    onWidth(width + by);
  };
  return (
    <div
      className="side-grip"
      role="separator"
      aria-orientation="vertical"
      aria-label="Panel width"
      aria-valuenow={width}
      aria-valuemin={PANEL_MIN}
      tabIndex={0}
      data-drive="panel-grip"
      onPointerDown={onDown}
      onPointerMove={onMove}
      onPointerUp={onUp}
      onPointerCancel={onUp}
      onKeyDown={onKeyDown}
      onDoubleClick={() => onWidth(USUAL_WIDTH)}
    />
  );
}

type Props = {
  plan: ReactNode | null;
  docs: Docs;
  folder: string;
  goTo: number;
  find?: Cited | null;
  width: number;
  expanded: boolean;
  onDocs: (docs: Docs) => void;
  onWidth: (width: number) => void;
  onExpand: (expanded: boolean) => void;
  onNote: (note: string) => void;
  handle: (handle: DocHandle | null) => void;
  picking: boolean;
  onPicking: (picking: boolean) => void;
  memory?: MemoryControl | null;
  id?: string;
};

export function SidePanel({ plan, docs, folder, width, expanded, onDocs, onNote, onPicking, ...props }: Props) {
  const shown = docs.open.find((doc) => doc.path === docs.shown) ?? (plan === null ? docs.open[0] : undefined);
  const picture = shown ? pictureAt(shown.path) : null;
  const memory = shown ? props.memory : null;
  const [{ zoom, refused }, setDocState] = useState<DocState>({ zoom: null, refused: false });
  const box = useRef<HTMLElement>(null);
  const docsNow = useRef(docs);
  docsNow.current = docs;

  const onPlace = (change: Partial<OpenDoc>) => onDocs(withPlace(docsNow.current, shown!.path, change));
  const zoomBy = (by: 1 | -1 | 0) => box.current && zoom !== null && onPlace({ zoom: by === 0 ? "fit" : stepZoom(zoom, by) });
  const waitedFrom = useRef<Element | null>(null);
  const focus = () => {
    const pages = box.current?.querySelector<HTMLElement>(".doc-scroll");
    waitedFrom.current = pages ? null : document.activeElement;
    pages?.focus({ preventScroll: true });
  };
  const onReady = () => {
    const at = document.activeElement;
    if (waitedFrom.current && (at === waitedFrom.current || at === document.body)) focus();
    waitedFrom.current = null;
  };
  useEffect(() => void props.handle(shown && !picture ? { zoom: zoomBy, focus } : null));

  const open = (path: string) => {
    onPicking(false);
    onDocs(withOpened(docs, path, null));
    window.setTimeout(focus, 120);
  };
  const share = (event: React.MouseEvent) => {
    const { x, y, width, height } = event.currentTarget.getBoundingClientRect();
    api.shareFile(shown!.path, folder, { x, y, width, height }).catch((problem) => onNote(String(problem)));
  };

  return (
    <>
      {props.picking && <Picker folder={folder} docs={docs} onOpen={open} onClose={() => onPicking(false)} />}
      <aside
        ref={box}
        className={`panel side${expanded ? " expanded" : ""}`}
        id={props.id}
        aria-label="Beside the lesson"
        data-role="side-panel"
        style={expanded ? undefined : { width: `${width}px` }}
      >
        {!expanded && <Grip width={width} onWidth={props.onWidth} />}
        <header className="side-head">
          <div className="side-switch" role="tablist" aria-label="Open in this session">
            {plan !== null && (
              <button type="button" role="tab" aria-selected={!shown} className={`side-tab${shown ? "" : " here"}`} data-drive="side-plan" onClick={() => onDocs({ ...docs, shown: null })}>
                Plan
              </button>
            )}
            {docs.open.map(({ path }) => {
              const here = path === shown?.path;
              const title = docTitle(path);
              return (
                <span key={path} className={`side-tab doc${here ? " here" : ""}`}>
                  <button type="button" role="tab" aria-selected={here} className="side-tab-name" title={title} data-drive={`doc-${title}`} onClick={() => onDocs({ ...docs, shown: path })}>
                    {title}
                  </button>
                  <button type="button" className="side-close" aria-label={`Close ${title}`} title="Close" data-drive={`close-doc-${title}`} onClick={() => onDocs(withClosed(docs, path))}>
                    ×
                  </button>
                </span>
              );
            })}
            <button type="button" className="side-open" aria-label="Open a document beside the lesson" title="Open a document" data-drive="open-document" onClick={() => onPicking(true)}>
              Open…
            </button>
          </div>
          <div className="side-tools">
            {shown && !picture && !memory && !refused && (
              <button type="button" className="bar-act" title="Share the document: AirDrop, Mail and the rest" data-drive="share-document" onClick={share}>
                Share…
              </button>
            )}
            {shown && !picture && !memory && zoom !== null && (
              <span className="side-zoom" role="group" aria-label="Zoom">
                <button type="button" className="bar-act" aria-label="Zoom out" title="Zoom out" data-drive="zoom-out" onClick={() => zoomBy(-1)}>
                  −
                </button>
                <button
                  type="button"
                  className="bar-act zoom-now"
                  title={shown.zoom === "fit" ? "As wide as the panel" : "Back to as wide as the panel"}
                  aria-label="Fit to the panel"
                  data-drive="zoom-fit"
                  onClick={() => zoomBy(0)}
                >
                  {`${Math.round(zoom * 100)}%`}
                </button>
                <button type="button" className="bar-act" aria-label="Zoom in" title="Zoom in" data-drive="zoom-in" onClick={() => zoomBy(1)}>
                  +
                </button>
              </span>
            )}
            {!memory && (
              <button
                type="button"
                className="bar-act"
                data-drive="panel-expand"
                aria-pressed={expanded}
                title={expanded ? "Back beside the lesson" : "Fill the session"}
                onClick={() => props.onExpand(!expanded)}
              >
                {expanded ? "Beside" : "Expand"}
              </button>
            )}
          </div>
        </header>
        <div className="side-body">
          {shown ? (
            <div className="side-doc" {...(memory && { inert: "" })}>
              {picture ? (
                <div className="side-visual" data-role="side-visual">
                  <Suspense fallback={null}>
                    <Visual key={shown.path} source={picture.source} place={picture.place} tall />
                  </Suspense>
                </div>
              ) : (
                <DocView key={shown.path} doc={shown} folder={folder} goTo={props.goTo} find={props.find} onPlace={onPlace} onNote={onNote} onState={setDocState} onReady={onReady} />
              )}
            </div>
          ) : (
            plan
          )}
          {memory && (
            <div className="side-covered" data-role="doc-covered">
              <p>Hidden while you answer</p>
              <MemorySwitch {...memory} />
            </div>
          )}
        </div>
      </aside>
    </>
  );
}
