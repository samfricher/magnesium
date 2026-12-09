export function keptCount(before: string[] | undefined, after: string[], live: number): number {
  if (!before || before.length !== live) return 0;
  let same = 0;
  while (same < before.length && same < after.length && before[same] === after[same]) same += 1;
  return same;
}

const drawn = new WeakMap<HTMLElement, string[]>();

const written = (node: ChildNode) => (node instanceof Element ? node.outerHTML : `#${node.nodeType}:${node.textContent ?? ""}`);

export function drawBlocks(root: HTMLElement, html: string, afresh = false): void {
  const holder = document.createElement("template");
  holder.innerHTML = html;
  const next = Array.from(holder.content.childNodes);
  const sources = next.map(written);
  const same = afresh ? 0 : keptCount(drawn.get(root), sources, root.childNodes.length);
  while (root.childNodes.length > same) root.lastChild?.remove();
  for (const node of next.slice(same)) root.appendChild(node);
  drawn.set(root, sources);
}
