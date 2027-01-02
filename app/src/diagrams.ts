import { useSyncExternalStore } from "react";

import { onChange, state } from "./state";

const system = window.matchMedia("(prefers-color-scheme: dark)");
const isDark = () => (state.prefs.scheme === "system" ? system.matches : state.prefs.scheme === "dark");

const listen = (changed: () => void) => {
  const quiet = onChange(changed);
  system.addEventListener("change", changed);
  return () => {
    quiet();
    system.removeEventListener("change", changed);
  };
};
export const useDark = () => useSyncExternalStore(listen, isDark);

function inkOf(name: string): string {
  const probe = document.body.appendChild(document.createElement("span"));
  probe.style.color = `var(${name})`;
  const colour = getComputedStyle(probe).color;
  probe.remove();
  const scale = colour.startsWith("color(") ? 255 : 1;
  const parts = (colour.match(/[\d.]+/g) ?? []).slice(0, 3).map((part) => Math.round(Math.min(255, Number(part) * scale)));
  return `#${parts.map((part) => part.toString(16).padStart(2, "0")).join("")}`;
}

let drawings = 0;

async function drawn(source: string, room: number): Promise<string> {
  const { default: mermaid } = await import("mermaid");
  const draw = async (text: string) => {
    const id = `mg-diagram-${++drawings}`;
    try {
      const { svg } = await mermaid.render(id, text);
      return { svg, wide: Number(/viewBox="[\d.-]+ [\d.-]+ ([\d.]+)/.exec(svg)?.[1] ?? 0) };
    } finally {
      document.getElementById(`d${id}`)?.remove();
    }
  };
  const [text, ground] = [inkOf("--text"), inkOf("--ground")];
  mermaid.initialize({
    startOnLoad: false,
    securityLevel: "strict",
    theme: "base",
    fontFamily: '-apple-system, BlinkMacSystemFont, "SF Pro Text", sans-serif',
    flowchart: { useMaxWidth: false },
    sequence: { useMaxWidth: false },
    themeVariables: {
      darkMode: isDark(),
      background: "transparent",
      fontSize: "15px",
      primaryColor: inkOf("--raised"),
      primaryTextColor: text,
      primaryBorderColor: inkOf("--faint"),
      lineColor: inkOf("--quiet"),
      secondaryColor: inkOf("--tint"),
      tertiaryColor: ground,
      textColor: text,
      edgeLabelBackground: ground,
    },
  });
  const across = await draw(source);
  const flow = /^(\s*(?:graph|flowchart)\s+)LR\b/i;
  const down = across.wide > room * 1.4 && flow.test(source) ? await draw(source.replace(flow, "$1TB")).catch(() => null) : null;
  return down && down.wide < across.wide ? down.svg : across.svg;
}

const kept = new Map<string, Promise<string | null>>();
let roomSeen = 640;

export function drawDiagrams(root: HTMLElement, unfinished = false): void {
  const dark = isDark();
  const last = unfinished && Array.from(root.querySelectorAll("pre")).at(-1);
  if (root.clientWidth > 0) roomSeen = root.clientWidth - 32;
  root.querySelectorAll<HTMLElement>("pre:has(> code.language-mermaid), .diagram").forEach((was) => {
    if (was === last || was.dataset.dark === String(dark)) return;
    const source = was.dataset.source ?? was.textContent;
    const key = `${dark}:${source}`;
    const drawing = kept.get(key) ?? drawn(source, roomSeen).catch(() => null);
    kept.set(key, drawing);
    void drawing.then((svg) => {
      if (svg === null) return was.classList.add("undrawn");
      const holder = document.createElement("div");
      holder.className = "diagram";
      holder.dataset.source = source;
      holder.dataset.dark = String(dark);
      holder.innerHTML = svg;
      const picture = holder.querySelector("svg");
      if (picture) picture.style.minWidth = `${Math.round(parseFloat(picture.getAttribute("width") ?? "0") * 0.8)}px`;
      was.replaceWith(holder);
    });
  });
}
