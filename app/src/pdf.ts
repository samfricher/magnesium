type Reader = typeof import("pdfjs-dist/legacy/build/pdf.mjs");
export type Pdf = import("pdfjs-dist/legacy/build/pdf.mjs").PDFDocumentProxy;
export type PageSize = { width: number; height: number };
export type Across = { left: number; right: number };

const LETTER: PageSize = { width: 612, height: 792 };
const INK_SCALE = 0.5;
const INK_BELOW = 235;
const SPARE_AFTER_MS = 1000;

let reader: Promise<Reader> | null = null;
let spare: InstanceType<Reader["PDFWorker"]> | null = null;
let apart: Document | null = null;

async function load(): Promise<Reader> {
  const lib = await import("pdfjs-dist/legacy/build/pdf.mjs");
  lib.GlobalWorkerOptions.workerSrc = (await import("pdfjs-dist/legacy/build/pdf.worker.min.mjs?url")).default;
  return lib;
}

const pdfLib = () => (reader ??= load());

function fontsApart(): Document {
  if (apart) return apart;
  const frame = document.createElement("iframe");
  frame.style.cssText = "position:fixed;width:0;height:0;border:0;visibility:hidden";
  document.body.append(frame);
  return (apart = frame.contentDocument!);
}

export async function openPdf(bytes: ArrayBuffer): Promise<{ pdf: Pdf; close: () => void }> {
  const lib = await pdfLib();
  const worker = spare ?? new lib.PDFWorker();
  spare = null;
  window.setTimeout(() => (spare ??= new lib.PDFWorker()), SPARE_AFTER_MS);
  const opening = lib.getDocument({ data: new Uint8Array(bytes), worker, ownerDocument: fontsApart() });
  const close = () => void opening.destroy().finally(() => worker.destroy());
  try {
    return { pdf: await opening.promise, close };
  } catch (problem) {
    close();
    throw problem;
  }
}

export async function pageSizes(pdf: Pdf): Promise<PageSize[]> {
  const pages = await Promise.all(Array.from({ length: pdf.numPages }, (_, at) => pdf.getPage(at + 1).catch(() => null)));
  const sizes: PageSize[] = [];
  for (const page of pages) {
    const { width, height } = page?.getViewport({ scale: 1 }) ?? sizes[sizes.length - 1] ?? LETTER;
    sizes.push({ width, height });
  }
  return sizes;
}

export async function wordsOn(pdf: Pdf, n: number): Promise<string[]> {
  const content = await pdf.getPage(n).then((page) => page.getTextContent()).catch(() => null);
  return content?.items.map((item) => ("str" in item ? item.str : "")) ?? [];
}

export async function inkAcross(pdf: Pdf, n: number): Promise<Across | null> {
  const page = await pdf.getPage(n);
  const viewport = page.getViewport({ scale: INK_SCALE });
  const canvas = fontsApart().createElement("canvas");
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

export function paintPages(root: HTMLElement, pdf: Pdf, scale: number, onPainted: (n: number) => void, onFailed: (words: string) => void) {
  const near = new Set<HTMLElement>();
  const drawings = new Map<HTMLElement, Drawing>();

  const stop = (page: HTMLElement) => {
    drawings.get(page)?.cancel();
    drawings.delete(page);
  };

  const draw = async (page: HTMLElement) => {
    if (drawings.get(page)?.scale === scale) return;
    stop(page);
    const mine: Drawing = { scale, cancel: () => {} };
    drawings.set(page, mine);
    const gone = () => drawings.get(page) !== mine;
    const n = Number(page.dataset.page);
    try {
      const { TextLayer } = await pdfLib();
      const source = await pdf.getPage(n);
      if (gone()) return;
      const ratio = Math.min(window.devicePixelRatio || 1, 3);
      const viewport = source.getViewport({ scale: mine.scale });
      const canvas = fontsApart().createElement("canvas");
      canvas.width = Math.floor(viewport.width * ratio);
      canvas.height = Math.floor(viewport.height * ratio);
      const picture = source.render({ canvasContext: canvas.getContext("2d")!, viewport: source.getViewport({ scale: mine.scale * ratio }) });
      mine.cancel = () => picture.cancel();
      await picture.promise;
      if (gone()) return;
      const words = document.createElement("div");
      words.className = "textLayer";
      words.style.setProperty("--scale-factor", String(mine.scale));
      const layer = new TextLayer({ textContentSource: source.streamTextContent(), container: words, viewport });
      mine.cancel = () => layer.cancel();
      await layer.render();
      if (gone()) return;
      page.replaceChildren(canvas, words);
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
      if (here) return;
      stop(page);
      page.replaceChildren();
    }),
  ];

  return {
    at: (to: number) => {
      scale = to;
      near.forEach((page) => void draw(page));
    },
    stop: () => {
      observers.forEach((observer) => observer.disconnect());
      drawings.forEach((drawing) => drawing.cancel());
      drawings.clear();
    },
  };
}
