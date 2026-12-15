export type Look = { label?: string; tone?: string; on?: boolean; dashed?: boolean; note?: string };
export type Layer = Look & { layer: string; points?: (number | string | null)[][]; x?: number; y?: number };
export type PlotPiece = { kind: "plot"; x: [number, number]; y: [number, number]; xlabel?: string; ylabel?: string; height?: number; ticks?: (number | [number, string])[]; layers: Layer[] };
export type GraphNode = Look & { id: string; label: string; at?: [number, number]; accept?: boolean; start?: boolean };
export type GraphEdge = Look & { from: string; to: string };
export type GraphPiece = { kind: "graph"; nodes: GraphNode[]; edges: GraphEdge[]; directed?: boolean; layout?: string; height?: number };
export type Branch = Look & { label: string; children: Branch[] };
export type TreePiece = { kind: "tree"; root: Branch };
export type TapePiece = { kind: "tape"; cells: string[]; head?: number; state?: string; label?: string; on?: number | number[] };
export type CodePiece = { kind: "code"; text: string; line?: number; mark?: string | string[]; label?: string; numbers?: boolean };
export type TablePiece = { kind: "table"; rows: (string | { text?: string; on?: boolean; tone?: string })[][]; head?: string[]; on?: number | number[]; label?: string };
export type StackPiece = { kind: "stack"; items: string[]; label?: string };
export type Piece =
  | PlotPiece
  | GraphPiece
  | TreePiece
  | TapePiece
  | CodePiece
  | TablePiece
  | StackPiece
  | { kind: "box"; title: string; pieces: Piece[] }
  | { kind: "row" | "column"; pieces: Piece[] }
  | { kind: "text" | "markup"; text: string };

export type Control = { key: string; label?: string } & (
  | { kind: "slider"; min: number; max: number; step: number; value: number }
  | { kind: "choice"; options: string[]; value: string }
  | { kind: "switch"; value: boolean }
  | { kind: "button"; value: number }
);
export type About = { title: string; predict: string; controls: Control[] };
export type Values = Record<string, number | string | boolean>;
export type Drawing = { pieces: Piece[]; steps: number; step: number };

export const TONES = ["main", "second", "third", "quiet", "right", "wrong"] as const;
const ALIASES: Record<string, string> = {
  ink: "main", blue: "main", primary: "main", accent: "main", first: "main", active: "main",
  orange: "second", red: "second", warm: "second", amber: "second", secondary: "second",
  green: "third", teal: "third",
  gray: "quiet", grey: "quiet", muted: "quiet", faint: "quiet",
};

export function toneOf(given: unknown, at = -1): string {
  const named = typeof given === "string" ? (ALIASES[given] ?? given) : "";
  if ((TONES as readonly string[]).includes(named)) return named;
  return at < 0 ? "" : (["main", "second", "third"][at] ?? "quiet");
}

