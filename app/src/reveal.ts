const GIVE_UP_MS = 1500;
const QUIET_FRAMES = 2;
const KEY_FRAMES = 30;

function frontDrawn(): boolean {
  if (document.querySelector(".session.in-front")) return document.querySelector(".session.in-front .now:not(.loading)") !== null;
  return document.querySelector('[data-page="workspace"]:not([data-read])') === null;
}

function onChange(seen: () => void): MutationObserver {
  const watch = new MutationObserver(seen);
  watch.observe(document.body, { subtree: true, childList: true, attributes: true, characterData: true });
  return watch;
}

const giveUp = (finish: () => void) => window.setTimeout(finish, Math.max(0, GIVE_UP_MS - performance.now()));

export function whenBuilt(): Promise<void> {
  return new Promise((done) => {
    if (frontDrawn()) return done();
    const finish = () => {
      watch.disconnect();
      done();
    };
    const watch = onChange(() => frontDrawn() && finish());
    giveUp(finish);
  });
}

export function whenDrawn(): Promise<void> {
  return new Promise((done) => {
    const over = new AbortController();
    let changed = 0;
    let frame = 0;
    const note = () => (changed = frame);
    const watch = onChange(note);
    document.addEventListener("focusin", note, { capture: true, signal: over.signal });
    window.addEventListener("focus", note, { signal: over.signal });
    const finish = () => {
      over.abort();
      watch.disconnect();
      done();
    };
    const tick = () => {
      if (over.signal.aborted) return;
      frame += 1;
      const still = frontDrawn() && (document.hasFocus() || frame > KEY_FRAMES) && frame - changed > QUIET_FRAMES;
      requestAnimationFrame(still ? finish : tick);
    };
    giveUp(finish);
    requestAnimationFrame(tick);
  });
}
