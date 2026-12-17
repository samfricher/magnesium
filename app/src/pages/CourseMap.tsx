import { Fragment, useMemo, useState, type ReactNode } from "react";

import {
  carriedBy,
  carryingWords,
  detailLines,
  earlierGroups,
  earlierGroupWords,
  earlierWords,
  errorRows,
  groupsOf,
  itemName,
  markCount,
  shortWords,
  slipLines,
  stateOf,
  sureLaterWords,
  surenessRow,
  tally,
  testsOf,
  type Group,
} from "../courseMap";
import { besideName } from "../noticed";
import { firstRows, pageOf, untriedGroups, untriedWords, whereWords, type UntriedRow } from "../notTried";
import { Line } from "../surface/Line";
import type { CourseMap, MapItem, NotTried, NoticedBeside } from "../types";
import { materialTitle, shortDay } from "../words";
import { ItemMarks } from "./ItemMarks";
import { Part } from "./Margin";
import { NoticedLines, type NoticedActs } from "./Noticed";

type Props = {
  map: CourseMap;
  onTarget: (target: string) => void;
  onRead: (path: string, page?: number | null) => void;
  onSet: (words: string) => void;
  acts: NoticedActs;
};

type Read = Props["onRead"];

const UNTRIED_SHOWN = 10;

function UntriedName({ row }: { row: UntriedRow }) {
  return (
    <>
      <span className="map-untried-name">
        <Line text={row.name} />
      </span>{" "}
      {row.where && <span className="map-untried-note">{row.where}</span>}{" "}
      {row.comingUp && (
        <span className="map-untried-note" title={row.comingUp}>
          in the plan
        </span>
      )}
    </>
  );
}

