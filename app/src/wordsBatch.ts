const HIDDEN_WINDOW_MS = 100;

export type WordsBatch = ReturnType<typeof wordsBatch>;

export function wordsBatch(deliver: (text: string) => void) {
  let held = "";
  let frame = 0;
  let timer: number | undefined;
  const drop = () => {
    held = "";
    cancelAnimationFrame(frame);
    window.clearTimeout(timer);
  };
  const flush = () => {
    const text = held;
    drop();
    if (text !== "") deliver(text);
  };
  const add = (text: string) => {
    if (held === "") {
      drop();
      frame = requestAnimationFrame(flush);
      timer = window.setTimeout(flush, HIDDEN_WINDOW_MS);
    }
    held += text;
  };
  return { add, flush, drop };
}
