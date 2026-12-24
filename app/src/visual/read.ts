export type Look = { label?: string; tone?: string; on?: boolean; dashed?: boolean; note?: string };
export type Layer = Look & { layer: string; points?: (number | null)[][]; x?: number; y?: number; under?: number };
export type PlotPiece = { kind: "plot"; x: [number, number]; y: [number, number]; xlabel?: string; ylabel?: string; height?: number; ticks?: (number | [number, string])[]; layers: Layer[] };
export type GraphNode = Look & { id: string; label: string; at?: [number, number]; accept?: boolean; start?: boolean };
export type GraphEdge = Look & { from: string; to: string };
export type GraphPiece = { kind: "graph"; nodes: GraphNode[]; edges: GraphEdge[]; directed?: boolean; layout?: string };
export type Branch = Look & { label: string; children: Branch[] };
export type TreePiece = { kind: "tree"; root: Branch };
export type TapePiece = { kind: "tape"; cells: string[]; head?: number; state?: string; label?: string; on?: number | number[] };
export type CodePiece = { kind: "code"; text: string; line?: number; mark?: string | string[]; label?: string; numbers?: boolean };
export type TablePiece = { kind: "table"; rows: (string | { text?: string; on?: boolean; tone?: string })[][]; head?: string[]; on?: number | number[]; label?: string };
export type StackPiece = { kind: "stack"; items: string[]; label?: string };
export type GroupPiece = { kind: "box" | "row" | "column"; title?: string; pieces: Piece[] };
export type WordsPiece = { kind: "text" | "markup"; text: string };
export type Piece = PlotPiece | GraphPiece | TreePiece | TapePiece | CodePiece | TablePiece | StackPiece | GroupPiece | WordsPiece;

export type Value = number | string | boolean;
export type Control = { key: string; label?: string } & (
  | { kind: "slider"; min: number; max: number; step: number; value: number }
  | { kind: "choice"; options: string[]; value: string }
  | { kind: "switch"; value: boolean }
  | { kind: "button"; value: number }
);
export type About = { title: string; predict: string; controls: Control[] };
export type Drawing = { pieces: Piece[]; steps: number };

export const TOO_MANY = "the drawing has too many marks to show";
const PIECE_MARKS = 20;
const MARKS_AT_MOST = 5000;
const VALUES_AT_MOST = 150_000;
const LETTERS_AT_MOST = 40_000;
const MARKUP_LETTER = 0.2;
const DEEP_AT_MOST = 60;

export function weigh(given: unknown): void {
  let marks = 0;
  let values = 0;
  let letters = 0;
  const walk = (each: unknown, deep: number, along: boolean, letter: number): void => {
    values += 1;
    if (typeof each === "string") {
      letters += each.length * letter;
      marks += (each.match(/[\n<]/g)?.length ?? 0) + (each.match(/\$/g)?.length ?? 0) / 2;
    }
    if (marks > MARKS_AT_MOST || values > VALUES_AT_MOST || letters > LETTERS_AT_MOST || deep > DEEP_AT_MOST) throw new Error(TOO_MANY);
    if (Array.isArray(each)) {
      if (!along) marks += each.length;
      for (const one of each) walk(one, deep + 1, along, letter);
    } else if (typeof each === "object" && each !== null) {
      const { kind, layer } = each as { kind?: unknown; layer?: unknown };
      if (kind !== undefined) marks += PIECE_MARKS;
      for (const [name, one] of Object.entries(each)) walk(one, deep + 1, name === "points" && layer !== "bars", kind === "markup" ? MARKUP_LETTER : 1);
    }
  };
  walk(given, 0, false, 1);
}

export function readAbout({ title, predict, controls }: Record<string, unknown>): About {
  for (const { key, kind, value } of controls as Control[])
    if (typeof key !== "string" || !["slider", "choice", "switch", "button"].includes(kind) || typeof value === "object") throw new Error(`the control ${key} is not one the window can show`);
  return { title: String(title), predict: String(predict), controls: controls as Control[] };
}
