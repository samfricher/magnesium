import { memo, useEffect, useLayoutEffect, useMemo, useRef, useState, type CSSProperties, type ReactNode, type RefObject } from "react";

import { renderInline } from "../render";
import { cleanMarkup } from "./markup";
import {
  apart,
  areaPath,
  cellsShown,
  drawEdge,
  drawLoop,
  letters,
  linePath,
  placeNodes,
  placeTags,
  placeTree,
  scaled,
  tickWords,
  ticksOf,
  toneOf,
  TREE_LETTER,
  TREE_ROW,
  type Branch,
  type CodePiece,
  type GraphEdge,
  type GraphPiece,
  type Layer,
  type Piece,
  type Place,
  type PlotPiece,
  type StackPiece,
  type TablePiece,
  type TapePiece,
  type TreePiece,
} from "./shape";

export const Words = memo(function Words({ text, className, style }: { text: string; className?: string; style?: CSSProperties }) {
  const html = useMemo(() => renderInline(text), [text]);
  return <span className={className ? `vis-words ${className}` : "vis-words"} style={style} dangerouslySetInnerHTML={{ __html: html }} />;
});

function useWidth(box: RefObject<HTMLElement | null>): number {
  const [width, setWidth] = useState(0);
  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    const read = () => el.clientWidth > 0 && setWidth(el.clientWidth);
    read();
    const watch = new ResizeObserver(read);
    watch.observe(el);
    return () => watch.disconnect();
  }, []);
  return width;
}

const LETTER = 7;
const TAGS_AT_MOST = 40;
const plain = (value: number, [low, high]: [number, number]) => {
  const places = Math.min(8, Math.max(0, 2 - Math.floor(Math.log10(high - low || 1))));
  return value.toFixed(places).replace(/^-(?=0(\.0*)?$)/, "").replace("-", "−");
};

type Series = { layer: Layer; tone: string };

function toned(layers: Layer[]): Series[] {
  const given = new Map<string, string>();
  const isLine = (layer: Layer) => ["curve", "path", "bars"].includes(layer.layer);
  const crowd = layers.filter((layer) => isLine(layer) && !layer.tone && !layer.label).length > 3;
  const rest = layers.some((layer) => isLine(layer) && layer.label) ? "quiet" : "main";
  let last = "main";
  const lines = layers.map((layer, n) => {
    if (!isLine(layer)) return "";
    if (layer.tone) return toneOf(layer.tone) || "main";
    if (!layer.label && crowd) return rest;
    const key = layer.label || String(n);
    if (!given.has(key)) given.set(key, toneOf(undefined, given.size) || "quiet");
    return given.get(key)!;
  });
  const curves = lines.filter((_, n) => layers[n].layer === "curve");
  return layers.map((layer, n) => {
    if (lines[n]) {
      last = lines[n];
      return { layer, tone: lines[n] };
    }
    const under = (layer as Layer & { under?: number }).under;
    if (layer.layer === "area") return { layer, tone: toneOf(layer.tone) || (typeof under === "number" ? curves[under] : undefined) || last };
    return { layer, tone: toneOf(layer.tone) || (layer.layer === "point" ? last : "line") };
  });
}

