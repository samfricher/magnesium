(() => {
  const say = (words) => window.parent.postMessage(words, "*");
  const workers = new Map();

  window.addEventListener("message", ({ source, data }) => {
    if (source !== window.parent) return;
    const { id, code, ask } = data;
    if (ask) return workers.get(id)?.postMessage(ask);
    workers.get(id)?.terminate();
    workers.delete(id);
    if (!code) return;
    const address = URL.createObjectURL(new Blob([code], { type: "text/javascript" }));
    const worker = new Worker(address);
    workers.set(id, worker);
    worker.onmessage = (event) => say({ id, said: event.data });
    worker.onerror = (event) => {
      event.preventDefault();
      say({ id, said: { error: event.message } });
    };
    setTimeout(() => URL.revokeObjectURL(address), 10000);
  });
  say({ ready: true });
})();
