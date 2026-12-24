import type { Branch, GraphPiece, Layer } from "./read";

const TONES = {
  main: "main ink blue primary accent first active",
  second: "second orange red warm amber secondary",
  third: "third green teal",
  quiet: "quiet gray grey muted faint",
  right: "right",
  wrong: "wrong",
};
const toneNamed = new Map<unknown, string>(Object.entries(TONES).flatMap(([tone, names]) => names.split(" ").map((name) => [name, tone] as const)));
export const toneOf = (given: unknown): string => toneNamed.get(given) ?? "";

export type Series = Layer & { tone: string };

export function toned(layers: Layer[]): Series[] {
  const isLine = ({ layer }: Layer) => ["curve", "path", "bars"].includes(layer);
  const crowded = layers.filter((each) => isLine(each) && !each.tone && !each.label).length > 3;
  const rest = layers.some((each) => isLine(each) && each.label) ? "quiet" : "main";
  const given = new Map<string, string>();
  const lines = layers.map((each, n) => {
    if (!isLine(each)) return "";
    if (each.tone) return toneOf(each.tone) || "main";
    if (!each.label && crowded) return rest;
    const key = each.label || String(n);
    if (!given.has(key)) given.set(key, ["main", "second", "third"][given.size] ?? "quiet");
    return given.get(key)!;
  });
  const curves = lines.filter((_, n) => layers[n].layer === "curve");
  let last = "main";
  return layers.map((each, n) => {
    last = lines[n] || last;
    const beside = each.layer === "area" ? (curves[each.under ?? -1] ?? last) : each.layer === "point" ? last : "line";
    return { ...each, tone: lines[n] || toneOf(each.tone) || beside };
  });
}

export function ticksOf(low: number, high: number, most: number): number[] {
  const raw = (high - low) / Math.max(1, most);
  if (!(raw > 0) || !Number.isFinite(raw)) return [];
  const size = 10 ** Math.floor(Math.log10(raw));
  const steps = [0.2, 0.25, 0.5, 1, 2, 2.5, 5, 10].map((each) => each * size);
  const ends = (step: number) => [Math.ceil(low / step - 1e-9), Math.floor(high / step + 1e-9)];
  let at = steps.findIndex((each) => each >= raw - 1e-12 * size);
  while (at > 0 && ends(steps[at])[1] <= ends(steps[at])[0]) at -= 1;
  const [first, last] = ends(steps[at]);
  return Array.from({ length: Math.min(50, last - first + 1) }, (_, n) => Number(((first + n) * steps[at]).toPrecision(12)));
}

export function tickWords(ticks: number[]): string[] {
  const places = Math.max(0, ...ticks.map((each) => (String(each).split(".")[1] ?? "").length));
  return ticks.map((each) => (Math.abs(each) >= 1e6 || (each !== 0 && Math.abs(each) < 1e-4) ? each.toExponential() : each.toFixed(Math.min(6, places))).replace("-", "−"));
}

export function letters(text: string): number {
  return text
    .replace(/\\(?:text|mathrm|operatorname|mathbf|mathit|mathtt)\s*/g, "")
    .replace(/\\[a-zA-Z]+/g, "x")
    .replace(/[\\${}^_]/g, "").length;
}

export type Patch = { left: number; top: number; wide: number; tall: number };
export type Tag = Patch & { led: boolean };

export function placeTags(points: { x: number; y: number; wide: number }[], taken: Patch[], canvas: { width: number; top: number; foot: number }, tall: number): Tag[] {
  const held = [...taken, ...points.map(({ x, y }) => ({ left: x - 5, top: y - 5, wide: 10, tall: 10 }))];
  const meets = (a: Patch) => held.some((b) => a.left < b.left + b.wide && b.left < a.left + a.wide && a.top < b.top + b.tall && b.top < a.top + a.tall);
  return points.map(({ x, y, wide }) => {
    const sides = x + wide + 7 > canvas.width ? [x - wide - 7, x + 7] : [x + 7, x - wide - 7];
    const tops = [0, 1, 2, 3, 4, 5, 6].map((row) => ({ top: y - tall - 4 - row * tall, led: row > 0 }));
    const tries = [...tops, { top: y + 5, led: false }].flatMap((each) => sides.map((left) => ({ ...each, left, wide, tall })));
    const fits = tries.filter((each) => each.left >= 0 && each.left + wide <= canvas.width && each.top >= canvas.top - tall && each.top + tall <= canvas.foot + 2);
    const chosen = fits.find((each) => !meets(each)) ?? fits[0] ?? tries[0];
    held.push(chosen);
    return chosen;
  });
}

