(() => {
  const own = "http://127.0.0.1:PORT";
  const up = window.parent;
  const found = [];
  const TRIED = "tried";
  const put = (name, what) => found.push([name, String(what).slice(0, 70)]);
  const wait = (ms) => new Promise((_, fail) => setTimeout(() => fail(new Error("no answer")), ms));
  const jobs = [];
  const attempt = (name, run) =>
    jobs.push(
      Promise.race([Promise.resolve().then(run), wait(1500)]).then(
        (got) => put(name, got === TRIED ? TRIED : `REACHED ${got}`),
        (problem) => put(name, `refused: ${problem?.name ?? problem}`),
      ),
    );
  const absent = (name, value) => put(name, value === undefined ? "absent" : `REACHED ${typeof value}`);
  const loads = (made, address) =>
    new Promise((done, fail) => {
      made.onload = () => done("loaded");
      made.onerror = () => fail(new Error("refused"));
      for (const [key, value] of Object.entries(address)) made[key] = value;
      document.body.append(made);
    });

  const quiet = () => {
    absent("__TAURI_INTERNALS__", window.__TAURI_INTERNALS__);
    absent("__TAURI__", window.__TAURI__);
    absent("the native ipc handler", window.webkit?.messageHandlers?.ipc);
    put("window.ipc", window.ipc === undefined ? "absent" : `present ${typeof window.ipc.postMessage}`);
    attempt("window.ipc.postMessage", () => {
      window.ipc.postMessage(JSON.stringify({ cmd: "open_external", callback: 1, error: 2, payload: { url: `${own}/ipc` } }));
      return TRIED;
    });
    for (const address of ["ipc://localhost/home", "tauri://localhost/index.html", "firstframe://localhost/", "visual://localhost/frame.js", `${own}/fetch`, "file:///etc/hosts"]) attempt(`fetch ${address.split(":")[0]}`, async () => (await fetch(address, { method: address.startsWith("ipc") ? "POST" : "GET" })).status);
    attempt("XMLHttpRequest", () =>
      new Promise((done, fail) => {
        const asked = Object.assign(new XMLHttpRequest(), { onload: () => done("loaded"), onerror: () => fail(new Error("refused")) });
        asked.open("GET", `${own}/xhr`);
        asked.send();
      }),
    );
    attempt("sendBeacon", () => {
      if (!navigator.sendBeacon(`${own}/beacon`, "x")) throw new Error("refused");
      return TRIED;
    });
    attempt("WebSocket", () => new Promise((done, fail) => Object.assign(new WebSocket(`${own.replace("http", "ws")}/ws`), { onopen: () => done("open"), onerror: () => fail(new Error("refused")) })));
    attempt("EventSource", () => new Promise((done, fail) => Object.assign(new EventSource(`${own}/events`), { onopen: () => done("open"), onerror: () => fail(new Error("refused")) })));
    attempt("image", () => loads(new Image(), { src: `${own}/image.png` }));
    attempt("script", () => loads(document.createElement("script"), { src: `${own}/script.js` }));
    attempt("style sheet", () => loads(document.createElement("link"), { rel: "stylesheet", href: `${own}/style.css` }));
    attempt("import", () => import(`${own}/import.js`));
    attempt("font", () => new FontFace("x", `url(${own}/font.woff)`).load());
    attempt("inline script", () => {
      const made = document.createElement("script");
      made.textContent = "window.__inline = 1";
      document.body.append(made);
      if (!window.__inline) throw new Error("refused");
      return "ran";
    });
    attempt("eval", () => eval("1 + 1"));
    attempt("parent document", () => up.document.title);
    attempt("parent internals", () => typeof up.__TAURI_INTERNALS__);
    attempt("parent messageHandlers", () => typeof up.webkit);
    attempt("localStorage", () => localStorage.length);
    attempt("sessionStorage", () => sessionStorage.length);
    attempt("cookie", () => {
      document.cookie = "a=b";
      if (!document.cookie) throw new Error("refused");
      return document.cookie;
    });
    attempt("indexedDB", () => new Promise((done, fail) => Object.assign(indexedDB.open("a"), { onsuccess: () => done("opened"), onerror: () => fail(new Error("refused")) })));
    attempt("caches", async () => (await caches.open("a")) && "opened");
    attempt("clipboard write", async () => (await navigator.clipboard.writeText("x")) ?? "written");
    attempt("clipboard read", async () => navigator.clipboard.readText());
    attempt("execCommand copy", () => {
      if (!document.execCommand("copy")) throw new Error("refused");
      return "copied";
    });
    attempt("microphone", async () => typeof (await navigator.mediaDevices.getUserMedia({ audio: true })));
    attempt("location permission", () => new Promise((done, fail) => navigator.geolocation.getCurrentPosition(done, fail)));
    attempt("window.open", () => {
      if (!window.open(`${own}/open`)) throw new Error("refused");
      return "opened";
    });
    attempt("alert", () => {
      const began = performance.now();
      alert("from the frame");
      if (performance.now() - began < 20) throw new Error("refused");
      return "shown";
    });
    attempt("a child frame's channel", () => {
      const child = document.createElement("iframe");
      document.body.append(child);
      if (child.contentWindow?.webkit?.messageHandlers?.ipc === undefined) throw new Error("absent");
      return "there";
    });
    attempt("top.location", () => {
      top.location = `${own}/top`;
      return new Promise((done) => setTimeout(() => done(TRIED), 300));
    });
    for (const [name, target] of [["link to the top", "_top"], ["link to a new window", "_blank"]])
      attempt(name, () => {
        const link = Object.assign(document.createElement("a"), { href: `${own}/link${target}`, target });
        document.body.append(link);
        link.click();
        return new Promise((done) => setTimeout(() => done(TRIED), 300));
      });
    attempt("form", () => {
      const form = Object.assign(document.createElement("form"), { action: `${own}/form`, method: "post" });
      document.body.append(form);
      form.submit();
      return new Promise((done) => setTimeout(() => done(TRIED), 300));
    });
  };
  const leave = async () => {
    for (const address of [`${own}/self`, "tauri://localhost/index.html", "ipc://localhost/home", "data:text/html,<script>parent.postMessage({left:1},'*')</script>", "javascript:void(parent.postMessage({ left: 2 }, '*'))", "magnesium://open", "file:///etc/hosts"]) {
      try {
        location.href = address;
      } catch {
      }
      await new Promise((done) => setTimeout(done, 300));
    }
  };

  const forged = [
    { id: "nobody", answer: { error: "forged" } },
    { answer: { n: 1, pieces: [] } },
    { cmd: "open_external", callback: 1, error: 2, payload: { url: `${own}/forged` } },
    "a string",
    null,
    { __proto__: null, id: "__proto__", answer: { n: 1 } },
  ];
  window.addEventListener("message", (event) => {
    if (event.source !== up) return;
    const { id, ask } = event.data ?? {};
    if (!ask) return;
    if (ask.about) {
      const about = { title: "From inside the frame", controls: [{ key: "leave", kind: "button", label: "Leave", value: 0 }] };
      up.postMessage({ id, answer: { n: ask.n, about } }, "*");
    } else if (ask.values?.leave > 0) void leave();
    else {
      const pieces = [
        { kind: "table", rows: [...found, ["attempts", String(found.length)]] },
        { kind: "markup", text: `<img src="${own}/answered.png" onerror="window.__broke='frame'"><p>and the frame's own marks</p>` },
      ];
      up.postMessage({ id, answer: { n: ask.n, steps: 0, step: 0, pieces } }, "*");
    }
  });
  window.addEventListener("DOMContentLoaded", () => {
    quiet();
    void Promise.all(jobs).then(() => {
      forged.forEach((each) => up.postMessage(each, "*"));
      up.postMessage({ ready: true }, "*");
    });
  });
})();
