type Reader = typeof import("pdfjs-dist/legacy/build/pdf.mjs");
export type Pdf = import("pdfjs-dist/legacy/build/pdf.mjs").PDFDocumentProxy;

let reader: Promise<Reader> | null = null;

async function load(): Promise<Reader> {
  const lib = await import("pdfjs-dist/legacy/build/pdf.mjs");
  lib.GlobalWorkerOptions.workerSrc = (await import("pdfjs-dist/legacy/build/pdf.worker.min.mjs?url")).default;
  return lib;
}

export const pdfLib = () => (reader ??= load());

export async function openPdf(bytes: ArrayBuffer): Promise<Pdf> {
  const lib = await pdfLib();
  return lib.getDocument({ data: new Uint8Array(bytes) }).promise;
}
