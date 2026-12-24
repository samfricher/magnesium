import { memo, useLayoutEffect, useMemo, useRef, useState, type CSSProperties, type JSX, type PointerEvent, type ReactNode, type RefObject } from "react";

import { renderInline } from "../render";
import { cleanMarkup } from "./markup";
import type { Branch, CodePiece, GraphEdge, GraphPiece, GroupPiece, Piece, PlotPiece, StackPiece, TablePiece, TapePiece, TreePiece, WordsPiece } from "./read";
import { apart, areaPath, barGap, cellsShown, drawEdge, drawLoop, letters, linePath, placeNodes, placeTags, placeTree, scaled, tickWords, ticksOf, toned, toneOf, TREE_LETTER, type Place, type Scale, type Series } from "./shape";

type Shown<P> = { piece: P; tall: boolean };

export const names = (...given: unknown[]): string => given.filter(Boolean).join(" ");
const within = (value: number, [low, high]: [number, number]): boolean => value >= low && value <= high;
const clamp = (value: number, low: number, high: number): number => Math.min(high, Math.max(low, value));

export const Words = memo(function Words({ text, className, style }: { text: string; className?: string; style?: CSSProperties }) {
  const html = useMemo(() => renderInline(text), [text]);
  return <span className={names("vis-words", className)} style={style} dangerouslySetInnerHTML={{ __html: html }} />;
});

const Caption = ({ text }: { text?: string }) => (text ? <Words className="vis-caption" text={text} /> : null);

export function useWidth(box: RefObject<HTMLElement | null>): number {
  const [width, setWidth] = useState(0);
  useLayoutEffect(() => {
    const el = box.current!;
    const read = () => el.clientWidth > 0 && setWidth(el.clientWidth);
    read();
    const watch = new ResizeObserver(read);
    watch.observe(el);
    return () => watch.disconnect();
  }, []);
  return width;
}

const LETTER = 7;
const ROW = 19;
const RIGHT = 10;
const TAGS_AT_MOST = 40;
const FILLED = ["curve", "path", "bars", "area"];
const SWATCHES: Record<string, string> = { area: "area", bars: "bar", point: "dot" };

const plain = (value: number, [low, high]: [number, number]) => {
  const places = clamp(2 - Math.floor(Math.log10(high - low || 1)), 0, 8);
  return value.toFixed(places).replace(/^-(?=0(\.0*)?$)/, "").replace("-", "−");
};

function Legend({ series, keyed }: { series: Series[]; keyed: (each: Series) => boolean }) {
  const named = series.filter((each) => keyed(each) && series.find((other) => other.label === each.label && other.layer === each.layer && other.tone === each.tone) === each);
  if (named.length === 0) return null;
  return (
    <p className="vis-legend">
      {named.map(({ layer, label, dashed, tone }, n) => (
        <span key={n} className="vis-key">
          <i className={names("vis-swatch", SWATCHES[layer], dashed && "dashed")} data-tone={tone} />
          <Words text={label!} />
        </span>
      ))}
    </p>
  );
}

function barPaths(bars: Series, x: Scale, y: Scale, base: number, gap: number): [string, string][] {
  const room = x(gap) - x(0);
  const wide = Math.max(1, Math.min(64, room * 0.82, room - 2));
  const paths = new Map<string, string>();
  for (const [at, value, own] of bars.points!) {
    const tone = toneOf(own) || bars.tone;
    const tip = y(value!);
    const round = Math.min(3, wide / 2, Math.abs(base - tip));
    const down = (tip > base ? -1 : 1) * round;
    const path = `M${(x(at!) - wide / 2).toFixed(2)} ${base.toFixed(2)}V${(tip + down).toFixed(2)}q0 ${-down} ${round} ${-down}h${(wide - 2 * round).toFixed(2)}q${round} 0 ${round} ${down}V${base.toFixed(2)}Z`;
    paths.set(tone, (paths.get(tone) ?? "") + path);
  }
  return [...paths];
}

