export function keptCount(before: string[] | undefined, after: string[], live: number): number {
  if (!before || before.length !== live) return 0;
  let same = 0;
  while (same < before.length && same < after.length && before[same] === after[same]) same += 1;
  return same;
}

const drawn = new WeakMap<ParentNode, string[]>();

const written = (node: ChildNode) => (node instanceof Element ? node.outerHTML : `#${node.nodeType}:${node.textContent ?? ""}`);
const isTask = (node: ChildNode | undefined): node is HTMLElement => node instanceof HTMLElement && node.matches("div.task");

function draw(root: ParentNode, next: ChildNode[], afresh: boolean): void {
  const sources = next.map(written);
  const same = keptCount(drawn.get(root), sources, root.childNodes.length);
  const within = (n: number): boolean => {
    const live = root.childNodes[n];
    const fresh = next[n];
    if (!isTask(live) || !isTask(fresh)) return false;
    draw(live, Array.from(fresh.childNodes), afresh);
    return true;
  };
  if (afresh) for (let n = 0; n < same; n++) if (sources[n].includes("<img") && !within(n)) root.childNodes[n].replaceWith(next[n]);
  const from = within(same) ? same + 1 : same;
  while (root.childNodes.length > from) root.lastChild?.remove();
  for (const node of next.slice(from)) {
    if (isTask(node)) drawn.set(node, Array.from(node.childNodes, written));
    root.append(node);
  }
  drawn.set(root, sources);
}

export function drawBlocks(root: HTMLElement, html: string, afresh = false): void {
  const holder = document.createElement("template");
  holder.innerHTML = html;
  draw(root, Array.from(holder.content.childNodes), afresh);
}
