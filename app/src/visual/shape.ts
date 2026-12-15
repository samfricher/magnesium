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
  const steps = [0.2, 0.25, 0.5, 1, 2, 2.5, 5, 10].map((each) => each * size);
  let at = steps.findIndex((each) => each >= raw - 1e-12 * size);
  const ends = (step: number) => [Math.ceil(low / step - 1e-9), Math.floor(high / step + 1e-9)];
  while (at > 0 && ends(steps[at])[1] <= ends(steps[at])[0]) at -= 1;
  const [first, last] = ends(steps[at]);
  return Array.from({ length: Math.min(50, last - first + 1) }, (_, n) => Number(((first + n) * steps[at]).toPrecision(12)));
}

export type Patch = { left: number; top: number; wide: number; tall: number };
export type Tag = Patch & { led: boolean };

export function placeTags(points: { x: number; y: number; wide: number }[], taken: Patch[], canvas: { width: number; top: number; foot: number }, tall: number): Tag[] {
  const held = [...taken, ...points.map(({ x, y }) => ({ left: x - 5, top: y - 5, wide: 10, tall: 10 }))];
  const meets = (a: Patch) => held.some((b) => a.left < b.left + b.wide && b.left < a.left + a.wide && a.top < b.top + b.tall && b.top < a.top + a.tall);
  return points.map(({ x, y, wide }) => {
    const sides = x + wide + 7 > canvas.width ? [x - wide - 7, x + 7] : [x + 7, x - wide - 7];
    const tries: Tag[] = [];
    for (let row = 0; row < 7; row++) for (const left of sides) tries.push({ left, top: y - tall - 4 - row * tall, wide, tall, led: row > 0 });
    for (const left of sides) tries.push({ left, top: y + 5, wide, tall, led: false });
    const fits = tries.filter((each) => each.left >= 0 && each.left + wide <= canvas.width && each.top >= canvas.top - tall && each.top + tall <= canvas.foot + 2);
    const chosen = fits.find((each) => !meets(each)) ?? fits[0] ?? tries[0];
    held.push(chosen);
    return chosen;
  });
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

export function barGap(layers: Layer[], [low, high]: [number, number]): number {
  const at = layers.flatMap((each) => (each.layer === "bars" ? (each.points ?? []).map(([x]) => x) : [])).filter((x): x is number => typeof x === "number").sort((a, b) => a - b);
  const least = (high - low) * 1e-6;
  const gap = at.reduce((most, x, n) => (n > 0 && x - at[n - 1] > least ? Math.min(most, x - at[n - 1]) : most), Infinity);
  return Number.isFinite(gap) ? gap : Math.max(1, (high - low) / 12);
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
const named = (given: unknown): Record<string, unknown> => (typeof given === "object" && given !== null ? (given as Record<string, unknown>) : {});
const PIECES_AT_MOST = 60;
const PIECE_MARKS = 20;
const MARKS_AT_MOST = 5000;
const VALUES_AT_MOST = 150_000;
const DRAWN_AT_MOST = 200_000;
const READ_AT_MOST = 40_000;
const DEEP_AT_MOST = 60;
export const TOO_MANY = "the drawing has too many marks to show";

function weigh(given: unknown): void {
  let values = 0;
  let marks = 0;
  let drawn = 0;
  let read = 0;
  const count = (words: string) => {
    for (const each of words.match(/[\n<$]/g) ?? []) marks += each === "$" ? 0.5 : 1;
  };
  const check = (deep: number) => {
    if (marks > MARKS_AT_MOST || values > VALUES_AT_MOST || drawn > DRAWN_AT_MOST || read > READ_AT_MOST || deep > DEEP_AT_MOST) throw new Error(TOO_MANY);
  };
  const walk = (each: unknown, deep: number) => {
    values += 1;
    if (typeof each === "string") {
      read += each.length;
      count(each);
    }
    check(deep);
    if (Array.isArray(each)) {
      marks += each.length;
      for (const one of each) walk(one, deep + 1);
    } else if (typeof each === "object" && each !== null) {
      const { kind, layer } = each as Record<string, unknown>;
      if (kind !== undefined) marks += PIECE_MARKS;
      for (const [name, one] of Object.entries(each)) {
        if (name === "points" && layer !== "bars") for (const point of list(one)) for (const part of list(point)) walk(part, deep + 3);
        else if (name === "text" && kind === "markup" && typeof one === "string") {
          drawn += one.length;
          if (drawn <= DRAWN_AT_MOST) count(one);
        } else walk(one, deep + 1);
      }
    }
  };
  walk(given, 0);
  check(0);
}

const LABEL_AT_MOST = 300;
const CONTROLS_AT_MOST = 12;
const OPTIONS_AT_MOST = 60;

const label = (given: unknown): string => (typeof given === "string" ? given.slice(0, LABEL_AT_MOST) : "");

function readControl(given: unknown): Control {
  const raw = named(given);
  const key = raw.key;
  if (typeof key !== "string" || key === "" || key.length > 60 || key in {}) throw new Error(`a control cannot be called ${String(key).slice(0, 60)}`);
  const about = { key, ...(typeof raw.label === "string" ? { label: label(raw.label) } : {}) };
  if (raw.kind === "switch" && typeof raw.value === "boolean") return { ...about, kind: "switch", value: raw.value };
  if (raw.kind === "button" && raw.value === 0) return { ...about, kind: "button", value: 0 };
  if (raw.kind === "choice") {
    const offered = list(raw.options).slice(0, OPTIONS_AT_MOST + 1);
    const options = [...new Set(offered.filter((each): each is string => typeof each === "string" && each.length <= LABEL_AT_MOST))];
    const first = options.find((each) => each === raw.value) ?? options[0];
    if (first !== undefined && offered.length <= OPTIONS_AT_MOST) return { ...about, kind: "choice", options, value: first };
  }
  if (raw.kind === "slider") {
    const [min, max, step, value] = [raw.min, raw.max, raw.step, raw.value].map((each) => (typeof each === "number" && Number.isFinite(each) ? each : NaN));
    if (min < max && Number.isFinite(max - min) && step > 0 && value >= min && value <= max) return { ...about, kind: "slider", min, max, step, value };
  }
  throw new Error(`the control ${key} is not one the window can show`);
}

export function readAbout(given: unknown): About {
  const raw = named(given);
  const controls = list(raw.controls).slice(0, CONTROLS_AT_MOST).map(readControl);
  if (new Set(controls.map((each) => each.key)).size < controls.length) throw new Error("two controls have one name");
  return { title: label(raw.title), predict: typeof raw.predict === "string" ? raw.predict.slice(0, 2000) : "", controls };
}

export const asLine = (words: string): string =>
  words
    .replace(/[\s\p{Cc}]+/gu, " ")
    .slice(0, LABEL_AT_MOST)
    .replace(/\p{Cs}/gu, "");

export function readDrawing(given: unknown): Drawing {
  const raw = named(given);
  weigh(raw.pieces);
  const read = (piece: unknown): Piece | null => {
    if (typeof piece !== "object" || piece === null) return null;
    const each = piece as Record<string, unknown>;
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
