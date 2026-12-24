import { useEffect, useLayoutEffect, useRef, useState } from "react";

import { citedIn } from "../cite";
import type { OpenDoc } from "../docs";
import { pageSizes, paintPages, widen, wordsOn, type Across, type PageSize, type Pdf } from "../pdf";
import { useTimer } from "../timer";
import { CITED_FROM_TOP, citedRange, shownOnce } from "./cited";
import type { Cited } from "./DocView";

const CSS_PER_POINT = 96 / 72;
const PAD = 16;
const INK_MARGIN = 10;
const NARROWEST_INK = 40;
const SETTLE_MS = 180;
const SAVE_MS = 300;

const between = (least: number, value: number, most: number) => Math.min(most, Math.max(least, value));

function useMeasured(pdf: Pdf): { sizes: PageSize[]; across: Across | null } | null {
  const [measured, setMeasured] = useState<ReturnType<typeof useMeasured>>(null);
  useEffect(() => {
    let left = false;
    const stopped = () => left;
    void (async () => {
      const sizes = await pageSizes(pdf);
      const widest = Math.max(...sizes.map((size) => size.width));
      const show = (ink: Across) => {
        const across = ink.right - ink.left > NARROWEST_INK ? { left: Math.max(0, ink.left - INK_MARGIN), right: Math.min(widest, ink.right + INK_MARGIN) } : null;
        if (!stopped()) setMeasured({ sizes, across });
      };
      const first = await widen({ left: Infinity, right: -Infinity }, pdf, 1, 3, stopped);
      show(first);
      const all = await widen(first, pdf, 4, pdf.numPages, stopped);
      if (all.left < first.left - 0.5 || all.right > first.right + 0.5) show(all);
    })();
    return () => void (left = true);
  }, [pdf]);
  return measured;
}

async function pageCiting(pdf: Pdf, first: number, text: string): Promise<number | null> {
  let best = { page: null as number | null, words: 0 };
  for (const page of [first, first + 1, first - 1]) {
    if (page < 1 || page > pdf.numPages) continue;
    const found = citedIn(await wordsOn(pdf, page), text);
    if (found?.whole) return page;
    if (found && found.words > best.words) best = { page, words: found.words };
  }
  return best.page;
}

function linesOf(range: Range): { left: number; top: number; right: number; bottom: number }[] {
  const lines: ReturnType<typeof linesOf> = [];
  for (const { left, top, right, bottom, width, height } of range.getClientRects()) {
    if (width < 0.5 || height < 0.5) continue;
    const same = lines.find((line) => Math.abs((line.top + line.bottom) / 2 - (top + bottom) / 2) < Math.min(line.bottom - line.top, height) / 2);
    if (!same) lines.push({ left, top, right, bottom });
    else Object.assign(same, { left: Math.min(same.left, left), top: Math.min(same.top, top), right: Math.max(same.right, right), bottom: Math.max(same.bottom, bottom) });
  }
  return lines;
}

type Props = {
  pdf: Pdf;
  doc: OpenDoc;
  goTo: number;
  find: Cited | null;
  onPlace: (change: Partial<OpenDoc>) => void;
  onNote: (note: string) => void;
  onZoom: (zoom: number) => void;
};