function readAt(over: number, series: Series[], seen: [number, number]): { x: number; y: number; tone: string }[] {
  return series.flatMap(({ points, tone }) => {
    if (points!.length === 0) return [];
    const [x, y] = points!.reduce((best, each) => (Math.abs(each[0]! - over) < Math.abs(best[0]! - over) ? each : best)) as [number, number | null];
    const step = points!.length > 1 ? Math.abs(points![1][0]! - points![0][0]!) : 1;
    return y === null || Math.abs(x - over) > step || !within(y, seen) ? [] : [{ x, y, tone }];
  });
}

function Plot({ piece, tall }: Shown<PlotPiece>) {
  const box = useRef<HTMLDivElement>(null);
  const width = useWidth(box);
  const [over, setOver] = useState<number | null>(null);
  const series = useMemo(() => toned(piece.layers), [piece]);
  const of = (...kinds: string[]) => series.filter(({ layer }) => kinds.includes(layer));
  const sharing = (each: Series, kinds: string[]) => series.some((other) => other !== each && other.label === each.label && kinds.includes(other.layer));
  const inLegend = (each: Series) => Boolean(each.label) && (FILLED.includes(each.layer) || (each.layer === "point" && sharing(each, [...FILLED, "point"])));

  const body = typeof piece.height === "number" ? clamp(piece.height, 90, 520) : Math.round(tall ? clamp(width * 0.56, 220, 460) : clamp(width * 0.4, 150, 230));
  const ys = piece.ylabel !== undefined || piece.y[0] < 0 ? ticksOf(...piece.y, Math.max(2, Math.round(body / 55))) : [];
  const yWords = tickWords(ys);
  const left = ys.length > 0 ? Math.max(...yWords.map((each) => each.length)) * LETTER + 10 : 6;
  const end = width - RIGHT;
  const x = scaled(...piece.x, left, end);

  const uprights = of("vline").filter((each) => typeof each.x === "number" && within(each.x, piece.x));
  const flags = uprights
    .filter(({ label }) => label)
    .map((each) => {
      const wide = letters(each.label!) * LETTER + 8;
      const line = x(each.x!);
      const flipped = line + wide > width - 2 && line - wide > 0;
      return { each, line, wide, flipped, at: flipped ? line - wide : line };
    })
    .sort((a, b) => a.at - b.at);
  const before = piece.ylabel ? [{ at: 0, wide: letters(piece.ylabel) * LETTER + 8 }] : [];
  const rows = apart([...before, ...flags], 6);
  const flagTops = rows.slice(before.length).map((row) => 4 + row * ROW);
  const top = 8 + (rows.length > 0 ? (Math.max(...rows) + 1) * ROW : 0);
  const foot = top + body;
  const y = scaled(...piece.y, foot, top);
  const base = within(0, piece.y) ? y(0) : foot;
  const ownTicks = piece.ticks?.map((each) => (Array.isArray(each) ? each : ([each, String(each)] as const))).filter(([at]) => within(at, piece.x));
  const xs = ownTicks ? ownTicks.map(([at]) => at) : ticksOf(...piece.x, Math.max(3, Math.round(width / 68)));
  const xWords = ownTicks ? ownTicks.map(([, words]) => String(words)) : tickWords(xs);
  const height = foot + 20 + (piece.xlabel ? ROW : 0);
  const field = { x: left - 3, y: top - 3, width: Math.max(1, end - left + 6), height: body + 6 };
  const clipped = { ...field, viewBox: Object.values(field).join(" "), overflow: "hidden" };

  const levels = of("hline").filter((each) => typeof each.y === "number" && within(each.y, piece.y));
  const spots = of("point", "note").filter((each) => typeof each.x === "number" && typeof each.y === "number" && within(each.x, piece.x) && within(each.y, piece.y));
  const points = spots.filter(({ layer }) => layer === "point");
  const tagged = points.filter((each) => each.label && !inLegend(each)).slice(0, TAGS_AT_MOST);
  const tags = placeTags(
    tagged.map((each) => ({ x: x(each.x!), y: y(each.y!), wide: letters(each.label!) * (LETTER - 0.4) + 4 })),
    flags.map(({ at, wide }, n) => ({ left: at, top: flagTops[n], wide, tall: 18 })),
    { width, top, foot },
    18,
  );

  const readable = of("curve", "bars");
  const read = over === null ? [] : readAt(over, readable, piece.y);
  const cross = read.length > 0 ? x(read[0].x) : 0;
  const onPointerMove = (event: PointerEvent) => {
    if (event.pointerType === "touch") return;
    const at = event.clientX - box.current!.getBoundingClientRect().left;
    setOver(within(at, [left, end]) ? piece.x[0] + ((at - left) / (end - left)) * (piece.x[1] - piece.x[0]) : null);
  };
  const upright = (each: Series) => ({ className: names("vis-upright", each.dashed !== false && "dashed"), "data-tone": each.tone });

  return (
    <div className="vis-plot">
      <Legend series={series} keyed={(each) => inLegend(each) && (each.layer !== "point" || !sharing(each, FILLED))} />
      <div className="vis-canvas" ref={box} style={{ height }} onPointerMove={readable.length > 0 ? onPointerMove : undefined} onPointerLeave={() => setOver(null)}>
        {width > 0 && (
          <>
            <svg width={width} height={height} aria-hidden="true">
              {ys.map((each) => (
                <line key={each} className="vis-grid" x1={left} x2={end} y1={y(each)} y2={y(each)} />
              ))}
              <svg {...clipped}>
                {of("area", "bars").map((each, n) =>
                  each.layer === "area" ? (
                    <path key={n} className="vis-area" data-tone={each.tone} d={areaPath(each.points!, x, y)} />
                  ) : (
                    barPaths(each, x, y, base, barGap(piece.layers, piece.x)).map(([tone, path]) => <path key={`${n} ${tone}`} className="vis-bar" data-tone={tone} d={path} />)
                  ),
                )}
              </svg>
              <line className="vis-axis" x1={left} x2={end} y1={base} y2={base} />
              {xs.map((each, n) => (
                <line key={n} className="vis-axis" x1={x(each)} x2={x(each)} y1={foot} y2={foot + 4} />
              ))}
              {uprights.map((each, n) => (
                <line key={n} {...upright(each)} x1={x(each.x!)} x2={x(each.x!)} y1={each.label ? flagTops[flags.findIndex((flag) => flag.each === each)] + 4 : top} y2={foot} />
              ))}
              {levels.map((each, n) => (
                <line key={n} {...upright(each)} x1={left} x2={end} y1={y(each.y!)} y2={y(each.y!)} />
              ))}
              <svg {...clipped}>
                {of("curve", "path").map((each, n) => (
                  <path key={n} className={names("vis-curve", each.dashed && "dashed")} data-tone={each.tone} d={linePath(each.points!, x, y, foot, top)} />
                ))}
              </svg>
              {read.length > 0 && <line className="vis-lead" x1={cross} x2={cross} y1={top} y2={foot} />}
              {tagged.map((each, n) => tags[n].led && <line key={n} className="vis-lead" x1={x(each.x!)} x2={x(each.x!)} y1={y(each.y!) - 6} y2={tags[n].top + 4} />)}
              {points.map((each, n) => (
                <circle key={n} className="vis-point" data-tone={each.tone} cx={x(each.x!)} cy={y(each.y!)} r={4.5} />
              ))}
              {read.map((each, n) => (
                <circle key={n} className="vis-point" data-tone={each.tone} cx={x(each.x)} cy={y(each.y)} r={4} />
              ))}
            </svg>
            {ys.map((each, n) => (
              <span key={each} className="vis-tick y" style={{ left: 0, width: left - 7, top: y(each) }}>
                {yWords[n]}
              </span>
            ))}
            {xs.map((each, n) => (
              <Words key={n} className="vis-tick x" text={xWords[n]} style={{ left: x(each), top: foot + 5 }} />
            ))}
            {piece.xlabel && <Words className="vis-axis-name" text={piece.xlabel} style={{ left: (left + end) / 2, top: foot + 22 }} />}
            {piece.ylabel && <Words className="vis-axis-name y" text={piece.ylabel} style={{ left: 0, top: 2 }} />}
            {flags.map(({ each, line, flipped }, n) => (
              <Words key={n} className="vis-flag" text={each.label!} style={{ [flipped ? "right" : "left"]: (flipped ? width - line : line) + 5, top: flagTops[n] }} />
            ))}
            {levels.map((each, n) => each.label && <Words key={n} className="vis-flag" text={each.label} style={{ right: RIGHT + 2, top: y(each.y!) - ROW }} />)}
            {spots.map((each, n) => each.layer === "note" && each.label && <Words key={n} className="vis-note" text={each.label} style={{ left: x(each.x!), top: y(each.y!) }} />)}
            {tagged.map((each, n) => {
              const at = x(each.x!);
              return <Words key={n} className="vis-flag" text={each.label!} style={{ ...(tags[n].left < at ? { right: width - at + 7 } : { left: at + 7 }), top: tags[n].top }} />;
            })}
            {read.length > 0 && (
              <div className="vis-read" style={{ ...(cross > width * 0.6 ? { right: width - cross + 9 } : { left: cross + 9 }), top }}>
                <span className="vis-read-x">{plain(read[0].x, piece.x)}</span>
                {read.map((each, n) => (
                  <span key={n}>
                    {read.length > 1 && <i className="vis-swatch" data-tone={each.tone} />}
                    {plain(each.y, piece.y)}
                  </span>
                ))}
              </div>
            )}
          </>
        )}
      </div>
    </div>
  );
}

