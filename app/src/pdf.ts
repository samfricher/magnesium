type Reader = typeof import("pdfjs-dist/legacy/build/pdf.mjs");
type PDFWorker = import("pdfjs-dist/legacy/build/pdf.mjs").PDFWorker;
export type Pdf = import("pdfjs-dist/legacy/build/pdf.mjs").PDFDocumentProxy;
export type PageSize = { width: number; height: number };
export type Across = { left: number; right: number };

const LETTER: PageSize = { width: 612, height: 792 };
const INK_SCALE = 0.5;
const INK_BELOW = 235;
const WORKER_IDLE_MS = 60_000;

let reader: Promise<Reader> | null = null;
let idle: PDFWorker | null = null;
let idleUntil = 0;
const workers = new WeakMap<Pdf, PDFWorker>();

async function load(): Promise<Reader> {
  const lib = await import("pdfjs-dist/legacy/build/pdf.mjs");
  lib.GlobalWorkerOptions.workerSrc = (await import("pdfjs-dist/legacy/build/pdf.worker.min.mjs?url")).default;
  return lib;
}

const pdfLib = () => (reader ??= load());

function setIdle(worker: PDFWorker | null) {
  window.clearTimeout(idleUntil);
  idle?.destroy();
  idle = worker;
  if (worker) idleUntil = window.setTimeout(() => setIdle(null), WORKER_IDLE_MS);
}

export async function openPdf(reading: Promise<ArrayBuffer>): Promise<Pdf> {
  const [lib, bytes] = await Promise.all([pdfLib(), reading]);
  const worker = idle ?? new lib.PDFWorker();
  idle = null;
  const pdf = await lib.getDocument({ data: new Uint8Array(bytes), worker }).promise.catch((problem) => {
    worker.destroy();
    throw problem;
  });
  workers.set(pdf, worker);
  return pdf;
}

export async function closePdf(pdf: Pdf): Promise<void> {
  await pdf.destroy();
  setIdle(workers.get(pdf)!);
}

export async function pageSizes(pdf: Pdf): Promise<PageSize[]> {
  const pages = await Promise.all(Array.from({ length: pdf.numPages }, (_, at) => pdf.getPage(at + 1).catch(() => null)));
  let last = LETTER;
  return pages.map((page) => {
    const { width, height } = page?.getViewport({ scale: 1 }) ?? last;
    return (last = { width, height });
  });
}

export async function wordsOn(pdf: Pdf, n: number): Promise<string[]> {
  const content = await pdf.getPage(n).then((page) => page.getTextContent()).catch(() => null);
  return content?.items.map((item) => ("str" in item ? item.str : "")) ?? [];
}

export async function inkAcross(pdf: Pdf, n: number): Promise<Across | null> {
  const page = await pdf.getPage(n);
  const viewport = page.getViewport({ scale: INK_SCALE });
  const canvas = document.createElement("canvas");
  const width = (canvas.width = Math.max(1, Math.ceil(viewport.width)));
  const height = (canvas.height = Math.max(1, Math.ceil(viewport.height)));
  const canvasContext = canvas.getContext("2d", { willReadFrequently: true })!;
  try {
    await page.render({ canvasContext, viewport }).promise;
    const { data } = canvasContext.getImageData(0, 0, width, height);
    const ink = (x: number) => {
      for (let at = x * 4; at < data.length; at += width * 4) if (Math.min(data[at], data[at + 1], data[at + 2]) < INK_BELOW) return true;
      return false;
    };
    let left = 0;
    while (left < width && !ink(left)) left++;
    if (left === width) return null;
    let right = width;
    while (!ink(right - 1)) right--;
    return { left: left / INK_SCALE, right: right / INK_SCALE };
  } finally {
    canvas.width = 0;
    canvas.height = 0;
  }
}

type Drawing = { scale: number; cancel: () => void };
type Painting = { scaleOf: (n: number) => number; measure: (n: number) => Promise<boolean>; onPainted: (n: number) => void; onFailed: (words: string) => void };

export function paintPages(root: HTMLElement, pdf: Pdf, { scaleOf, measure, onPainted, onFailed }: Painting) {
  const near = new Set<HTMLElement>();
  const drawings = new Map<HTMLElement, Drawing>();

  const stop = (page: HTMLElement) => {
    drawings.get(page)?.cancel();
    drawings.delete(page);
  };

  const fill = (page: HTMLElement, ...drawn: Node[]) => {
    page.querySelectorAll("canvas").forEach((canvas) => (canvas.width = canvas.height = 0));
    page.replaceChildren(...drawn);
  };

  const draw = async (page: HTMLElement): Promise<void> => {
    const n = Number(page.dataset.page);
    const scale = scaleOf(n);
    if (drawings.get(page)?.scale === scale) return;
    stop(page);
    const mine: Drawing = { scale, cancel: () => {} };
    drawings.set(page, mine);
    const gone = () => drawings.get(page) !== mine;
    try {
      const { TextLayer } = await pdfLib();
      const source = await pdf.getPage(n);
      if (gone()) return;
      const ratio = Math.min(window.devicePixelRatio || 1, 3);
      const viewport = source.getViewport({ scale });
      const canvas = document.createElement("canvas");
      canvas.width = Math.floor(viewport.width * ratio);
      canvas.height = Math.floor(viewport.height * ratio);
      const picture = source.render({ canvasContext: canvas.getContext("2d")!, viewport: source.getViewport({ scale: scale * ratio }) });
      mine.cancel = () => picture.cancel();
      const [resized] = await Promise.all([measure(n), picture.promise]);
      if (gone()) return;
      if (resized && scaleOf(n) !== scale) return draw(page);
      const words = document.createElement("div");
      words.className = "textLayer";
      words.style.setProperty("--scale-factor", String(scale));
      const layer = new TextLayer({ textContentSource: source.streamTextContent(), container: words, viewport });
      mine.cancel = () => layer.cancel();
      await layer.render();
      if (gone()) return;
      fill(page, canvas, words);
      onPainted(n);
    } catch (error) {
      if (!gone()) drawings.delete(page);
      if (!/cancel/i.test(String(error))) onFailed(`A page could not be drawn: ${error}`);
    }
  };

  const watch = (rootMargin: string, seen: (page: HTMLElement, here: boolean) => void) => {
    const observer = new IntersectionObserver((entries) => entries.forEach((entry) => seen(entry.target as HTMLElement, entry.isIntersecting)), { root, rootMargin });
    Array.from(root.children).forEach((page) => observer.observe(page));
    return observer;
  };
  const observers = [
    watch("100% 0px", (page, here) => {
      if (!here) return void near.delete(page);
      near.add(page);
      void draw(page);
    }),
    watch("400% 0px", (page, here) => {
      if (here || !drawings.has(page)) return;
      stop(page);
      fill(page);
      void pdf.getPage(Number(page.dataset.page)).then((source) => source.cleanup()).catch(() => {});
    }),
  ];

  return {
    again: () => near.forEach((page) => void draw(page)),
    stop: () => {
      observers.forEach((observer) => observer.disconnect());
      drawings.forEach((drawing) => drawing.cancel());
      drawings.clear();
    },
  };
}