export function PdfDoc({ pdf, doc, goTo, find, onPlace, onNote, onZoom }: Props) {
  const box = useRef<HTMLDivElement>(null);
  const [room, setRoom] = useState(0);
  const [cited, setCited] = useState<{ page: number; find: Cited } | null>(null);
  const { sizes, across } = useMeasured(pdf) ?? { sizes: null, across: null };
  const saveSoon = useTimer();
  const real = (page: number) => between(1, page, pdf.numPages);
  const place = useRef({ page: real(doc.page), within: doc.scroll });

  const fitting = doc.zoom === "fit" && across !== null;
  const lead = fitting ? 0 : PAD;
  const fitted = across ? across.right - across.left : Math.max(0, ...(sizes ?? []).map((size) => size.width));
  const zoom = doc.zoom !== "fit" ? doc.zoom : fitted > 0 && room > 0 ? between(0.2, (room - 2 * PAD) / (fitted * CSS_PER_POINT), 4) : 1;
  const scale = zoom * CSS_PER_POINT;
  const pageAt = (n: number) => box.current!.children[n - 1] as HTMLElement | undefined;

  const goToPlace = (page: number, within: number) => {
    const root = box.current!;
    const holder = pageAt(page);
    if (!holder) return;
    root.scrollTop = holder.offsetTop + within * holder.offsetHeight - lead;
    place.current = { page, within };
    if (!across || fitting) return;
    const beside = root.clientWidth - 2 * PAD - fitted * scale;
    root.scrollLeft = Math.max(0, across.left * scale - PAD - Math.max(0, beside / 2));
  };

  const shade = (n: number) => {
    const layer = pageAt(n)?.querySelector(".textLayer");
    if (!layer || cited?.page !== n) return;
    const lines = linesOf(citedRange(layer, cited.find.text) ?? new Range());
    const frame = layer.getBoundingClientRect();
    if (lines.length === 0 || frame.width === 0) return;
    const down = (y: number) => (y - frame.top) / frame.height;
    layer.prepend(
      ...lines.map((line) => {
        const mark = document.createElement("div");
        mark.className = "doc-cited";
        mark.style.cssText = `left:${((line.left - frame.left) / frame.width) * 100}%;top:${down(line.top) * 100}%;width:${((line.right - line.left) / frame.width) * 100}%;height:${((line.bottom - line.top) / frame.height) * 100}%`;
        return mark;
      }),
    );
    if (shownOnce.has(cited.find)) return;
    shownOnce.add(cited.find);
    goToPlace(n, Math.max(0, Math.min(...lines.map((line) => down(line.top))) - CITED_FROM_TOP));
  };
  const onPainted = useRef(shade);
  onPainted.current = shade;

  useLayoutEffect(() => {
    const root = box.current!;
    const measure = () => root.clientWidth > 0 && setRoom(root.clientWidth);
    const watch = new ResizeObserver(measure);
    watch.observe(root);
    measure();
    return () => watch.disconnect();
  }, []);

  useEffect(() => onZoom(zoom), [zoom, onZoom]);

  const painter = useRef<ReturnType<typeof paintPages> | null>(null);
  useEffect(() => {
    if (!sizes) return;
    const painting = (painter.current = paintPages(box.current!, pdf, scale, (n) => onPainted.current(n), onNote));
    return painting.stop;
  }, [sizes]);
  useEffect(() => {
    const timer = window.setTimeout(() => painter.current?.at(scale), SETTLE_MS);
    return () => window.clearTimeout(timer);
  }, [scale]);

  useLayoutEffect(() => {
    if (sizes) goToPlace(place.current.page, place.current.within);
  }, [sizes, scale, room]);

  const wentTo = useRef(goTo);
  useEffect(() => {
    if (goTo === wentTo.current || !sizes) return;
    wentTo.current = goTo;
    goToPlace(real(doc.page), 0);
  }, [goTo, sizes]);

  useEffect(() => {
    if (!find) return setCited(null);
    let left = false;
    void pageCiting(pdf, real(doc.page), find.text).then((page) => left || setCited(page === null ? null : { page, find }));
    return () => void (left = true);
  }, [find, pdf]);

  useEffect(() => {
    box.current!.querySelectorAll(".doc-cited").forEach((mark) => mark.remove());
    if (!cited || !sizes) return;
    if (!shownOnce.has(cited.find) && place.current.page !== cited.page) goToPlace(cited.page, 0);
    shade(cited.page);
  }, [cited, sizes]);

  const onScroll = () => {
    const root = box.current!;
    if (root.clientWidth === 0) return;
    const top = root.scrollTop + lead;
    const above = (Array.from(root.children) as HTMLElement[]).filter((page) => page.offsetTop <= top + 1);
    const page = Math.max(1, above.length);
    const holder = pageAt(page);
    const within = holder ? between(0, (top - holder.offsetTop) / Math.max(1, holder.offsetHeight), 1) : 0;
    const turned = page !== place.current.page;
    place.current = { page, within };
    saveSoon(() => onPlace({ page, scroll: within }), turned ? 0 : SAVE_MS);
  };

  const onKeyDown = (event: React.KeyboardEvent) => {
    if (event.metaKey || event.altKey || event.ctrlKey || event.shiftKey) return;
    if (event.key !== "ArrowRight" && event.key !== "ArrowLeft") return;
    event.preventDefault();
    const { page, within } = place.current;
    goToPlace(event.key === "ArrowRight" ? real(page + 1) : within > 0.02 ? page : real(page - 1), 0);
  };

  return (
    <div className={`doc-scroll doc-pdf${fitting ? " fitted" : ""}`} ref={box} tabIndex={0} onScroll={onScroll} onKeyDown={onKeyDown} data-role="doc-pages" data-drive="doc-pages" aria-label="Pages">
      {sizes?.map((size, at) => (
        <div
          key={at}
          className="doc-page"
          data-page={at + 1}
          style={{
            width: `${Math.floor(size.width * scale)}px`,
            height: `${Math.floor(size.height * scale)}px`,
            ...(fitting && { marginLeft: `${PAD - across.left * scale}px`, marginRight: 0 }),
          }}
          aria-label={`Page ${at + 1}`}
        />
      ))}
    </div>
  );
}