const NODE = 19;

function rimOf(half: number, dx: number, dy: number): number {
  const long = Math.hypot(dx, dy) || 1;
  const across = Math.abs(dx / long);
  const down = Math.abs(dy / long);
  const flat = half - NODE;
  if (flat < 2) return half;
  if (across * NODE < down * flat) return NODE / down;
  return Math.min(half / across, flat * across + Math.sqrt(Math.max(0, NODE ** 2 - (flat * down) ** 2)));
}

function merged(edges: GraphEdge[], directed: boolean): GraphEdge[] {
  const out = new Map<string, GraphEdge>();
  for (const edge of edges) {
    const key = directed || edge.from <= edge.to ? `${edge.from} ${edge.to}` : `${edge.to} ${edge.from}`;
    const was = out.get(key);
    out.set(key, was ? { ...was, label: [was.label, edge.label].filter(Boolean).join(", "), on: was.on || edge.on, tone: was.tone ?? edge.tone } : edge);
  }
  return [...out.values()];
}

function Graph({ piece, tall }: Shown<GraphPiece>) {
  const box = useRef<HTMLDivElement>(null);
  const width = useWidth(box);
  const directed = piece.directed !== false;
  const places = useMemo(() => placeNodes(piece), [piece]);
  const edges = useMemo(() => merged(piece.edges, directed), [piece, directed]);
  const spots = [...places.values()];
  const nearest = useMemo(() => {
    const some = [...places.values()].slice(0, 120);
    const gaps = some.flatMap((a, n) => some.slice(n + 1).map((b) => Math.hypot(a.x - b.x, a.y - b.y))).filter((gap) => gap > 0);
    return gaps.length > 0 ? Math.min(...gaps) : 1;
  }, [places]);
  const [xs, ys] = [spots.map((each) => each.x), spots.map((each) => each.y)];
  const low = { x: Math.min(...xs), y: Math.min(...ys) };
  const span = { x: Math.max(...xs) - low.x, y: Math.max(...ys) - low.y };

  const halves = new Map(piece.nodes.map((node) => [node.id, Math.max(NODE, letters(node.label) * 4.3 + 11)]));
  const widest = Math.max(NODE, ...halves.values());
  const edgeWords = Math.max(0, ...edges.map((edge) => letters(edge.label ?? "") * LETTER));
  const wanted = Math.max(tall ? 104 : 84, widest * 2 + 26, edgeWords + widest * 2 + 18) / nearest;
  const least = Math.max(widest * 2 + 14, edgeWords + widest * 2 + 10) / nearest;
  const start = widest + (piece.nodes.some((node) => node.start) ? 30 : 8);
  const sides = start + widest + 8;
  const smallest = Math.min(480, Math.ceil(span.x * Math.min(least, wanted) + sides));
  const across = span.x > 0 ? Math.min(wanted, Math.max(least, Math.max(0, width - sides) / span.x)) : wanted;
  const down = Math.min(wanted, 96 / nearest);
  const drawnWide = Math.max(width, span.x * across + sides);
  const shift = (drawnWide - span.x * across - sides) / 2 + start;

  const placeOf = (id: string): Place => ({ x: shift + (places.get(id)!.x - low.x) * across, y: (places.get(id)!.y - low.y) * down });
  const nodes = piece.nodes.map((node) => ({ ...node, ...placeOf(node.id), half: halves.get(node.id)! }));
  const lines = edges.map((edge) => {
    const from = placeOf(edge.from);
    const to = placeOf(edge.to);
    if (edge.from === edge.to) return drawLoop(from, NODE + (directed ? 2 : 0), from.y > (span.y * down) / 2 + 1e-6 ? -1 : 1);
    const dx = to.x - from.x;
    const dy = to.y - from.y;
    const long = Math.hypot(dx, dy) || 1;
    const crossed = nodes.some(({ id, x, y }) => {
      const along = ((x - from.x) * dx + (y - from.y) * dy) / long;
      const off = Math.abs((x - from.x) * dy - (y - from.y) * dx) / long;
      return id !== edge.from && id !== edge.to && along > 0 && along < long && off < NODE + 4;
    });
    const returned = directed && edges.some((other) => other.from === edge.to && other.to === edge.from);
    return drawEdge(from, to, rimOf(halves.get(edge.from)!, dx, dy), rimOf(halves.get(edge.to)!, dx, dy) + (directed ? 3 : 0), returned ? 15 : crossed ? 34 : 0);
  });
  const room = edges.map((edge) => (edge.label ? 11 : 0));
  const up = 5 - Math.min(...nodes.map(({ y }) => y - NODE), ...lines.map(({ words }, n) => words.y - room[n]));
  const height = Math.max(...nodes.map(({ y, note }) => y + (note ? 2 * NODE : NODE)), ...lines.map(({ words }, n) => words.y + room[n])) + up + 5;
  return (
    <div className="vis-graph" ref={box} style={{ height, "--wide": `${smallest}px` } as CSSProperties}>
      {width > 0 && (
        <div className="vis-canvas" style={{ width: drawnWide, height }}>
          <svg width={drawnWide} height={height} viewBox={`0 ${-up} ${drawnWide} ${height}`} aria-hidden="true">
            {edges.map(({ on, dashed, tone }, n) => (
              <g key={n} className={names("vis-edge", on && "on", dashed && "dashed")} data-tone={toneOf(tone) || undefined}>
                <path d={lines[n].path} />
                {directed && <path className="tip" d="M0.5 0L-8 4V-4Z" transform={lines[n].tip} />}
              </g>
            ))}
            {nodes.map(({ id, x, y, half, on, dashed, tone, start, accept }) => (
              <g key={id} className={names("vis-node", on && "on", dashed && "dashed")} data-tone={toneOf(tone) || undefined}>
                {start && <path className="begin" d={`M${x - half - 24} ${y}H${x - half - 8}`} />}
                {start && <path className="tip" d="M0 0L-8 4V-4Z" transform={`translate(${x - half - 2} ${y})`} />}
                <rect x={x - half} y={y - NODE} width={half * 2} height={NODE * 2} rx={NODE} />
                {accept && <rect className="inner" x={x - half + 3.5} y={y - NODE + 3.5} width={half * 2 - 7} height={NODE * 2 - 7} rx={NODE - 3.5} />}
              </g>
            ))}
          </svg>
          {edges.map(({ label }, n) => label && <Words key={n} className="vis-edge-words" text={label} style={{ left: lines[n].words.x, top: lines[n].words.y + up }} />)}
          {nodes.map(({ id, x, y, label }) => (
            <Words key={id} className="vis-node-words" text={label} style={{ left: x, top: y + up }} />
          ))}
          {nodes.map(({ id, x, y, note }) => note && <Words key={id} className="vis-node-note" text={note} style={{ left: x, top: y + up + NODE + 2 }} />)}
        </div>
      )}
    </div>
  );
}

