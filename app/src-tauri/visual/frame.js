(() => {
  const up = window.parent;
  const running = new Map();
  const say = (words) => up.postMessage(words, "*");
  const SAID_AT_MOST = 300;
  const failed = (error) => ({ error: typeof error === "string" ? error.slice(0, SAID_AT_MOST) : "the block did not run" });
  const answerOf = (given) => (given !== null && typeof given === "object" && "error" in given ? { n: given.n, ...failed(given.error) } : given);

  const stop = (id) => {
    running.get(id)?.terminate();
    running.delete(id);
  };
  const start = (id, source) => {
    stop(id);
    const address = URL.createObjectURL(new Blob([source], { type: "text/javascript" }));
    try {
      const worker = new Worker(address);
      worker.onmessage = (event) => running.get(id) === worker && say({ id, answer: answerOf(event.data) });
      worker.onerror = (event) => {
        event.preventDefault();
        if (running.get(id) === worker) say({ id, answer: failed(event.message) });
      };
      running.set(id, worker);
    } catch (problem) {
      say({ id, answer: failed(String(problem)) });
    }
    setTimeout(() => URL.revokeObjectURL(address), 10000);
  };

  window.addEventListener("message", (event) => {
    if (event.source !== up || up === window) return;
    const { id, source, ask, stop: ended } = event.data ?? {};
    if (typeof source === "string") start(id, source);
    if (ask) running.get(id)?.postMessage(ask);
    if (ended) stop(id);
  });
  say({ ready: true });
})();
