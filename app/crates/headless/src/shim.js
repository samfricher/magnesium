(() => {
  const callbacks = [];
  const listening = new Map();
  const waiting = new Map();
  const events = new EventSource("/__headless/events");
  const opened = new Promise((done) => events.addEventListener("open", done));
  events.addEventListener("message", ({ data }) => {
    const said = JSON.parse(data);
    for (const [id, event] of [...listening]) if (event === said.event) callbacks[id]({ event, id, payload: said.payload });
    waiting.get(said.id)?.(said);
  });
  events.addEventListener("error", () => {
    events.close();
    for (const answer of waiting.values()) answer({ error: "the headless host closed" });
  });

  const invoke = async (cmd, args = {}) => {
    if (cmd === "plugin:event|listen") {
      listening.set(args.handler, args.event);
      return args.handler;
    }
    if (cmd === "plugin:event|unlisten") return null;
    await opened;
    const id = `${performance.timeOrigin}/${Math.random()}`;
    const given = args instanceof ArrayBuffer ? [...new Uint8Array(args)] : args;
    const { value, bytes, error } = await new Promise((done) => {
      waiting.set(id, done);
      const lost = () => done({ error: "the headless host closed" });
      fetch("/__headless/ask", { method: "POST", body: JSON.stringify({ id, cmd, args: given }) }).catch(lost);
    });
    waiting.delete(id);
    if (error !== undefined) throw error;
    return bytes === undefined ? value : Uint8Array.from(atob(bytes), (each) => each.charCodeAt(0)).buffer;
  };

  window.__TAURI_INTERNALS__ = {
    invoke,
    events,
    transformCallback: (callback) => callbacks.push(callback) - 1,
    metadata: { currentWindow: { label: "main" }, currentWebview: { label: "main" } },
  };
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener: (_event, id) => listening.delete(id) };
})();