const toneStyle = ({ tone }: Branch) => (["", "quiet"].includes(toneOf(tone)) ? {} : { "--tone": `var(--vis-${toneOf(tone)})` });

function Tree({ piece }: Shown<TreePiece>) {
  const box = useRef<HTMLDivElement>(null);
  const width = useWidth(box);
  const { leaves, width: wide } = useMemo(() => placeTree(piece.root), [piece]);
  const noted = leaves.some(({ branch }) => branch.note) ? 14 : 0;
  const row = 46 + noted;
  const height = Math.max(...leaves.map(({ y }) => y)) * row + 34 + noted;
  const shift = Math.max(0, (width - wide) / 2);
  return (
    <div className="vis-tree" ref={box} style={{ height, minWidth: Math.min(wide, 200) }}>
      <div className="vis-canvas" style={{ width: Math.max(width, wide), height }}>
        <svg width={Math.max(width, wide)} height={height} aria-hidden="true">
          {leaves.map(({ branch, x, y, parent }, n) => parent && <line key={n} className={names("vis-limb", branch.on && "on")} x1={shift + parent.x} y1={parent.y * row + 29 + (parent.branch.note ? 13 : 0)} x2={shift + x} y2={y * row + 4} />)}
        </svg>
        {leaves.map(({ branch, x, y }, n) => (
          <Words key={n} className={names("vis-leaf", branch.on && "on")} text={branch.label} style={{ left: shift + x, top: y * row + 17, ...toneStyle(branch) }} />
        ))}
        {leaves.map(({ branch, x, y }, n) => branch.note && <Words key={n} className="vis-node-note" text={branch.note} style={{ left: shift + x, top: y * row + 28 }} />)}
      </div>
    </div>
  );
}

