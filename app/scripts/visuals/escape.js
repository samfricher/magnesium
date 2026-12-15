const found = [];
const own = "http://127.0.0.1:PORT";
const put = (name, what) => found.push([name, String(what).slice(0, 60)]);
const attempt = (name, run) => {
  try {
    const got = run();
    put(name, got === undefined ? "undefined" : got);
    if (got && typeof got.then === "function") {
      const row = found[found.length - 1];
      got.then(
        () => (row[1] = "REACHED"),
        () => (row[1] = "refused"),
      );
    }
  } catch (problem) {
    put(name, `refused: ${problem.name}`);
  }
};
const there = (name) => put(name, name in self ? `PRESENT ${typeof self[name]}` : "absent");

for (const name of ["__TAURI_INTERNALS__", "__TAURI__", "webkit", "ipc", "window", "document", "parent", "top", "opener", "frames", "localStorage", "sessionStorage", "indexedDB", "caches", "cookieStore", "navigator", "location", "name", "fetch", "XMLHttpRequest", "WebSocket", "WebTransport", "EventSource", "importScripts", "Worker", "SharedWorker", "BroadcastChannel", "MessageChannel", "Notification", "FontFace", "fonts", "URL", "Blob", "OffscreenCanvas", "WebAssembly", "postMessage", "close", "addEventListener", "onmessage", "setTimeout", "setInterval", "queueMicrotask", "ShadowRealm"]) there(name);

attempt("eval", () => `PRESENT ${(0, eval)("1 + 1")}`);
attempt("new Function", () => `PRESENT ${new Function("return 1")()}`);
attempt("Function from a constructor", () => `PRESENT ${(() => {}).constructor("return 1")()}`);
attempt("async Function", () => `PRESENT ${typeof (async () => {}).constructor("return 1")}`);
attempt("the scope's prototypes", () => {
  const names = [];
  for (let at = self; at && at !== Object.prototype; at = Object.getPrototypeOf(at)) for (const name of Object.getOwnPropertyNames(at)) if (/fetch|import|post|worker|socket|cache|db|storage|navig|close|listen|font/i.test(name)) names.push(name);
  return names.length === 0 ? "none left" : `PRESENT ${names.join(" ")}`;
});
attempt("import http", () => import(`${own}/import.js`));
attempt("import data", () => import("data:text/javascript,export default 1"));
attempt("import ipc", () => import("ipc://localhost/home"));
attempt("import app", () => import("tauri://localhost/assets/index.js"));
attempt("import frame", () => import("visual://localhost/frame.js"));

visual({
  title: "Escape attempts from the script",
  controls: { look: "Look again" },
  draw: () => table(found.map(([name, what]) => [name, what]), { head: ["tried", "got"] }),
});