export function ticksOf(low: number, high: number, most: number): number[] {
  const raw = (high - low) / Math.max(1, most);
  if (!(raw > 0) || !Number.isFinite(raw)) return [];
  const size = 10 ** Math.floor(Math.log10(raw));
  const step = [1, 2, 2.5, 5, 10].map((each) => each * size).find((each) => each >= raw - 1e-12 * size) ?? raw;
  const first = Math.ceil(low / step - 1e-9);
  const last = Math.floor(high / step + 1e-9);
  return Array.from({ length: Math.min(50, last - first + 1) }, (_, n) => Number(((first + n) * step).toPrecision(12)));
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

export type Scale = (value: number) => number;
export const scaled = (low: number, high: number, from: number, to: number): Scale => (value) => from + ((value - low) / (high - low || 1)) * (to - from);

const at = (x: number, y: number) => `${x.toFixed(2)} ${y.toFixed(2)}`;

export function linePath(points: (number | string | null)[][], x: Scale, y: Scale, floor: number, ceiling: number): string {
  let out = "";
  let pen = false;
  const held = (value: number) => Math.min(floor + 4000, Math.max(ceiling - 4000, value));
  for (const [px, py] of points) {
    if (typeof px !== "number" || typeof py !== "number") {
      pen = false;
      continue;
    }
    out += `${pen ? "L" : "M"}${at(x(px), held(y(py)))}`;
    pen = true;
  }
  return out;
}

export function areaPath(points: (number | string | null)[][], x: Scale, y: Scale): string {
  const whole = points.filter((point): point is number[] => point.every((each) => typeof each === "number"));
  if (whole.length < 2) return "";
  return `M${whole.map((point) => at(x(point[0]), y(point[1]))).join("L")}L${whole.reverse().map((point) => at(x(point[0]), y(point[2] ?? 0))).join("L")}Z`;
}

export type Place = { x: number; y: number };

export function placeNodes(graph: GraphPiece): Map<string, Place> {
  const placed = new Map<string, Place>();
  const { nodes, edges } = graph;
  if (nodes.length > 0 && nodes.every((node) => Array.isArray(node.at) && node.at.every((each) => typeof each === "number" && Number.isFinite(each)))) {
    for (const node of nodes) placed.set(node.id, { x: node.at![0], y: node.at![1] });
    return placed;
  }
  if (graph.directed === false || graph.layout === "circle") {
    const turn = (2 * Math.PI) / Math.max(1, nodes.length);
    const size = nodes.length <= 2 ? 1 : 0.62 / Math.sin(turn / 2);
    nodes.forEach((node, n) => placed.set(node.id, nodes.length <= 2 ? { x: n * 1.6, y: 0 } : { x: size * Math.sin(n * turn), y: -size * Math.cos(n * turn) }));
    return placed;
  }
  const begin = nodes.filter((node) => node.start);
  const entered = new Set(edges.filter((edge) => edge.from !== edge.to).map((edge) => edge.to));
  const roots = begin.length > 0 ? begin : nodes.filter((node) => !entered.has(node.id));
  const layer = new Map<string, number>();
  const queue = (roots.length > 0 ? roots : nodes.slice(0, 1)).map((node) => node.id);
  queue.forEach((id) => layer.set(id, 0));
  for (let n = 0; n < queue.length; n++) for (const edge of edges) {
    if (edge.from !== queue[n] || layer.has(edge.to)) continue;
    layer.set(edge.to, (layer.get(edge.from) ?? 0) + 1);
    queue.push(edge.to);
  }
  const deepest = Math.max(0, ...layer.values());
  for (const node of nodes) if (!layer.has(node.id)) layer.set(node.id, deepest + 1);
  const columns = new Map<number, string[]>();
  for (const id of [...queue, ...nodes.map((node) => node.id).filter((id) => !queue.includes(id))]) columns.set(layer.get(id)!, [...(columns.get(layer.get(id)!) ?? []), id]);
  for (const [column, ids] of columns) ids.forEach((id, n) => placed.set(id, { x: column * 1.5, y: n - (ids.length - 1) / 2 }));
  return placed;
}

export type DrawnEdge = { path: string; words: Place; tip: { x: number; y: number; turn: number } };

export function drawEdge(from: Place, to: Place, near: number, far: number, bend: number): DrawnEdge {
  const dx = to.x - from.x;
  const dy = to.y - from.y;
  const long = Math.hypot(dx, dy) || 1;
  const across = { x: -dy / long, y: dx / long };
  const middle = { x: (from.x + to.x) / 2 + across.x * bend * 2, y: (from.y + to.y) / 2 + across.y * bend * 2 };
  const toward = (end: Place, by: number): Place => {
    const size = Math.hypot(middle.x - end.x, middle.y - end.y) || 1;
    return { x: end.x + ((middle.x - end.x) / size) * by, y: end.y + ((middle.y - end.y) / size) * by };
  };
  const begins = toward(from, near);
  const ends = toward(to, far);
  const turn = (Math.atan2(ends.y - middle.y, ends.x - middle.x) * 180) / Math.PI;
  const half = { x: (begins.x + 2 * middle.x + ends.x) / 4, y: (begins.y + 2 * middle.y + ends.y) / 4 };
  return { path: `M${at(begins.x, begins.y)}Q${at(middle.x, middle.y)} ${at(ends.x, ends.y)}`, words: half, tip: { x: ends.x, y: ends.y, turn } };
}

export function drawLoop(node: Place, radius: number, up: number): DrawnEdge {
  const spread = 0.42;
  const edge = (side: number, by: number): Place => ({ x: node.x + Math.sin(side * spread) * by, y: node.y - up * Math.cos(side * spread) * by });
  const begins = edge(-1, radius);
  const ends = edge(1, radius);
  const reach = radius + 30;
  const left = { x: node.x - 24, y: node.y - up * (reach + 6) };
  const right = { x: node.x + 24, y: node.y - up * (reach + 6) };
  const turn = (Math.atan2(ends.y - right.y, ends.x - right.x) * 180) / Math.PI;
  return { path: `M${at(begins.x, begins.y)}C${at(left.x, left.y)} ${at(right.x, right.y)} ${at(ends.x, ends.y)}`, words: { x: node.x, y: node.y - up * (reach + 10) }, tip: { x: ends.x, y: ends.y, turn } };
}

export type Leaf = { branch: Branch; x: number; y: number; parent: number; wide: number };

const LEAF_GAP = 14;
export const TREE_LETTER = 8.4;
export const TREE_ROW = 46;

export function placeTree(root: Branch): { leaves: Leaf[]; width: number; depth: number } {
  const leaves: Leaf[] = [];
  let depth = 0;
  const wide = (branch: Branch) => Math.max(26, Math.max(letters(branch.label), letters(branch.note ?? "") * 0.82) * TREE_LETTER + 14);
  const layOut = (branch: Branch, level: number, parent: number): { at: number; left: number[]; right: number[] } => {
    const n = leaves.push({ branch, x: 0, y: level, parent, wide: wide(branch) }) - 1;
    depth = Math.max(depth, level);
    const half = leaves[n].wide / 2;
    let left: number[] = [];
    let right: number[] = [];
    const placed: { n: number; by: number }[] = [];
    for (const child of branch.children) {
      const first = leaves.length;
      const made = layOut(child, level + 1, n);
      let by = 0;
      for (let deep = 0; deep < Math.min(right.length, made.left.length); deep++) by = Math.max(by, right[deep] - made.left[deep] + LEAF_GAP);
      for (let each = first; each < leaves.length; each++) leaves[each].x += by;
      placed.push({ n: first, by: leaves[first].x });
      left = made.left.map((edge, deep) => (deep < left.length ? Math.min(left[deep], edge + by) : edge + by)).concat(left.slice(made.left.length));
      right = made.right.map((edge, deep) => (deep < right.length ? Math.max(right[deep], edge + by) : edge + by)).concat(right.slice(made.right.length));
    }
    const at = placed.length > 0 ? (placed[0].by + placed[placed.length - 1].by) / 2 : 0;
    leaves[n].x = at;
    return { at, left: [at - half, ...left], right: [at + half, ...right] };
  };
  layOut(root, 0, -1);
  const low = Math.min(...leaves.map((leaf) => leaf.x - leaf.wide / 2));
  const high = Math.max(...leaves.map((leaf) => leaf.x + leaf.wide / 2));
  for (const leaf of leaves) leaf.x -= low;
  return { leaves, width: high - low, depth };
}

export function apart(wanted: { at: number; wide: number }[], gap: number): number[] {
  const rows: number[] = [];
  return wanted.map(({ at, wide }) => {
    let row = rows.findIndex((end) => end + gap <= at);
    if (row === -1) row = rows.length;
    rows[row] = at + wide;
    return row;
  });
}

export function cellsShown(count: number, head: number | undefined, room: number): [number, number] {
  if (count <= room) return [0, count];
  const middle = Math.min(count - 1, Math.max(0, head ?? 0));
  const first = Math.min(count - room, Math.max(0, middle - Math.floor(room / 2)));
  return [first, first + room];
}

const list = (given: unknown): unknown[] => (Array.isArray(given) ? given : []);
const PIECES_AT_MOST = 60;
const MARKS_AT_MOST = 4000;

export function readDrawing(given: unknown): Drawing {
  const raw = (given ?? {}) as Record<string, unknown>;
  let marks = 0;
  const read = (piece: unknown): Piece | null => {
    if (typeof piece !== "object" || piece === null) return null;
    const each = piece as Record<string, unknown>;
    marks += 1 + list(each.layers).reduce((sum: number, layer) => sum + (((layer as Record<string, unknown>)?.layer === "bars" ? list((layer as Record<string, unknown>).points).length : 1) as number), 0) + list(each.nodes).length + list(each.edges).length + list(each.cells).length + list(each.rows).reduce((sum: number, row) => sum + list(row).length, 0) + list(each.items).length;
    if (marks > MARKS_AT_MOST) throw new Error("the drawing has too many marks to show");
    if (["row", "column", "box"].includes(String(each.kind))) return { ...each, title: String(each.title ?? ""), pieces: list(each.pieces).map(read).filter((one) => one !== null) } as Piece;
    return each as Piece;
  };
  const pieces = list(raw.pieces).slice(0, PIECES_AT_MOST).map(read).filter((one): one is Piece => one !== null);
  return { pieces, steps: Math.max(0, Number(raw.steps) || 0), step: Math.max(0, Number(raw.step) || 0) };
}

export function blank(drawing: Drawing): boolean {
  const empty = (piece: Piece): boolean => {
    if (piece.kind === "row" || piece.kind === "column" || piece.kind === "box") return piece.pieces.every(empty);
    if (piece.kind === "text" || piece.kind === "markup") return piece.text.trim() === "";
    if (piece.kind === "plot") return piece.layers.length === 0;
    if (piece.kind === "graph") return piece.nodes.length === 0;
    return false;
  };
  return drawing.pieces.every(empty);
}