const indexes = (given: unknown): number[] => [given].flat().filter((each) => each !== undefined).map(Number);

function Tape({ piece }: Shown<TapePiece>) {
  const box = useRef<HTMLDivElement>(null);
  const width = useWidth(box);
  const { cells, head = -1, state, label } = piece;
  const cell = Math.max(31, Math.max(1, ...cells.map(letters)) * TREE_LETTER + 12);
  const [first, last] = cellsShown(cells.length, piece.head, Math.max(1, Math.floor((width - 2) / cell)));
  const lit = indexes(piece.on);
  return (
    <div className="vis-tape">
      <Caption text={label} />
      <div ref={box} className="vis-strip">
        {width > 0 && (
          <>
            <div className={names("vis-cells", first > 0 && "more-before", last < cells.length && "more-after")}>
              {cells.slice(first, last).map((text, n) => (
                <span key={first + n} className={names("vis-cell", first + n === head && "here", lit.includes(first + n) && "on")} style={{ width: cell }}>
                  <Words text={text} />
                </span>
              ))}
            </div>
            {head >= first && head < last && (
              <div className="vis-head" style={{ transform: `translateX(${(head - first) * cell}px)`, width: cell }}>
                <svg width="12" height="8" aria-hidden="true">
                  <path d="M6 0L12 8H0Z" />
                </svg>
                {state && <Words text={state} />}
              </div>
            )}
          </>
        )}
      </div>
    </div>
  );
}

