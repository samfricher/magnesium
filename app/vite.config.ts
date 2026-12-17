import { defineConfig, type Plugin } from "vite";
import react from "@vitejs/plugin-react";

const firstFrameHeld: Plugin = {
  name: "first-frame-held",
  apply: "build",
  transformIndexHtml: () => [
    { tag: "script", attrs: { type: "module", async: true, blocking: "render", src: "firstframe://localhost/held.js" }, injectTo: "head" },
  ],
};

export default defineConfig({
  plugins: [react(), firstFrameHeld],
  clearScreen: false,
  server: { port: 1430, strictPort: true, host: "127.0.0.1" },
  build: { target: "safari15", outDir: "dist", chunkSizeWarningLimit: 1500 },
});
