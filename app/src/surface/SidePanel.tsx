import { useEffect, useRef, useState, type ReactNode } from "react";

import { api } from "../bridge";
import { docsOf, docTitle, PANEL_MIN, stepZoom, withPlace, type Docs, type OpenDoc } from "../docs";
import { sourceRef } from "../sources";
import { onPanelWidth } from "../space";
import { materialKind, materialTitle } from "../words";
import { DocView, type DocState } from "./DocView";
import { Layer, type Row } from "./Layer";
import { MemorySwitch, type MemoryControl } from "./MemorySwitch";
import type { DocsBeside } from "./useDocsBeside";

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
  const [found, setFound] = useState<Openable[]>([]);
  const [placeholder, setPlaceholder] = useState("Reading the space…");
  useEffect(() => {
    const read = (all: Openable[]) => {
      setFound(all);
      setPlaceholder(all.length === 0 ? "Nothing to open in this space yet" : "A paper or a note");
    };
    openableIn(folder).then(read, () => setPlaceholder("This space could not be read"));
  }, []);
  const rows = found.map(({ path, title, kind }): Row => {
    const hint = docs.open.some((doc) => doc.path === path) ? "open" : kind;
    return { id: path, thing: true, label: title, text: `${title} ${kind}`, hint, drive: `open-${title}`, run: () => onOpen(path) };
  });
  return <Layer name="Open a document" placeholder={placeholder} rows={rows} onClose={onClose} />;
}

function Grip({ width }: { width: number }) {
  const from = useRef<number | null>(null);
  const onDown = (event: React.PointerEvent) => {
    if (event.button !== 0) return;
    event.preventDefault();
    event.currentTarget.setPointerCapture(event.pointerId);
    from.current = event.clientX + width;
    document.documentElement.dataset.dragging = "panel";
  };
  const onUp = () => {
    from.current = null;
    delete document.documentElement.dataset.dragging;
  };
  const onKeyDown = (event: React.KeyboardEvent) => {
    if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") return;
    event.preventDefault();
    onPanelWidth(width + (event.key === "ArrowLeft" ? 24 : -24));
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
      onPointerMove={(event) => from.current !== null && onPanelWidth(from.current - event.clientX)}
      onPointerUp={onUp}
      onPointerCancel={onUp}
      onKeyDown={onKeyDown}
      onDoubleClick={() => onPanelWidth(USUAL_WIDTH)}
    />
  );
}

type Props = {
  plan?: ReactNode;
  beside: DocsBeside;
  folder: string;
  width: number;
  onNote: (note: string) => void;
  hidden?: MemoryControl | null;
  id?: string;
};

