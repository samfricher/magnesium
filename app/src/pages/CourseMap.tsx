import { Fragment, useMemo, useState, type ReactNode } from "react";

import { carriedBy, carryingWords, detailLines, earlierGroups, earlierGroupWords, earlierWords, errorRows, groupsOf, markCount, shortWords, slipLines, stateOf, sureLaterWords, surenessRow, tally, testsOf, type Group } from "../courseMap";
import { Line } from "../surface/Line";
import type { CourseMap, MapItem } from "../types";
import { materialTitle, shortDay } from "../words";
import { Part } from "./Margin";

type Props = {
  map: CourseMap;
  onTarget: (target: string) => void;
  onRead: (path: string) => void;
};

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

function Detail({ item, byId, carrier, onPick, onRead }: { item: MapItem; byId: Map<string, MapItem>; carrier: string | null; onPick: (id: string) => void; onRead: (path: string) => void }) {
  const where = item.file ? `${materialTitle(item.file.replace(/^.*\//, ""))}${item.anchor_start ? `, lines ${item.anchor_start}–${item.anchor_end ?? item.anchor_start}` : ""}` : null;
  return (
    <div className="map-detail" data-drive={`map-detail-${item.id}`}>
      {detailLines(item.evidence, undefined, carrier).map((line) => (
        <p key={line} className="map-fact">
          <Line text={line} />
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

function Outline({ groups, byId, open, carrierOf, onPick, onRead }: { groups: Group[]; byId: Map<string, MapItem>; open: string | null; carrierOf: (id: string) => string | null; onPick: (id: string) => void; onRead: (path: string) => void }) {
  return (
    <div className="map-outline">
      {groups.map((group) => (
        <Part key={group.id} head={group.head ?? undefined} group className="map-group">
          <p className="map-group-title">
            <Line text={group.title} />
          </p>
          <div role="list">
            {group.items.map((item) => (
              <ItemRow key={item.id} item={item} open={open === item.id} onPick={onPick}>
                {open === item.id && <Detail item={item} byId={byId} carrier={carrierOf(item.id)} onPick={onPick} onRead={onRead} />}
              </ItemRow>
            ))}
          </div>
        </Part>
      ))}
    </div>
  );
}

export function CourseMapParts({ map, onTarget, onRead }: Props) {
  const [open, setOpen] = useState<string | null>(null);
  const [testOpen, setTestOpen] = useState<string | null>(null);
  const [earlierOpen, setEarlierOpen] = useState(false);
  const byId = useMemo(() => new Map(map.items.map((item) => [item.id, item])), [map]);
  const groups = useMemo(() => groupsOf(map), [map]);
  const counts = useMemo(() => tally(map), [map]);
  const tests = useMemo(() => testsOf(map), [map]);
  const pick = (id: string) => setOpen((was) => (was === id ? null : id));
  const others = map.targets.filter((t) => t.target !== map.target);
  const name = map.label ?? map.target;
  return (
    <>
      <Part head="Your work" className="mg-work map-work">
        <p className="mg-cue map-summary">
          {`${name}: ${counts.items} ${counts.items === 1 ? "idea" : "ideas"} in the material for it. `}
          {counts.passed > 0 ? `${counts.passed} passed from a blank page` : "None passed from a blank page yet"}
          {counts.practised > 0 ? `, ${counts.practised} practised but not yet passed` : ""}
          {counts.workedEarlier > 0 ? `, ${counts.workedEarlier} worked on earlier` : ""}
          {counts.due > 0 ? `, ${counts.due} due today` : ""}
          {counts.untouched > 0 ? `, ${counts.untouched} not started.` : "."}
        </p>
        {(map.carrying ?? []).map((carrying) => (
          <p key={carrying.task} className="mg-cue map-carrying" data-role="carrying">
            <Line text={carryingWords(carrying)} />
          </p>
        ))}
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
      <Outline groups={groups} byId={byId} open={open} carrierOf={(id) => carriedBy(map, id)?.title ?? null} onPick={pick} onRead={onRead} />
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
      {(map.sureness ?? []).length > 0 && (
        <Part head="How sure you were" className="map-sureness">
          <p className="mg-cue" data-role="sure-later">
            {sureLaterWords(map.sure_later) ?? "Your own sureness on each marked part, set against the same idea asked again on a later day with no help."}
          </p>
          <div role="list">
            {(map.sureness ?? []).map((row) => {
              const { name, words } = surenessRow(row);
              return (
                <div key={row.said} role="listitem" className="mg-row" data-drive={`sureness-${row.said}`}>
                  <span className="mg-row-name">{name}</span>
                  <span className="mg-row-end">{words}</span>
                </div>
              );
            })}
          </div>
        </Part>
      )}
      {errorRows(map.errors).length > 0 && (
        <Part head="Slips and gaps" className="map-errors">
          <p className="mg-cue">Answers marked not right with no help, by what went wrong. A slip is the right method with an arithmetic, sign or copying error: it clears no day you have earned.</p>
          <div role="list">
            {errorRows(map.errors).map((row) => (
              <Fragment key={row.key}>
                <div role="listitem" className="mg-row" data-drive={`errors-${row.key}`}>
                  <span className="mg-row-name">{row.name}</span>
                  <span className="mg-row-end">{row.words}</span>
                </div>
                {row.key === "slip" && slipLines(map.errors).length > 0 && (
                  <div className="map-detail" data-role="slips">
                    {slipLines(map.errors).map((slip) => (
                      <p key={slip.key} className="map-fact">
                        <Line text={`${slip.note ? `${slip.name}: ${slip.note}` : slip.name} (${shortDay(slip.day)})`} />
                      </p>
                    ))}
                  </div>
                )}
              </Fragment>
            ))}
          </div>
        </Part>
      )}
      {map.earlier && map.earlier.total > 0 && (
        <Part head="Earlier answers" className="map-earlier">
          <p className="mg-cue">{earlierWords(map.earlier)}</p>
          {map.earlier.unsorted.length > 0 && (
            <div role="list">
              <button className="mg-row mg-hit" data-drive="map-earlier" aria-expanded={earlierOpen} onClick={() => setEarlierOpen((open) => !open)}>
                <span className="mg-row-name">Not sorted onto the map</span>
                <span className="mg-row-end">{map.earlier.unsorted.length}</span>
              </button>
              {earlierOpen && (
                <div className="map-detail">
                  {earlierGroups(map.earlier.unsorted).map((group) => (
                    <p key={group.label} className="map-fact">
                      <Line text={group.last.paper ? `${group.last.paper}${group.last.paper_question ? ` Q${group.last.paper_question}` : ""}: ${group.last.question}` : group.last.question} />
                      <span className="map-cut-why">{earlierGroupWords(group)}</span>
                    </p>
                  ))}
                </div>
              )}
            </div>
          )}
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
