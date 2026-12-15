import assert from "node:assert/strict";
import { registerHooks } from "node:module";

registerHooks({
  resolve(name, context, next) {
    try {
      return next(name, context);
    } catch (error) {
      if (name.startsWith(".") && !name.endsWith(".ts")) return next(`${name}.ts`, context);
      throw error;
    }
  },
});
const { docCommandsOff } = await import("../src/docs.ts");

const ALL_ZOOMS = ["zoom-fit-document", "zoom-in-document", "zoom-out-document"];
const doc = (path) => ({ path, page: 1, zoom: "fit", scroll: 0 });
const docs = (more = {}) => ({ open: [doc("slides/w4.pdf")], shown: "slides/w4.pdf", expanded: false, lessonFront: false, ...more });
const lesson = (more = {}) => ({ session: true, panel: true, covered: false, ...more });
const off = (held, at) => docCommandsOff(held, at).sort();

assert.deepEqual(off(docs(), lesson()), [], "a PDF beside the lesson takes every command");
assert.deepEqual(off(docs({ open: [doc("notes.md")], shown: "notes.md" }), lesson()), ALL_ZOOMS, "only a PDF zooms");
assert.deepEqual(off(docs(), lesson({ covered: true })), ["expand-panel", "flip-panel", "share-document", ...ALL_ZOOMS], "a check that covers the document leaves only closing it");
assert.deepEqual(
  off(docs({ expanded: true, lessonFront: true }), lesson({ covered: true })),
  ["close-document", "expand-panel", "share-document", ...ALL_ZOOMS],
  "with the document behind the lesson, switching to it still brings the panel up, covered",
);
assert.deepEqual(off(docs(), lesson({ panel: false })), ["close-document", "share-document", ...ALL_ZOOMS]);
assert.deepEqual(off(docs({ open: [], shown: null }), lesson()), ["close-document", "flip-panel", "share-document", ...ALL_ZOOMS]);
const page = { session: false, panel: false, covered: false };
assert.deepEqual(off(docs(), page), [], "a document open on a space's page is in front without the lesson's panel");
assert.deepEqual(off(null, page), ["close-document", "expand-panel", "flip-panel", "share-document", ...ALL_ZOOMS]);

console.log("document commands: every case passed");