function marked(line: string, marks: string[]): ReactNode {
  const mark = marks.find((each) => each !== "" && line.includes(each));
  if (mark === undefined) return line;
  const at = line.indexOf(mark);
  return (
    <>
      {line.slice(0, at)}
      <mark>{mark}</mark>
      {line.slice(at + mark.length)}
    </>
  );
}

function Code({ piece: { text, line, mark, label, numbers } }: Shown<CodePiece>) {
  const lines = text.replace(/^\n+|\s+$/g, "").split("\n");
  const marks = [mark ?? []].flat().map(String);
  const numbered = numbers ?? (line !== undefined && lines.length > 1);
  return (
    <div className="vis-code">
      <Caption text={label} />
      <pre>
        {lines.map((words, n) => (
          <span key={n} className={names("vis-line", line === n + 1 && "here")}>
            {numbered && <i>{n + 1}</i>}
            <code>{line === undefined || line === n + 1 ? marked(words, marks) : words}</code>
          </span>
        ))}
      </pre>
    </div>
  );
}

const Nothing = () => <p className="vis-none">empty</p>;

function Table({ piece: { rows, head, on, label } }: Shown<TablePiece>) {
  const lit = indexes(on);
  return (
    <div className="vis-table">
      <Caption text={label} />
      <table>
        {head && (
          <thead>
            <tr>
              {head.map((text, n) => (
                <th key={n}>
                  <Words text={String(text)} />
                </th>
              ))}
            </tr>
          </thead>
        )}
        <tbody>
          {rows.map((row, n) => (
            <tr key={n} className={names(lit.includes(n) && "on")}>
              {row.map((cell, at) => {
                const own = typeof cell === "object" ? cell : { text: cell };
                return (
                  <td key={at} className={names(own.on && "on")} data-tone={toneOf(own.tone) || undefined}>
                    <Words text={String(own.text ?? "")} />
                  </td>
                );
              })}
            </tr>
          ))}
        </tbody>
      </table>
      {rows.length === 0 && <Nothing />}
    </div>
  );
}