export function SidePanel({ plan, beside, folder, width, onNote, hidden, id }: Props) {
  const { docs, filling, set, view } = beside;
  const shown = docs.open.find((doc) => doc.path === docs.shown) ?? (plan ? undefined : docs.open[0]);
  const covering = shown ? hidden : null;
  const expanded = docs.expanded && (docs.lessonFront || !covering);
  const [{ zoom, refused }, setDocState] = useState<DocState>({ zoom: null, refused: false });
  const box = useRef<HTMLElement>(null);
  const wanted = useRef(false);

  const onPlace = (path: string) => (change: Partial<OpenDoc>) => set(withPlace(docsOf(beside.docsKey), path, change));
  const zoomBy = (by: 1 | -1 | 0) => shown && zoom !== null && onPlace(shown.path)({ zoom: by === 0 ? "fit" : stepZoom(zoom, by) });
  const focus = () => {
    const pages = box.current?.querySelector<HTMLElement>(".doc-scroll");
    wanted.current = !pages;
    pages?.focus({ preventScroll: true });
  };
  const onReady = () => {
    if (wanted.current && (document.activeElement === document.body || box.current?.contains(document.activeElement))) focus();
    wanted.current = false;
  };
  useEffect(() => void (view.current = shown ? { zoom: zoomBy, focus } : null));

  const open = (path: string) => {
    beside.pick(false);
    beside.open({ path, page: null, find: null });
    window.setTimeout(focus, 120);
  };
  const share = (event: React.MouseEvent, path: string) => {
    const { x, y, width, height } = event.currentTarget.getBoundingClientRect();
    api.shareFile(path, folder, { x, y, width, height }).catch((problem: unknown) => onNote(String(problem)));
  };

  return (
    <>
      {beside.picking && <Picker folder={folder} docs={docs} onOpen={open} onClose={() => beside.pick(false)} />}
      <aside ref={box} className={`panel side${expanded ? " expanded" : ""}`} id={id} aria-label="Beside the lesson" data-role="side-panel" style={expanded ? undefined : { width: `${width}px` }}>
        {!expanded && <Grip width={width} />}
        <header className="side-head">
          <div className="side-switch" role="tablist" aria-label="Open in this session">
            {plan && (
              <button type="button" role="tab" aria-selected={!shown} className={`side-tab${shown ? "" : " here"}`} data-drive="side-plan" onClick={() => set({ shown: null })}>
                Plan
              </button>
            )}
            {docs.open.map(({ path }) => {
              const here = path === shown?.path;
              const title = docTitle(path);
              return (
                <span key={path} className={`side-tab doc${here ? " here" : ""}`}>
                  <button type="button" role="tab" aria-selected={here} className="side-tab-name" title={title} data-drive={`doc-${title}`} onClick={() => set({ shown: path })}>
                    {title}
                  </button>
                  <button type="button" className="side-close" aria-label={`Close ${title}`} title="Close" data-drive={`close-doc-${title}`} onClick={() => beside.close(path)}>
                    ×
                  </button>
                </span>
              );
            })}
            <button type="button" className="side-open" aria-label="Open a document beside the lesson" title="Open a document" data-drive="open-document" onClick={() => beside.pick(true)}>
              Open…
            </button>
          </div>
          {!covering && (
            <div className="side-tools">
              {shown && !refused && (
                <button type="button" className="bar-act" title="Share the document: AirDrop, Mail and the rest" data-drive="share-document" onClick={(event) => share(event, shown.path)}>
                  Share…
                </button>
              )}
              {shown && zoom !== null && (
                <span className="side-zoom" role="group" aria-label="Zoom">
                  <button type="button" className="bar-act" aria-label="Zoom out" title="Zoom out" data-drive="zoom-out" onClick={() => zoomBy(-1)}>
                    −
                  </button>
                  <button type="button" className="bar-act zoom-now" title="As wide as the panel" aria-label="Fit to the panel" data-drive="zoom-fit" onClick={() => zoomBy(0)}>
                    {`${Math.round(zoom * 100)}%`}
                  </button>
                  <button type="button" className="bar-act" aria-label="Zoom in" title="Zoom in" data-drive="zoom-in" onClick={() => zoomBy(1)}>
                    +
                  </button>
                </span>
              )}
              <button type="button" className="bar-act" data-drive="panel-expand" aria-pressed={filling} title={filling ? "Back beside the lesson" : "Fill the session"} onClick={() => beside.command("expand-panel")}>
                {filling ? "Beside" : "Expand"}
              </button>
            </div>
          )}
        </header>
        <div className="side-body">
          {shown ? (
            <div className="side-doc" {...(covering && { inert: "" })}>
              <DocView key={shown.path} doc={shown} folder={folder} goTo={docs.went} find={beside.find} onPlace={onPlace(shown.path)} onNote={onNote} onState={setDocState} onReady={onReady} />
            </div>
          ) : (
            plan
          )}
          {covering && (
            <div className="side-covered" data-role="doc-covered">
              <p>Hidden while you answer</p>
              <MemorySwitch {...covering} />
            </div>
          )}
        </div>
      </aside>
    </>
  );
}