function Untried({ found, onRead, onSet }: { found: NotTried; onRead: Read; onSet: (words: string) => void }) {
  const [all, setAll] = useState(false);
  const groups = useMemo(() => untriedGroups(found), [found]);
  const long = found.count > UNTRIED_SHOWN + 2;
  return (
    <Part head="Not tried yet" className="map-untried">
      <p className="mg-cue" data-role="untried-count">
        {untriedWords(found)}
      </p>
      {(all || !long ? groups : firstRows(groups, UNTRIED_SHOWN)).map((group) => (
        <div key={group.key} className="map-untried-group">
          <p className="map-group-title">
            <Line text={group.title} />
            {group.from && <span className="mg-inline">{group.from}</span>}
          </p>
          <div role="list">
            {group.rows.map((row) => (
              <div key={row.item} role="listitem" className="mg-row map-untried-row" data-item={row.item}>
                <span className="mg-row-name">
                  {row.file ? (
                    <button type="button" className="mg-name-act" data-drive={`untried-read-${row.item}`} title="Read it beside the page" onClick={() => onRead(row.file!, row.page)}>
                      <UntriedName row={row} />
                    </button>
                  ) : (
                    <UntriedName row={row} />
                  )}
                </span>
                <span className="mg-row-end">
                  <button type="button" className="mg-act" data-drive={`untried-set-${row.item}`} title="Put it on the lesson’s line as the next thing to be set" onClick={() => onSet(row.ask)}>
                    Set it
                  </button>
                </span>
              </div>
            ))}
          </div>
        </div>
      ))}
      {long && (
        <button className="space-link map-untried-all" data-drive="untried-all" aria-expanded={all} onClick={() => setAll((was) => !was)}>
          {all ? "Fewer" : `All ${found.count}`}
        </button>
      )}
    </Part>
  );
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
                <Line text={itemName(item, byId)} />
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

function Detail({ item, byId, carrier, onPick, onRead, acts }: { item: MapItem; byId: Map<string, MapItem>; carrier: string | null; onPick: (id: string) => void; onRead: Read; acts: NoticedActs }) {
  const where = item.file ? whereWords(item.file, item.anchor_start, item.anchor_end) : null;
  return (
    <div className="map-detail" data-drive={`map-detail-${item.id}`}>
      {detailLines(item.evidence, undefined, carrier).map((line) => (
        <p key={line} className="map-fact">
          <Line text={line} />
        </p>
      ))}
      <ItemMarks item={item.id} />
      {item.evidence.note && <p className="map-note">What broke last time: {item.evidence.note}</p>}
      <NoticedLines lines={item.evidence.noticed ?? []} acts={acts} />
      <Links label="Uses" ids={item.uses} byId={byId} onPick={onPick} />
      <Links label="Used later by" ids={item.used_by} byId={byId} onPick={onPick} />
      {where && item.file && (
        <p className="map-where">
          {where}
          <button type="button" className="mg-act" data-drive={`map-read-${item.id}`} onClick={() => onRead(item.file!, pageOf(item.file!, item.anchor_start))}>
            Read it
          </button>
        </p>
      )}
    </div>
  );
}

function ItemRow({ item, name, open, onPick, children }: { item: MapItem; name: string; open: boolean; onPick: (id: string) => void; children?: ReactNode }) {
  const quiet = ["new", "cut", "aside"].includes(stateOf(item.evidence));
  return (
    <div role="listitem" className={`map-item${open ? " open" : ""}`} data-item={item.id}>
      <button className={`mg-row mg-hit map-row${quiet ? " quiet" : ""}`} data-drive={`map-item-${item.id}`} data-row="" aria-expanded={open} onClick={() => onPick(item.id)}>
        <span className="mg-row-name">
          <Line text={name} />
        </span>
        <span className="mg-row-end">
          <End item={item} />
        </span>
      </button>
      {children}
    </div>
  );
}

function Outline({ groups, byId, open, carrierOf, onPick, onRead, acts }: { groups: Group[]; byId: Map<string, MapItem>; open: string | null; carrierOf: (id: string) => string | null; onPick: (id: string) => void; onRead: Read; acts: NoticedActs }) {
  return (
    <div className="map-outline">
      {groups.map((group) => (
        <Part key={group.id} head={group.head ?? undefined} group className="map-group">
          <p className="map-group-title">
            <Line text={group.title} />
          </p>
          <div role="list">
            {group.items.map((item) => (
              <ItemRow key={item.id} item={item} name={itemName(item, byId, group.id)} open={open === item.id} onPick={onPick}>
                {open === item.id && <Detail item={item} byId={byId} carrier={carrierOf(item.id)} onPick={onPick} onRead={onRead} acts={acts} />}
              </ItemRow>
            ))}
          </div>
        </Part>
      ))}
    </div>
  );
}

export function Beside({ items, head, cue, acts }: { items: NoticedBeside[]; head: string; cue: string; acts: NoticedActs }) {
  const [open, setOpen] = useState<string | null>(null);
  if (items.length === 0) return null;
  return (
    <Part head={head} className="map-beside">
      <p className="mg-cue">{cue}</p>
      <div role="list">
        {items.map((item) => {
          const shown = open === item.id;
          return (
            <div key={item.id} role="listitem" className={`map-item${shown ? " open" : ""}`} data-item={item.id}>
              <button className="mg-row mg-hit map-row" data-drive={`map-beside-${item.id}`} aria-expanded={shown} onClick={() => setOpen(shown ? null : item.id)}>
                <span className="mg-row-name">
                  <Line text={besideName(item)} />
                </span>
                <span className="mg-row-end">{item.noticed.length}</span>
              </button>
              {shown && (
                <div className="map-detail">
                  <NoticedLines lines={item.noticed} acts={acts} />
                </div>
              )}
            </div>
          );
        })}
      </div>
    </Part>
  );
}

export function CourseMapParts({ map, onTarget, onRead, onSet, acts }: Props) {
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
          {`${name}: ${counts.items} ${counts.items === 1 ? "idea or problem" : "ideas and problems"} in the material for it. `}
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
      {(map.not_tried?.count ?? 0) > 0 && <Untried key={map.target} found={map.not_tried!} onRead={onRead} onSet={onSet} />}
      <Outline groups={groups} byId={byId} open={open} carrierOf={(id) => carriedBy(map, id)?.title ?? null} onPick={pick} onRead={onRead} acts={acts} />
      <Beside items={map.noticed_beside ?? []} head="Not on this map" cue="Your lessons showed something on these too." acts={acts} />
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
                            <Line text={itemName(item, byId)} />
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
