import { Fragment, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from "react";

import { detailLines, groupsOf, markCount, shortWords, stateOf, tally, testsOf, type Group } from "../courseMap";
import type { MapLook } from "../prefs";
import { Line } from "../surface/Rich";
import type { CourseMap, MapItem } from "../types";
import { materialTitle } from "../words";
import { Part } from "./Margin";

type Props = {
  map: CourseMap;
  look: MapLook;
  onTarget: (target: string) => void;
  onRead: (path: string) => void;
};

function Glyph({ item }: { item: MapItem }) {
  const state = stateOf(item.evidence);
  return <span className={`map-glyph ${state}${item.evidence.due ? " due" : ""}`} aria-hidden="true" />;
}

function End({ item }: { item: MapItem }) {
  return (
    <span className="map-end">
      {item.evidence.due && <span className="map-due">due</span>}
      {shortWords(item.evidence)}
    </span>
  );
}

function Links({ label, ids, byId, onPick }: { label: string; ids: string[]; byId: Map<string, MapItem>; onPick: (id: string) => void }) {
  if (ids.length === 0) return null;
  return (
    <p className="map-links">
      <span className="map-link-label">{label}</span>
      {ids.map((id, at) => {
        const item = byId.get(id);
        return (
          <Fragment key={id}>
            {item ? (
              <button type="button" className="map-link" data-drive={`map-link-${id}`} onClick={() => onPick(id)}>
                <Line text={item.title} />
              </button>
            ) : (
              <span className="map-link quiet">{id}, not in this test</span>
            )}
            {item && <span className="map-link-word"> {shortWords(item.evidence)}</span>}
            {at < ids.length - 1 ? <span className="map-link-sep">; </span> : null}
          </Fragment>
        );
      })}
    </p>
  );
}

function Detail({ item, byId, onPick, onRead }: { item: MapItem; byId: Map<string, MapItem>; onPick: (id: string) => void; onRead: (path: string) => void }) {
  const where = item.file ? `${materialTitle(item.file.replace(/^.*\//, ""))}${item.anchor_start ? `, lines ${item.anchor_start}–${item.anchor_end ?? item.anchor_start}` : ""}` : null;
  return (
    <div className="map-detail" data-drive={`map-detail-${item.id}`}>
      {detailLines(item.evidence).map((line) => (
        <p key={line} className="map-fact">
          {line}
        </p>
      ))}
      {item.evidence.note && <p className="map-note">What broke last time: {item.evidence.note}</p>}
      <Links label="Uses" ids={item.uses} byId={byId} onPick={onPick} />
      <Links label="Used later by" ids={item.used_by} byId={byId} onPick={onPick} />
      {where && item.file && (
        <p className="map-where">
          {where}
          <button type="button" className="mg-act" data-drive={`map-read-${item.id}`} onClick={() => onRead(item.file!)}>
            Read it
          </button>
        </p>
      )}
    </div>
  );
}

function ItemRow({ item, open, onPick, children }: { item: MapItem; open: boolean; onPick: (id: string) => void; children?: ReactNode }) {
  const quiet = ["new", "cut", "aside"].includes(stateOf(item.evidence));
  return (
    <div role="listitem" className={`map-item${open ? " open" : ""}`} data-item={item.id}>
      <button className={`mg-row mg-hit map-row${quiet ? " quiet" : ""}`} data-drive={`map-item-${item.id}`} data-row="" aria-expanded={open} onClick={() => onPick(item.id)}>
        <span className="mg-row-name">
          <Line text={item.title} />
        </span>
        <span className="mg-row-end">
          <End item={item} />
        </span>
      </button>
      {children}
    </div>
  );
}

function Outline({ groups, byId, open, look, onPick, onRead }: { groups: Group[]; byId: Map<string, MapItem>; open: string | null; look: MapLook; onPick: (id: string) => void; onRead: (path: string) => void }) {
  const body = useRef<HTMLDivElement>(null);
  const [shift, setShift] = useState<number | null>(null);
  const [top, setTop] = useState(0);
  useLayoutEffect(() => {
    if (look !== "beside") return;
    const element = body.current;
    if (!element) return;
    const measure = () => {
      const box = element.getBoundingClientRect();
      const outer = (element.parentElement ?? element).getBoundingClientRect();
      const rem = parseFloat(getComputedStyle(document.documentElement).fontSize) || 17;
      const cut = Math.max(0, 17.4 * rem - (window.innerWidth - outer.right));
      setShift(cut <= Math.min(7 * rem, outer.width - 22 * rem) ? cut : null);
      const row = open ? element.querySelector<HTMLElement>(`[data-item="${CSS.escape(open)}"]`) : null;
      setTop(row ? row.getBoundingClientRect().top - box.top : 0);
    };
    measure();
    const watch = new ResizeObserver(measure);
    watch.observe(element);
    window.addEventListener("resize", measure);
    return () => {
      watch.disconnect();
      window.removeEventListener("resize", measure);
    };
  }, [look, open]);
  const beside = look === "beside" && shift !== null;
  const shown = open ? byId.get(open) : null;
  return (
    <div className={`map-outline${beside ? " with-beside" : ""}`} ref={body} style={beside && shift ? { marginRight: shift } : undefined}>
      {groups.map((group) => (
        <Part key={group.id} head={group.head ?? undefined} group className="map-group">
          <p className="map-group-title">
            <Line text={group.title} />
          </p>
          <div role="list">
            {group.items.map((item) => (
              <ItemRow key={item.id} item={item} open={open === item.id} onPick={onPick}>
                {open === item.id && !beside && <Detail item={item} byId={byId} onPick={onPick} onRead={onRead} />}
              </ItemRow>
            ))}
          </div>
        </Part>
      ))}
      {beside && shown && (
        <aside className="map-beside" style={{ top }} aria-label={`About ${shown.title}`}>
          <p className="map-beside-title">
            <Line text={shown.title} />
          </p>
          <Detail item={shown} byId={byId} onPick={onPick} onRead={onRead} />
        </aside>
      )}
    </div>
  );
}

type Edge = { from: string; to: string; d: string };

function Web({ groups, byId, open, onPick, onRead }: { groups: Group[]; byId: Map<string, MapItem>; open: string | null; onPick: (id: string) => void; onRead: (path: string) => void }) {
  const box = useRef<HTMLDivElement>(null);
  const [edges, setEdges] = useState<Edge[]>([]);
  const [size, setSize] = useState({ w: 0, h: 0 });
  const near = useMemo(() => {
    const item = open ? byId.get(open) : null;
    return item ? new Set([item.id, ...item.uses, ...item.used_by]) : null;
  }, [open, byId]);
  useLayoutEffect(() => {
    const element = box.current;
    if (!element) return;
    const measure = () => {
      const frame = element.getBoundingClientRect();
      const at = new Map<string, DOMRect>();
      element.querySelectorAll<HTMLElement>("[data-node]").forEach((node) => at.set(node.dataset.node!, node.querySelector(".map-glyph")!.getBoundingClientRect()));
      const found: Edge[] = [];
      for (const [id, rect] of at) {
        for (const used of byId.get(id)?.uses ?? []) {
          const from = at.get(used);
          if (!from) continue;
          const x1 = from.left + from.width / 2 - frame.left;
          const y1 = from.top + from.height / 2 - frame.top;
          const x2 = rect.left + rect.width / 2 - frame.left;
          const y2 = rect.top + rect.height / 2 - frame.top;
          const same = Math.abs(x1 - x2) < 4;
          const bend = same ? Math.min(40, 12 + Math.abs(y2 - y1) / 4) : (x2 - x1) / 2;
          const d = same ? `M${x1},${y1} C${x1 - bend},${y1} ${x2 - bend},${y2} ${x2},${y2}` : `M${x1},${y1} C${x1 + bend},${y1} ${x2 - bend},${y2} ${x2},${y2}`;
          found.push({ from: used, to: id, d });
        }
      }
      setEdges(found);
      setSize({ w: frame.width, h: frame.height });
    };
    measure();
    const watch = new ResizeObserver(measure);
    watch.observe(element);
    return () => watch.disconnect();
  }, [groups, byId]);
  const shown = open ? byId.get(open) : null;
  return (
    <>
      <div className={`map-web${near ? " focused" : ""}`} ref={box} style={{ gridTemplateColumns: `repeat(${groups.length}, minmax(0, 1fr))` }}>
        <svg className="map-edges" width={size.w} height={size.h} aria-hidden="true">
          {edges.map((edge) => {
            const lit = open !== null && (edge.from === open || edge.to === open);
            return <path key={`${edge.from}>${edge.to}`} d={edge.d} className={lit ? "lit" : near ? "dim" : undefined} />;
          })}
        </svg>
        {groups.map((group) => (
          <div key={group.id} className="map-web-col" role="list" aria-label={group.title}>
            <p className="map-web-head">{group.head ?? group.title}</p>
            {group.items.map((item) => (
              <div key={item.id} role="listitem" data-node={item.id} className={`map-node${open === item.id ? " open" : ""}${near && !near.has(item.id) ? " dim" : ""}`}>
                <button type="button" className="map-node-act" data-drive={`map-item-${item.id}`} aria-expanded={open === item.id} title={shortWords(item.evidence)} onClick={() => onPick(item.id)}>
                  <Glyph item={item} />
                  <span className="map-node-name">
                    <Line text={item.title} />
                    {item.evidence.due && <span className="map-due map-node-due">Due</span>}
                  </span>
                </button>
              </div>
            ))}
          </div>
        ))}
      </div>
      <p className="map-key" aria-hidden="true">
        <span><span className="map-glyph passed" /> passed from a blank page</span>
        <span><span className="map-glyph practised" /> answered, not yet passed</span>
        <span><span className="map-glyph missed" /> not right yet</span>
        <span><span className="map-glyph shown" /> shown, not asked</span>
        <span><span className="map-glyph new" /> not started</span>
      </p>
      {shown && (
        <div className="map-web-detail">
          <p className="map-beside-title">
            <Line text={shown.title} />
            <span className="map-web-word"> {shortWords(shown.evidence)}</span>
          </p>
          <Detail item={shown} byId={byId} onPick={onPick} onRead={onRead} />
        </div>
      )}
    </>
  );
}

export function CourseMapParts({ map, look, onTarget, onRead }: Props) {
  const [open, setOpen] = useState<string | null>(null);
  const [testOpen, setTestOpen] = useState<string | null>(null);
  const byId = useMemo(() => new Map(map.items.map((item) => [item.id, item])), [map]);
  const groups = useMemo(() => groupsOf(map), [map]);
  const counts = useMemo(() => tally(map), [map]);
  const tests = useMemo(() => testsOf(map), [map]);
  const pick = (id: string) => setOpen((was) => (was === id && look !== "web" ? null : id));
  const others = map.targets.filter((t) => t.target !== map.target);
  const name = map.label ?? map.target;
  return (
    <>
      <Part head="Your work" className={`mg-work map-work look-${look}`}>
        <p className="mg-cue map-summary">
          {`${name}: ${counts.items} ${counts.items === 1 ? "idea" : "ideas"} in the material for it. `}
          {counts.passed > 0 ? `${counts.passed} passed from a blank page` : "None passed from a blank page yet"}
          {counts.due > 0 ? `, ${counts.due} due today` : ""}
          {counts.untouched > 0 ? `, ${counts.untouched} not started.` : "."}
        </p>
        {others.length > 0 && (
          <p className="mg-controls map-targets">
            {others.map((t) => (
              <button key={t.target} className="mg-act" data-drive={`map-target-${t.target}`} onClick={() => onTarget(t.target)}>
                {t.label ?? t.target}
              </button>
            ))}
          </p>
        )}
      </Part>
      {look === "web" ? (
        <Part className="map-web-part">
          <Web groups={groups} byId={byId} open={open} onPick={pick} onRead={onRead} />
        </Part>
      ) : (
        <Outline groups={groups} byId={byId} open={open} look={look} onPick={pick} onRead={onRead} />
      )}
      {tests.length > 0 && (
        <Part head="Tests" className="map-tests">
          <div role="list">
            {tests.map((run) => {
              const key = `${run.test}@${run.day}`;
              const shown = testOpen === key;
              return (
                <div key={key} role="listitem">
                  <button className="mg-row mg-hit" data-drive={`map-test-${run.test}`} aria-expanded={shown} onClick={() => setTestOpen(shown ? null : key)}>
                    <span className="mg-row-name">{run.test}</span>
                    <span className="mg-row-end">{markCount(run.marks)}</span>
                  </button>
                  {shown && (
                    <div className="map-detail">
                      {run.marks.map(({ item, mark }) => (
                        <p key={item.id} className="map-fact">
                          <button type="button" className="map-link" onClick={() => setOpen(item.id)}>
                            <Line text={item.title} />
                          </button>
                          : {mark}
                        </p>
                      ))}
                    </div>
                  )}
                </div>
              );
            })}
          </div>
        </Part>
      )}
      {map.cuts.length > 0 && (
        <Part head="Cut" className="map-cuts">
          <div role="list">
            {map.cuts.map((cut) => (
              <div key={cut.ref} role="listitem" className="mg-row map-cut">
                <span className="mg-row-name">
                  {cut.title ? (cut.title.includes("/") ? materialTitle(cut.title.replace(/^.*\//, "")) : <Line text={cut.title} />) : cut.ref}
                  {cut.reason && <span className="map-cut-why">{cut.reason}</span>}
                </span>
                <span className="mg-row-end">{cut.agreed ? "agreed" : "not agreed yet"}</span>
              </div>
            ))}
          </div>
        </Part>
      )}
    </>
  );
}