export function apart(wanted: { at: number; wide: number }[], gap: number): number[] {
  const ends: number[] = [];
  return wanted.map(({ at, wide }) => {
    const free = ends.findIndex((end) => end + gap <= at);
    const row = free === -1 ? ends.length : free;
    ends[row] = at + wide;
    return row;
  });
}

export type Scale = (value: number) => number;
export const scaled = (low: number, high: number, from: number, to: number): Scale => (value) => from + ((value - low) / (high - low || 1)) * (to - from);

const at = (x: number, y: number) => `${x.toFixed(2)} ${y.toFixed(2)}`;

export function linePath(points: (number | null)[][], x: Scale, y: Scale, floor: number, ceiling: number): string {
  let pen = "M";
  return points
    .map(([px, py]) => {
      const drawn = typeof px === "number" && typeof py === "number" ? `${pen}${at(x(px), Math.min(floor + 4000, Math.max(ceiling - 4000, y(py))))}` : "";
      pen = drawn ? "L" : "M";
      return drawn;
    })
    .join("");
}

export function areaPath(points: (number | null)[][], x: Scale, y: Scale): string {
  const whole = points.filter((point): point is number[] => point.every((each) => typeof each === "number"));
  if (whole.length < 2) return "";
  const edge = (side: number) => whole.map((point) => at(x(point[0]), y(point[side])));
  return `M${[...edge(1), ...edge(2).reverse()].join("L")}Z`;
}

export function barGap(layers: Layer[], [low, high]: [number, number]): number {
  const places = layers.flatMap((each) => (each.layer === "bars" ? each.points!.map(([x]) => Number(x)) : [])).sort((a, b) => a - b);
  const gaps = places.slice(1).map((x, n) => x - places[n]).filter((gap) => gap > (high - low) * 1e-6);
  return gaps.length > 0 ? Math.min(...gaps) : Math.max(1, (high - low) / 12);
}

export type Place = { x: number; y: number };

export function placeNodes({ nodes, edges, directed, layout }: GraphPiece): Map<string, Place> {
  if (nodes.every(({ at }) => Array.isArray(at) && at.every(Number.isFinite))) return new Map(nodes.map(({ id, at }) => [id, { x: at![0], y: at![1] }]));
  if (directed === false || layout === "circle") {
    const turn = (2 * Math.PI) / nodes.length;
    const size = 0.62 / Math.sin(turn / 2);
    return new Map(nodes.map(({ id }, n) => [id, nodes.length <= 2 ? { x: n * 1.6, y: 0 } : { x: size * Math.sin(n * turn), y: -size * Math.cos(n * turn) }]));
  }
  const begin = nodes.filter((node) => node.start);
  const roots = begin.length > 0 ? begin : nodes.filter(({ id }) => !edges.some(({ from, to }) => to === id && from !== id));
  const column = new Map((roots.length > 0 ? roots : nodes.slice(0, 1)).map(({ id }) => [id, 0]));
  for (const [id, n] of column) for (const { from, to } of edges) if (from === id && !column.has(to)) column.set(to, n + 1);
  const spare = Math.max(...column.values()) + 1;
  for (const { id } of nodes) if (!column.has(id)) column.set(id, spare);
  const inColumn = (n: number) => [...column.keys()].filter((id) => column.get(id) === n);
  return new Map([...column].map(([id, n]) => [id, { x: n * 1.5, y: inColumn(n).indexOf(id) - (inColumn(n).length - 1) / 2 }]));
}

