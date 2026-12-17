if (typeof OffscreenCanvas !== "undefined" && typeof Worker !== "undefined") {
  try {
    const worker = new Worker("/warm-drawing.js");
    const stop = () => worker.terminate();
    worker.onmessage = stop;
    worker.onerror = stop;
    setTimeout(stop, 3000);
  } catch (error) {
    void error;
  }
}
