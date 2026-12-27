const files = import.meta.glob<string>("../../node_modules/mathlive/fonts/*.woff2", { query: "?url&no-inline", import: "default", eager: true });
const KINDS: Record<string, FontFaceDescriptors> = {
  Regular: {},
  Bold: { weight: "700" },
  Italic: { style: "italic" },
  BoldItalic: { weight: "700", style: "italic" },
};
const WAIT_AT_MOST_MS = 1000;

async function faceOf([path, url]: [string, string]): Promise<FontFace> {
  const [family, kind] = path.slice(path.lastIndexOf("/") + 1, -".woff2".length).split("-");
  return new FontFace(family, await (await fetch(url)).arrayBuffer(), KINDS[kind]).load();
}

async function addTogether(): Promise<void> {
  const faces = Object.entries(files).map(faceOf);
  await Promise.race([Promise.allSettled(faces), new Promise((done) => setTimeout(done, WAIT_AT_MOST_MS))]);
  for (const face of faces) face.then((ready) => document.fonts.add(ready), () => {});
}

let added: Promise<void> | null = null;

export const addMathsFonts = (): Promise<void> => (added ??= addTogether());
