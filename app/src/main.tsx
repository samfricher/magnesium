import { Component, type ReactNode } from "react";
import { createRoot } from "react-dom/client";

import { App } from "./App";
import { api } from "./bridge";
import { start } from "./shell";
import { closest } from "./stable";
import "./styles/surface.css";
import "./styles/prose.css";
import "./styles/window.css";
import "./styles/side.css";

const root = document.documentElement;
const inLine = (event: Event) => closest(event, ".line.lesson") !== null;
const stopTyping = () => delete root.dataset.typing;

root.dataset.input = "pointer";
const first = { capture: true, passive: true };
window.addEventListener("pointerdown", () => (root.dataset.input = "pointer"), first);
window.addEventListener("pointermove", (event) => Math.abs(event.movementX) + Math.abs(event.movementY) > 2 && stopTyping(), first);
window.addEventListener("focusout", (event) => inLine(event) && stopTyping(), first);
window.addEventListener(
  "keydown",
  (event) => {
    root.dataset.input = "key";
    if (event.key.length === 1 && !event.metaKey && !event.ctrlKey && inLine(event)) root.dataset.typing = "";
  },
  first,
);

const REACHABLE = 'button, a[href], [role="button"], summary';

const reach = (node: Node) => {
  if (node instanceof Element && node.matches(REACHABLE) && !node.matches("[tabindex], button:disabled")) node.setAttribute("tabindex", "0");
};
const reachAll = (node: Node) => {
  if (node instanceof Element) [node, ...node.querySelectorAll(REACHABLE)].forEach(reach);
};

reachAll(root);
new MutationObserver((changes) => {
  for (const { type, target, addedNodes } of changes) {
    if (type === "attributes") reach(target);
    else addedNodes.forEach(reachAll);
  }
}).observe(root, { childList: true, subtree: true, attributes: true, attributeFilter: ["disabled", "href", "role"] });

class Kept extends Component<{ children: ReactNode }, { failed: string | null }> {
  state: { failed: string | null } = { failed: null };
  static getDerivedStateFromError(error: unknown) {
    return { failed: String(error) };
  }
  componentDidCatch(error: unknown, info: { componentStack?: string | null }) {
    console.error(`render: ${String(error)} ${(info.componentStack ?? "").split("\n").slice(0, 4).join(" ")}`);
    void api.showWindow().catch(() => {});
  }
  render() {
    if (this.state.failed) return <p className="record note page-failed">The window met a problem it cannot draw past: {this.state.failed}. Quit and open it again.</p>;
    return this.props.children;
  }
}

void start().then(() =>
  createRoot(document.querySelector("#root") ?? document.body).render(
    <Kept>
      <App />
    </Kept>,
  ),
);
