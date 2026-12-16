import { registerHooks } from "node:module";

const swap = new URL("./headless-window.mjs", import.meta.url).href;

registerHooks({
  resolve(specifier, context, next) {
    const found = next(specifier, context);
    if (found.url.endsWith("/scripts/window.mjs") && context.parentURL !== swap) return { ...found, url: swap };
    return found;
  },
});