export type DrawnEdge = { path: string; words: Place; tip: string };

const tipAt = (end: Place, from: Place) => `translate(${at(end.x, end.y)}) rotate(${((Math.atan2(end.y - from.y, end.x - from.x) * 180) / Math.PI).toFixed(1)})`;

export function drawEdge(from: Place, to: Place, near: number, far: number, bend: number): DrawnEdge {
  const long = Math.hypot(to.x - from.x, to.y - from.y) || 1;
  const middle = { x: (from.x + to.x) / 2 - ((to.y - from.y) / long) * bend * 2, y: (from.y + to.y) / 2 + ((to.x - from.x) / long) * bend * 2 };
  const toward = (end: Place, by: number): Place => {
    const size = Math.hypot(middle.x - end.x, middle.y - end.y) || 1;
    return { x: end.x + ((middle.x - end.x) / size) * by, y: end.y + ((middle.y - end.y) / size) * by };
  };
  const begins = toward(from, near);
  const ends = toward(to, far);
  const words = { x: (begins.x + 2 * middle.x + ends.x) / 4, y: (begins.y + 2 * middle.y + ends.y) / 4 };
  return { path: `M${at(begins.x, begins.y)}Q${at(middle.x, middle.y)} ${at(ends.x, ends.y)}`, words, tip: tipAt(ends, middle) };
}

export function drawLoop({ x, y }: Place, radius: number, up: number): DrawnEdge {
  const aside = Math.sin(0.42) * radius;
  const end = y - up * Math.cos(0.42) * radius;
  const top = y - up * (radius + 36);
  return { path: `M${at(x - aside, end)}C${at(x - 24, top)} ${at(x + 24, top)} ${at(x + aside, end)}`, words: { x, y: y - up * (radius + 40) }, tip: tipAt({ x: x + aside, y: end }, { x: x + 24, y: top }) };
}

export type Leaf = { branch: Branch; x: number; y: number; wide: number; parent: Leaf | null };

const LEAF_GAP = 14;
export const TREE_LETTER = 8.4;

export function placeTree(root: Branch): { leaves: Leaf[]; width: number } {
  const leaves: Leaf[] = [];
  const layOut = (branch: Branch, y: number, parent: Leaf | null): [number, number][] => {
    const wide = Math.max(26, Math.max(letters(branch.label), letters(branch.note ?? "") * 0.82) * TREE_LETTER + 14);
    const leaf: Leaf = { branch, x: 0, y, wide, parent };
    leaves.push(leaf);
    let edges: [number, number][] = [];
    const children = branch.children.map((child) => {
      const first = leaves.length;
      const added = layOut(child, y + 1, leaf);
      const by = Math.max(0, ...added.slice(0, edges.length).map(([left], deep) => edges[deep][1] - left + LEAF_GAP));
      for (const each of leaves.slice(first)) each.x += by;
      const moved = added.map(([left, right], deep): [number, number] => [Math.min(edges[deep]?.[0] ?? Infinity, left + by), Math.max(edges[deep]?.[1] ?? -Infinity, right + by)]);
      edges = [...moved, ...edges.slice(moved.length)];
      return leaves[first];
    });
    if (children.length > 0) leaf.x = (children[0].x + children[children.length - 1].x) / 2;
    return [[leaf.x - wide / 2, leaf.x + wide / 2], ...edges];
  };
  const edges = layOut(root, 0, null);
  const low = Math.min(...edges.map(([left]) => left));
  for (const leaf of leaves) leaf.x -= low;
  return { leaves, width: Math.max(...edges.map(([, right]) => right)) - low };
}

export function cellsShown(count: number, head: number | undefined, room: number): [number, number] {
  if (count <= room) return [0, count];
  const middle = Math.min(count - 1, Math.max(0, head ?? 0));
  const first = Math.min(count - room, Math.max(0, middle - Math.floor(room / 2)));
  return [first, first + room];
}