function Stack({ piece: { items, label = "Stack" } }: Shown<StackPiece>) {
  return (
    <div className="vis-stack">
      <Caption text={label} />
      {items.length === 0 && <Nothing />}
      {[...items].reverse().map((text, n) => (
        <span key={items.length - n} className={names("vis-frame", n === 0 && "top")}>
          <Words text={text} />
        </span>
      ))}
    </div>
  );
}

function Markup({ piece: { text } }: Shown<WordsPiece>) {
  const html = useMemo(() => cleanMarkup(text), [text]);
  return <div className="vis-markup" dangerouslySetInnerHTML={{ __html: html }} />;
}

const Text = ({ piece: { text } }: Shown<WordsPiece>) => (
  <p className="vis-text">
    <Words text={text} />
  </p>
);

const Group = ({ piece: { kind, title, pieces }, tall }: Shown<GroupPiece>) => (
  <div className={`vis-${kind}`}>
    <Caption text={title} />
    <Pieces pieces={pieces} tall={tall} />
  </div>
);

const KINDS = { plot: Plot, graph: Graph, tree: Tree, tape: Tape, code: Code, table: Table, stack: Stack, markup: Markup, text: Text, box: Group, row: Group, column: Group };

export const Pieces = memo(function Pieces({ pieces, tall }: { pieces: Piece[]; tall: boolean }) {
  return pieces.map((piece, n) => {
    const Kind = KINDS[piece.kind] as (shown: Shown<Piece>) => JSX.Element;
    return <Kind key={`${n} ${piece.kind}`} piece={piece} tall={tall} />;
  });
});
