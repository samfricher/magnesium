const drawn = new WeakMap<Element, string[]>();

export function drawBlocks(root: Element, html: string, afresh = false): void {
  const holder = document.createElement("template");
  holder.innerHTML = html;
  const next = Array.from(holder.content.childNodes);
  const sources = next.map((node) => (node instanceof Element ? node.outerHTML : (node.textContent ?? "")));
  const before = drawn.get(root) ?? [];
  const changed = before.length === root.childNodes.length ? sources.findIndex((source, n) => source !== before[n] || (afresh && source.includes("<img"))) : 0;
  const same = changed === -1 ? next.length : changed;
  while (root.childNodes.length > same) root.lastChild?.remove();
  root.append(...next.slice(same));
  drawn.set(root, sources);
}
