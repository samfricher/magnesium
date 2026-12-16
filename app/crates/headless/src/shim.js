(() => {
  if (window.top !== window || window.__TAURI_INTERNALS__) return;
  window.__MG_VISUAL_FRAME__ = "__FRAME__";
  const socket = new WebSocket(`ws://${location.host}/__ipc`);
  socket.binaryType = "arraybuffer";
  const opened = new Promise((done, fail) => {
    socket.addEventListener("open", () => done(), { once: true });
    socket.addEventListener("error", () => fail("the headless host could not be reached"), { once: true });
  });
  const waiting = new Map();
  const callbacks = new Map();
  const listeners = new Map();
  let asked = 0;
  let heard = 0;
  let made = 0;

  const runCallback = (id, data) => {
    const callback = callbacks.get(id);
    if (callback) callback(data);
  };

  socket.addEventListener("message", (message) => {
    if (typeof message.data === "string") {
      const said = JSON.parse(message.data);
      if (typeof said.event === "string") {
        for (const [eventId, listener] of Array.from(listeners)) {
          if (listener.event === said.event) runCallback(listener.handler, { event: said.event, id: eventId, payload: said.payload });
        }
        return;
      }
      const one = waiting.get(said.id);
      if (!one) return;
      waiting.delete(said.id);
      if (said.ok) one.done(said.value);
      else one.fail(said.error);
      return;
    }
    const id = new DataView(message.data).getUint32(0);
    const one = waiting.get(id);
    if (!one) return;
    waiting.delete(id);
    one.done(message.data.slice(4));
  });
  socket.addEventListener("close", () => {
    for (const one of waiting.values()) one.fail("the headless host closed");
    waiting.clear();
  });

  const local = (cmd, args) => {
    if (cmd === "plugin:event|listen") {
      heard += 1;
      listeners.set(heard, { event: args.event, handler: args.handler });
      return Promise.resolve(heard);
    }
    if (cmd === "plugin:event|unlisten") {
      listeners.delete(args.eventId);
      return Promise.resolve(null);
    }
    if (cmd === "plugin:event|emit" || cmd === "plugin:event|emit_to") {
      for (const [eventId, listener] of Array.from(listeners)) {
        if (listener.event === args.event) runCallback(listener.handler, { event: args.event, id: eventId, payload: args.payload });
      }
      return Promise.resolve(null);
    }
    return null;
  };

  const invoke = (cmd, args = {}, _options) => {
    if (cmd.startsWith("plugin:event|")) return local(cmd, args ?? {});
    asked += 1;
    const id = asked;
    return opened.then(
      () =>
        new Promise((done, fail) => {
          waiting.set(id, { done, fail });
          socket.send(JSON.stringify({ id, cmd, args: args ?? {} }));
        }),
    );
  };

  window.__TAURI_INTERNALS__ = {
    invoke,
    transformCallback: (callback, once = false) => {
      made += 1;
      const id = made;
      callbacks.set(id, (data) => {
        if (once) callbacks.delete(id);
        return callback && callback(data);
      });
      return id;
    },
    unregisterCallback: (id) => callbacks.delete(id),
    runCallback,
    callbacks,
    convertFileSrc: (path, protocol = "asset") => `${protocol}://localhost/${encodeURIComponent(path)}`,
    metadata: {
      currentWindow: { label: "main" },
      currentWebview: { windowLabel: "main", label: "main" },
    },
    plugins: {},
  };
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = {
    unregisterListener: (_event, id) => listeners.delete(id),
  };
  window.isTauri = true;
})();