function Plot({ piece, tall }: { piece: PlotPiece; tall: boolean }) {
  const box = useRef<HTMLDivElement>(null);
  const width = useWidth(box);
  const [over, setOver] = useState<number | null>(null);
  const series = useMemo(() => toned(piece.layers), [piece]);
  const keyed = ({ layer }: Series) => Boolean(layer.label) && ["curve", "path", "bars", "area"].includes(layer.layer);
  const shared = ({ layer }: Series) => layer.layer === "point" && Boolean(layer.label) && series.some((other) => other.layer !== layer && other.layer.label === layer.label && (keyed(other) || other.layer.layer === "point"));
  const named = series.filter((each, n) => {
    const { layer, tone } = each;
    if (shared(each)) return !series.some((other, at) => other.layer.label === layer.label && (keyed(other) || (at < n && other.layer.layer === "point" && other.tone === tone)));
    return keyed(each) && series.findIndex((other) => other.layer.label === layer.label && other.layer.layer === layer.layer && other.tone === tone) === n;
  });
  const uprights = series.filter(({ layer }) => layer.layer === "vline" && typeof layer.x === "number");

  const given = typeof piece.height === "number" ? Math.min(520, Math.max(90, piece.height)) : 0;
  const body = given || Math.round(tall ? Math.min(460, Math.max(220, width * 0.56)) : Math.min(230, Math.max(150, width * 0.4)));
  const ys = piece.ylabel !== undefined || piece.y[0] < 0 ? ticksOf(piece.y[0], piece.y[1], Math.max(2, Math.round(body / 55))) : [];
  const yWords = tickWords(ys);
  const left = ys.length > 0 ? Math.max(...yWords.map((each) => each.length)) * LETTER + 10 : 6;
  const right = 10;
  const x = scaled(piece.x[0], piece.x[1], left, width - right);

  const shownUprights = uprights.filter(({ layer }) => layer.x! >= piece.x[0] && layer.x! <= piece.x[1]);
  const flags = shownUprights
    .filter(({ layer }) => layer.label)
    .map(({ layer }) => {
      const wide = letters(layer.label!) * LETTER + 8;
      const line = x(layer.x!);
      const flipped = line + wide > width - 2 && line - wide > 0;
      return { layer, line, wide, flipped, at: flipped ? line - wide : line };
    })
    .sort((a, b) => a.at - b.at);
  const first = piece.ylabel ? [{ at: 0, wide: letters(piece.ylabel) * LETTER + 8 }] : [];
  const everyRow = apart([...first, ...flags.map(({ at, wide }) => ({ at, wide }))], 6);
  const rows = everyRow.slice(first.length);
  const top = 8 + (everyRow.length > 0 ? (Math.max(...everyRow) + 1) * 19 : 0);
  const y = scaled(piece.y[0], piece.y[1], top + body, top);
  const base = piece.y[0] <= 0 && piece.y[1] >= 0 ? y(0) : top + body;
  const custom = Array.isArray(piece.ticks);
  const marks = custom ? piece.ticks!.map((each): [number, string] => (Array.isArray(each) ? [Number(each[0]), String(each[1])] : [Number(each), String(Number(each))])).filter(([at]) => at >= piece.x[0] && at <= piece.x[1]) : [];
  const xs = custom ? marks.map(([at]) => at) : ticksOf(piece.x[0], piece.x[1], Math.max(3, Math.round(width / 68)));
  const xWords = custom ? marks.map(([, words]) => words) : tickWords(xs);
  const foot = top + body;
  const height = foot + 20 + (piece.xlabel ? 19 : 0);
  const field = { x: left - 3, y: top - 3, width: Math.max(0, width - right - left + 6), height: body + 6, viewBox: `${left - 3} ${top - 3} ${Math.max(1, width - right - left + 6)} ${body + 6}`, overflow: "hidden" };

  const spots = series.filter((each) => each.layer.layer === "point" && each.layer.label && !shared(each) && inside(each.layer, piece)).slice(0, TAGS_AT_MOST);
  const tags = placeTags(
    spots.map(({ layer }) => ({ x: x(layer.x!), y: y(layer.y!), wide: letters(layer.label!) * (LETTER - 0.4) + 4 })),
    flags.map(({ at, wide }, n) => ({ left: at, top: 4 + rows[n] * 19, wide, tall: 18 })),
    { width, top, foot },
    18,
  );

  const curves = series.filter(({ layer }) => layer.layer === "curve" || layer.layer === "bars");
  const read = over === null ? [] : curves.flatMap(({ layer, tone }) => {
    const points = (layer.points ?? []) as [number, number | null][];
    if (points.length === 0) return [];
    let best = points[0];
    for (const point of points) if (Math.abs(point[0] - over) < Math.abs(best[0] - over)) best = point;
    const step = points.length > 1 ? Math.abs(points[1][0] - points[0][0]) : 1;
    return best[1] === null || Math.abs(best[0] - over) > step || best[1] < piece.y[0] || best[1] > piece.y[1] ? [] : [{ x: best[0], y: best[1], tone, label: layer.label }];
  });
  const lined = read.length > 0 ? read[0].x : null;

  const onMove = (event: React.PointerEvent) => {
    if (!box.current || event.pointerType === "touch") return;
    const at = event.clientX - box.current.getBoundingClientRect().left;
    setOver(at < left || at > width - right ? null : piece.x[0] + ((at - left) / (width - left - right)) * (piece.x[1] - piece.x[0]));
  };

  return (
    <div className="vis-plot">
      {named.length > 0 && (
        <p className="vis-legend">
          {named.map(({ layer, tone }, n) => (
            <span key={n} className="vis-key">
              <i className={`vis-swatch ${layer.layer === "area" ? "area" : layer.layer === "bars" ? "bar" : layer.layer === "point" ? "dot" : "stroke"}${layer.dashed ? " dashed" : ""}`} data-tone={tone} />
              <Words text={layer.label!} />
            </span>
          ))}
        </p>
      )}
      <div className="vis-canvas" ref={box} style={{ height }} onPointerMove={curves.length > 0 ? onMove : undefined} onPointerLeave={() => setOver(null)}>
        {width > 0 && (
          <>
            <svg width={width} height={height} aria-hidden="true">
              {ys.map((each) => (
                <line key={each} className="vis-grid" x1={left} x2={width - right} y1={y(each)} y2={y(each)} />
              ))}
              <svg {...field}>
                {series.map(({ layer, tone }, n) =>
                  layer.layer === "area" ? (
                    <path key={n} className="vis-area" data-tone={tone} d={areaPath(layer.points ?? [], x, y)} />
                  ) : layer.layer === "bars" ? (
                    <Bars key={n} layer={layer} tone={tone} x={x} y={y} base={base} />
                  ) : null,
                )}
              </svg>
              <line className="vis-axis" x1={left} x2={width - right} y1={base} y2={base} />
              {xs.map((each, n) => (
                <line key={n} className="vis-axis" x1={x(each)} x2={x(each)} y1={foot} y2={foot + 4} />
              ))}
              {shownUprights.map(({ layer, tone }, n) => {
                const row = layer.label ? rows[flags.findIndex((flag) => flag.layer === layer)] : 0;
                return <line key={n} className={`vis-upright${layer.dashed === false ? "" : " dashed"}`} data-tone={tone} x1={x(layer.x!)} x2={x(layer.x!)} y1={layer.label ? 8 + row * 19 : top} y2={foot} />;
              })}
              {series.map(({ layer, tone }, n) =>
                layer.layer === "hline" && typeof layer.y === "number" && layer.y >= piece.y[0] && layer.y <= piece.y[1] ? (
                  <line key={n} className={`vis-upright${layer.dashed === false ? "" : " dashed"}`} data-tone={tone} x1={left} x2={width - right} y1={y(layer.y)} y2={y(layer.y)} />
                ) : null,
              )}
              <svg {...field}>
                {series.map(({ layer, tone }, n) => (layer.layer === "curve" || layer.layer === "path" ? <path key={n} className={`vis-curve${layer.dashed ? " dashed" : ""}`} data-tone={tone} d={linePath(layer.points ?? [], x, y, foot, top)} /> : null))}
              </svg>
              {lined !== null && <line className="vis-cross" x1={x(lined)} x2={x(lined)} y1={top} y2={foot} />}
              {tags.map((tag, n) => (tag.led ? <line key={n} className="vis-lead" x1={x(spots[n].layer.x!)} x2={x(spots[n].layer.x!)} y1={y(spots[n].layer.y!) - 6} y2={tag.top + 4} /> : null))}
              {series.map(({ layer, tone }, n) => (layer.layer === "point" && inside(layer, piece) ? <circle key={n} className="vis-point" data-tone={tone} cx={x(layer.x!)} cy={y(layer.y!)} r={4.5} /> : null))}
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
              <span key={n} className="vis-tick x" style={{ left: x(each), top: foot + 5 }}>
                {custom ? <Words text={xWords[n]} /> : xWords[n]}
              </span>
            ))}
            {piece.xlabel && <Words className="vis-axis-name" text={piece.xlabel} style={{ left: (left + width - right) / 2, top: foot + 22 }} />}
            {piece.ylabel && <Words className="vis-axis-name y" text={piece.ylabel} style={{ left: 0, top: 2 }} />}
            {flags.map(({ layer, line, flipped }, n) => (
              <Words key={n} className={`vis-flag${flipped ? " flipped" : ""}`} text={layer.label!} style={flipped ? { right: width - line + 5, top: 4 + rows[n] * 19 } : { left: line + 5, top: 4 + rows[n] * 19 }} />
            ))}
            {series.map(({ layer }, n) => {
              if (!layer.label) return null;
              if (layer.layer === "hline" && typeof layer.y === "number" && layer.y >= piece.y[0] && layer.y <= piece.y[1]) return <Words key={n} className="vis-flag flipped" text={layer.label} style={{ right: right + 2, top: y(layer.y) - 19 }} />;
              if (!inside(layer, piece)) return null;
              if (layer.layer === "note") return <Words key={n} className="vis-note" text={layer.label} style={{ left: x(layer.x!), top: y(layer.y!) }} />;
              return null;
            })}
            {tags.map((tag, n) => {
              const at = x(spots[n].layer.x!);
              return <Words key={n} className="vis-flag" text={spots[n].layer.label!} style={{ ...(tag.left < at ? { right: width - at + 7 } : { left: at + 7 }), top: tag.top }} />;
            })}
            {read.length > 0 && (
              <div className={`vis-read${x(lined!) > width * 0.6 ? " late" : ""}`} style={x(lined!) > width * 0.6 ? { right: width - x(lined!) + 9, top } : { left: x(lined!) + 9, top }}>
                <span className="vis-read-x">{plain(read[0].x, piece.x)}</span>
                {read.map((each, n) => (
                  <span key={n}>
                    {read.length > 1 && <i className="vis-swatch stroke" data-tone={each.tone} />}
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

const inside = (layer: Layer, piece: PlotPiece) => typeof layer.x === "number" && typeof layer.y === "number" && layer.x >= piece.x[0] && layer.x <= piece.x[1] && layer.y >= piece.y[0] && layer.y <= piece.y[1];

function Bars({ layer, tone, x, y, base }: { layer: Layer; tone: string; x: (value: number) => number; y: (value: number) => number; base: number }) {
  const points = (layer.points ?? []) as [number, number, unknown?][];
  let gap = 1;
  for (let n = 1; n < points.length; n++) gap = Math.min(gap, Math.abs(points[n][0] - points[n - 1][0]) || gap);
  const wide = Math.max(1, Math.min(64, (x(gap) - x(0)) * 0.82, x(gap) - x(0) - 2));
  const paths = new Map<string, string>();
  for (const [at, value, own] of points) {
    const held = toneOf(own) || tone;
    const tip = y(value);
    const round = Math.min(3, wide / 2, Math.abs(base - tip));
    const down = tip > base ? -1 : 1;
    const l = x(at) - wide / 2;
    const path = `M${l.toFixed(2)} ${base.toFixed(2)}V${(tip + down * round).toFixed(2)}q0 ${-down * round} ${round} ${-down * round}h${(wide - 2 * round).toFixed(2)}q${round} 0 ${round} ${down * round}V${base.toFixed(2)}Z`;
    paths.set(held, (paths.get(held) ?? "") + path);
  }
  return (
    <>
      {[...paths].map(([held, path]) => (
        <path key={held} className="vis-bar" data-tone={held} d={path} />
      ))}
    </>
  );
}

type Grown = { id: string; place: Place; half: number; tall: number };
const reach = (node: Grown, dx: number, dy: number): number => {
  const long = Math.hypot(dx, dy) || 1;
  const across = Math.abs(dx / long);
  const down = Math.abs(dy / long);
  if (node.half - node.tall < 2) return node.half;
  const flat = node.half - node.tall;
  if (across * node.tall < down * flat) return node.tall / down;
  return Math.min(node.half / across, flat * across + Math.sqrt(Math.max(0, node.tall ** 2 - (flat * down) ** 2)));
};

function merged(edges: GraphEdge[], directed: boolean): GraphEdge[] {
  const out = new Map<string, GraphEdge>();
  for (const edge of edges) {
    const key = directed || edge.from <= edge.to ? `${edge.from} ${edge.to}` : `${edge.to} ${edge.from}`;
    const was = out.get(key);
    if (!was) out.set(key, { ...edge });
    else {
      was.label = [was.label, edge.label].filter(Boolean).join(", ");
      was.on = was.on || edge.on;
      was.tone = was.tone ?? edge.tone;
    }
  }
  return [...out.values()];
}

function Graph({ piece, tall }: { piece: GraphPiece; tall: boolean }) {
  const box = useRef<HTMLDivElement>(null);
  const width = useWidth(box);
  const directed = piece.directed !== false;
  const places = useMemo(() => placeNodes(piece), [piece]);
  const edges = useMemo(() => merged(piece.edges, directed), [piece, directed]);
  const spots = [...places.values()];
  const low = { x: Math.min(...spots.map((each) => each.x)), y: Math.min(...spots.map((each) => each.y)) };
  const span = { x: Math.max(...spots.map((each) => each.x)) - low.x, y: Math.max(...spots.map((each) => each.y)) - low.y };
  let nearest = Infinity;
  for (let a = 0; a < Math.min(spots.length, 120); a++) for (let b = a + 1; b < Math.min(spots.length, 120); b++) nearest = Math.min(nearest, Math.hypot(spots[a].x - spots[b].x, spots[a].y - spots[b].y) || Infinity);
  const halves = new Map(piece.nodes.map((node) => [node.id, Math.max(19, letters(node.label) * 4.3 + 11)]));
  const widest = Math.max(19, ...halves.values());
  const edgeWords = Math.max(0, ...edges.map((edge) => letters(edge.label ?? "") * LETTER));
  const wanted = Math.max(tall ? 104 : 84, widest * 2 + 26, edgeWords + widest * 2 + 18) / (Number.isFinite(nearest) ? nearest : 1);
  const begun = piece.nodes.some((node) => node.start);
  const pad = { left: widest + (begun ? 30 : 8), right: widest + 8 };
  const room = Math.max(0, width - pad.left - pad.right);
  const least = Math.max(widest * 2 + 14, edgeWords + widest * 2 + 10) / (Number.isFinite(nearest) ? nearest : 1);
  const smallest = Math.min(480, Math.ceil(span.x * Math.min(least, wanted) + pad.left + pad.right));
  const tight = span.x > 0 ? Math.max(least, room / span.x) : wanted;
  const unit = { x: Math.min(wanted, tight), y: Math.min(wanted, 96 / (Number.isFinite(nearest) ? nearest : 1)) };
  const drawnWide = Math.max(width, span.x * unit.x + pad.left + pad.right);
  const shift = (drawnWide - span.x * unit.x - pad.left - pad.right) / 2;
  const below = (id: string) => span.y > 0 && places.get(id)!.y - low.y > span.y / 2 + 1e-9;
  const pairs = new Set(edges.map((edge) => `${edge.from} ${edge.to}`));
  const layOut = (up: number) => {
    const grown = new Map<string, Grown>(piece.nodes.map((node) => {
      const spot = places.get(node.id)!;
      return [node.id, { id: node.id, half: halves.get(node.id)!, tall: 19, place: { x: shift + pad.left + (spot.x - low.x) * unit.x, y: up + (spot.y - low.y) * unit.y } }];
    }));
    return { grown, lines: edges.map((edge) => lineOf(edge, grown)) };
  };
  const lineOf = (edge: GraphEdge, grown: Map<string, Grown>) => {
    const from = grown.get(edge.from)!;
    const to = grown.get(edge.to)!;
    if (edge.from === edge.to) return drawLoop(from.place, from.tall + (directed ? 2 : 0), below(edge.from) ? -1 : 1);
    const dx = to.place.x - from.place.x;
    const dy = to.place.y - from.place.y;
    const long = Math.hypot(dx, dy) || 1;
    const crossed = [...grown.values()].some((node) => {
      if (node.id === edge.from || node.id === edge.to) return false;
      const along = ((node.place.x - from.place.x) * dx + (node.place.y - from.place.y) * dy) / long;
      const off = Math.abs((node.place.x - from.place.x) * dy - (node.place.y - from.place.y) * dx) / long;
      return along > 0 && along < long && off < node.tall + 4;
    });
    const bend = directed && pairs.has(`${edge.to} ${edge.from}`) ? 15 : crossed ? 34 : 0;
    return drawEdge(from.place, to.place, reach(from, dx, dy), reach(to, dx, dy) + (directed ? 3 : 0), bend);
  };
  const loose = layOut(0);
  const tops = [...[...loose.grown.values()].map((node) => node.place.y - node.tall), ...loose.lines.map((line, n) => line.words.y - (edges[n].label ? 11 : 0))];
  const bottoms = [...piece.nodes.map((node) => loose.grown.get(node.id)!.place.y + (node.note ? 38 : 19)), ...loose.lines.map((line, n) => line.words.y + (edges[n].label ? 11 : 0))];
  const up = 5 - Math.min(...tops);
  const height = Math.max(...bottoms) + up + 5;
  const { grown, lines } = layOut(up);
  return (
    <div className="vis-graph" ref={box} style={{ height, "--wide": `${smallest}px` } as CSSProperties}>
      {width > 0 && (
        <div className="vis-canvas" style={{ width: drawnWide, height }}>
          <svg width={drawnWide} height={height} aria-hidden="true">
            {edges.map((edge, n) => (
              <g key={`${edge.from} ${edge.to}`} className={`vis-edge${edge.on ? " on" : ""}${edge.dashed ? " dashed" : ""}`} data-tone={toneOf(edge.tone) || undefined}>
                <path d={lines[n].path} />
                {directed && <path className="tip" d="M0.5 0L-8 4V-4Z" transform={`translate(${lines[n].tip.x.toFixed(2)} ${lines[n].tip.y.toFixed(2)}) rotate(${lines[n].tip.turn.toFixed(1)})`} />}
              </g>
            ))}
            {piece.nodes.map((node) => {
              const { place, half, tall } = grown.get(node.id)!;
              return (
                <g key={node.id} className={`vis-node${node.on ? " on" : ""}${node.dashed ? " dashed" : ""}`} data-tone={toneOf(node.tone) || undefined}>
                  {node.start && <path className="begin" d={`M${place.x - half - 24} ${place.y}H${place.x - half - 8}`} />}
                  {node.start && <path className="tip" d="M0 0L-8 4V-4Z" transform={`translate(${place.x - half - 2} ${place.y})`} />}
                  <rect x={place.x - half} y={place.y - tall} width={half * 2} height={tall * 2} rx={tall} />
                  {node.accept && <rect className="inner" x={place.x - half + 3.5} y={place.y - tall + 3.5} width={half * 2 - 7} height={tall * 2 - 7} rx={tall - 3.5} />}
                </g>
              );
            })}
          </svg>
          {edges.map((edge, n) => edge.label && <Words key={`${edge.from} ${edge.to}`} className={`vis-edge-words${edge.on ? " on" : ""}`} text={edge.label} style={{ left: lines[n].words.x, top: lines[n].words.y }} />)}
          {piece.nodes.map((node) => {
            const { place } = grown.get(node.id)!;
            return <Words key={node.id} className={`vis-node-words${node.on ? " on" : ""}`} text={node.label} style={{ left: place.x, top: place.y }} />;
          })}
          {piece.nodes.map((node) => node.note && <Words key={node.id} className="vis-node-note" text={node.note} style={{ left: grown.get(node.id)!.place.x, top: grown.get(node.id)!.place.y + 21 }} />)}
        </div>
      )}
    </div>
  );
}

function Tree({ piece }: { piece: TreePiece }) {
  const box = useRef<HTMLDivElement>(null);
  const width = useWidth(box);
  const { leaves, width: wide, depth } = useMemo(() => placeTree(piece.root), [piece]);
  const noted = leaves.some(({ branch }) => branch.note);
  const row = TREE_ROW + (noted ? 14 : 0);
  const height = depth * row + 34 + (noted ? 14 : 0);
  const shift = Math.max(0, (width - wide) / 2);
  return (
    <div className="vis-tree" ref={box} style={{ height, minWidth: Math.min(wide, 200) }}>
      <div className="vis-canvas" style={{ width: Math.max(width, wide), height }}>
        <svg width={Math.max(width, wide)} height={height} aria-hidden="true">
          {leaves.map((leaf, n) => {
            if (leaf.parent < 0) return null;
            const above = leaves[leaf.parent];
            const from = { x: shift + above.x, y: above.y * row + 29 + (above.branch.note ? 13 : 0) };
            return <line key={n} className={leaf.branch.on ? "vis-limb on" : "vis-limb"} x1={from.x} y1={from.y} x2={shift + leaf.x} y2={leaf.y * row + 4} />;
          })}
        </svg>
        {leaves.map((leaf, n) => (
          <Words key={n} className={`vis-leaf${leaf.branch.on ? " on" : ""}`} text={leaf.branch.label} style={{ left: shift + leaf.x, top: leaf.y * row + 17, ...toneStyle(leaf.branch) }} />
        ))}
        {leaves.map((leaf, n) => leaf.branch.note && <Words key={n} className="vis-node-note" text={leaf.branch.note} style={{ left: shift + leaf.x, top: leaf.y * row + 28 }} />)}
      </div>
    </div>
  );
}

const toneStyle = (branch: Branch): CSSProperties => {
  const tone = toneOf(branch.tone);
  return tone && tone !== "quiet" ? ({ "--tone": `var(--vis-${tone})` } as CSSProperties) : {};
};

const CELL = 31;
const indexes = (given: unknown): number[] => (Array.isArray(given) ? given.map(Number) : typeof given === "number" ? [given] : []);

function Tape({ piece }: { piece: TapePiece }) {
  const box = useRef<HTMLDivElement>(null);
  const width = useWidth(box);
  const widest = Math.max(1, ...piece.cells.map(letters));
  const cell = Math.max(CELL, widest * TREE_LETTER + 12);
  const room = Math.max(1, Math.floor((width - 2) / cell));
  const [first, last] = cellsShown(piece.cells.length, piece.head, room);
  const lit = indexes(piece.on);
  const headed = typeof piece.head === "number" && piece.head >= first && piece.head < last;
  return (
    <div className="vis-tape">
      {piece.label && <Words className="vis-caption" text={piece.label} />}
      <div ref={box} className="vis-strip">
        {width > 0 && (
          <>
            <div className={`vis-cells${first > 0 ? " more-before" : ""}${last < piece.cells.length ? " more-after" : ""}`}>
              {piece.cells.slice(first, last).map((text, n) => (
                <span key={first + n} className={`vis-cell${headed && first + n === piece.head ? " here" : ""}${lit.includes(first + n) ? " on" : ""}`} style={{ width: cell }}>
                  <Words text={text} />
                </span>
              ))}
            </div>
            {headed && (
              <div className="vis-head" style={{ transform: `translateX(${(piece.head! - first) * cell}px)`, width: cell }}>
                <svg width="12" height="8" aria-hidden="true">
                  <path d="M6 0L12 8H0Z" />
                </svg>
                {piece.state && <Words text={piece.state} />}
              </div>
            )}
          </>
        )}
      </div>
    </div>
  );
}

function marked(line: string, marks: string[]): ReactNode {
  for (const mark of marks) {
    const at = mark === "" ? -1 : line.indexOf(mark);
    if (at >= 0)
      return (
        <>
          {line.slice(0, at)}
          <mark>{mark}</mark>
          {line.slice(at + mark.length)}
        </>
      );
  }
  return line;
}

function Code({ piece }: { piece: CodePiece }) {
  const lines = piece.text.replace(/^\n+|\s+$/g, "").split("\n");
  const marks = (Array.isArray(piece.mark) ? piece.mark : piece.mark ? [piece.mark] : []).map(String);
  const numbered = piece.numbers ?? (typeof piece.line === "number" && lines.length > 1);
  return (
    <div className="vis-code">
      {piece.label && <Words className="vis-caption" text={piece.label} />}
      <pre>
        {lines.map((line, n) => (
          <span key={n} className={`vis-line${piece.line === n + 1 ? " here" : ""}`}>
            {numbered && <i>{n + 1}</i>}
            <code>{piece.line === undefined || piece.line === n + 1 ? marked(line, marks) : line}</code>
          </span>
        ))}
      </pre>
    </div>
  );
}

function Table({ piece }: { piece: TablePiece }) {
  const lit = indexes(piece.on);
  return (
    <div className="vis-table">
      {piece.label && <Words className="vis-caption" text={piece.label} />}
      <table>
        {Array.isArray(piece.head) && (
          <thead>
            <tr>
              {piece.head.map((text, n) => (
                <th key={n}>
                  <Words text={String(text)} />
                </th>
              ))}
            </tr>
          </thead>
        )}
        <tbody>
          {piece.rows.map((row, n) => (
            <tr key={n} className={lit.includes(n) ? "on" : undefined}>
              {row.map((cell, at) => {
                const own = typeof cell === "object" && cell !== null ? cell : { text: String(cell) };
                return (
                  <td key={at} className={own.on ? "on" : undefined} data-tone={toneOf(own.tone) || undefined}>
                    <Words text={String(own.text ?? "")} />
                  </td>
                );
              })}
            </tr>
          ))}
        </tbody>
      </table>
      {piece.rows.length === 0 && <p className="vis-none">empty</p>}
    </div>
  );
}

function Stack({ piece }: { piece: StackPiece }) {
  return (
    <div className="vis-stack">
      <Words className="vis-caption" text={piece.label ?? "Stack"} />
      {piece.items.length === 0 && <p className="vis-none">empty</p>}
      {[...piece.items].reverse().map((text, n) => (
        <span key={piece.items.length - n} className={`vis-frame${n === 0 ? " top" : ""}`}>
          <Words text={text} />
        </span>
      ))}
    </div>
  );
}

function Markup({ text }: { text: string }) {
  const html = useMemo(() => cleanMarkup(text), [text]);
  return <div className="vis-markup" dangerouslySetInnerHTML={{ __html: html }} />;
}

export function Pieces({ pieces, tall }: { pieces: Piece[]; tall: boolean }) {
  return (
    <>
      {pieces.map((piece, n) => (
        <One key={`${n} ${piece.kind}`} piece={piece} tall={tall} />
      ))}
    </>
  );
}

function One({ piece, tall }: { piece: Piece; tall: boolean }) {
  switch (piece.kind) {
    case "plot":
      return <Plot piece={piece} tall={tall} />;
    case "graph":
      return <Graph piece={piece} tall={tall} />;
    case "tree":
      return <Tree piece={piece} />;
    case "tape":
      return <Tape piece={piece} />;
    case "code":
      return <Code piece={piece} />;
    case "table":
      return <Table piece={piece} />;
    case "stack":
      return <Stack piece={piece} />;
    case "box":
      return (
        <section className="vis-box">
          {piece.title && <Words className="vis-caption" text={piece.title} />}
          <Pieces pieces={piece.pieces} tall={tall} />
        </section>
      );
    case "row":
      return (
        <div className="vis-row">
          <Pieces pieces={piece.pieces} tall={tall} />
        </div>
      );
    case "column":
      return (
        <div className="vis-column">
          <Pieces pieces={piece.pieces} tall={tall} />
        </div>
      );
    case "text":
      return (
        <p className="vis-text">
          <Words text={piece.text} />
        </p>
      );
    case "markup":
      return <Markup text={piece.text} />;
    default:
      return null;
  }
}

export function useHeld(box: RefObject<HTMLElement | null>, on: boolean, keep: (height: number) => void): void {
  useEffect(() => {
    const el = box.current;
    if (!el || !on) return;
    const watch = new ResizeObserver(() => {
      const { height } = el.getBoundingClientRect();
      if (height > 0) keep(height);
    });
    watch.observe(el);
    return () => watch.disconnect();
  }, [on]);
}
