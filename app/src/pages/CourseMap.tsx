import { Fragment, useMemo, useState, type ReactNode } from "react";

import { carriedBy, carryingWords, detailLines, errorRows, groupsOf, itemName, markCount, shortWords, stateOf, sureLaterWords, surenessRow, tally, testsOf } from "../courseMap";
import { besideName } from "../noticed";
import { firstRows, pageOf, untriedGroups, untriedWords, whereWords, type UntriedRow } from "../notTried";
import { setNext } from "../shell";
import { openBeside, readMap } from "../space";
import { Line } from "../surface/Line";
import type { CourseMap, Errors, MapItem, NotTried, NoticedBeside } from "../types";
import { materialTitle, shortDay } from "../words";
import { ItemMarks } from "./ItemMarks";
import { Act, More, Part } from "./Margin";
import { NoticedLines } from "./Noticed";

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

function Untried({ folder, found }: { folder: string; found: NotTried }) {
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
                    <button type="button" className="mg-name-act" data-drive={`untried-read-${row.item}`} title="Read it beside the page" onClick={() => openBeside(folder, row.file!, row.page)}>
                      <UntriedName row={row} />
                    </button>
                  ) : (
                    <UntriedName row={row} />
                  )}
                </span>
                <span className="mg-row-end">
                  <Act drive={`untried-set-${row.item}`} title="Put it on the lesson’s line as the next thing to be set" onClick={() => setNext(folder, row.ask)}>
                    Set it
                  </Act>
                </span>
              </div>
            ))}
          </div>
        </div>
      ))}
      {long && <More drive="untried-all" className=" map-untried-all" label={`All ${found.count}`} all={all} onAll={setAll} />}
    </Part>
  );
}

type Opening = { open: boolean; onPick: () => void };

function OpenRow({ name, end, drive, item, row, quiet, open, onPick, children }: Opening & { name: ReactNode; end: ReactNode; drive: string; item?: string; row?: boolean; quiet?: boolean; children: ReactNode }) {
  return (
    <div role="listitem" className={item && `map-item${open ? " open" : ""}`} data-item={item}>
      <button className={`mg-row mg-hit${item ? " map-row" : ""}${quiet ? " quiet" : ""}`} data-drive={drive} data-row={row ? "" : undefined} aria-expanded={open} onClick={onPick}>
        <span className="mg-row-name">{name}</span>
        <span className="mg-row-end">{end}</span>
      </button>
      {open && children}
    </div>
  );
}

type Around = { folder: string; map: CourseMap; byId: Map<string, MapItem>; onPick: (id: string) => void };

function Links({ label, ids, byId, onPick }: Pick<Around, "byId" | "onPick"> & { label: string; ids: string[] }) {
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
            {at < ids.length - 1 && <span className="map-link-sep">; </span>}
          </Fragment>
        );
      })}
    </p>
  );
}

function Detail({ item, folder, map, ...around }: Around & { item: MapItem }) {
  const { file, evidence } = item;
  return (
    <div className="map-detail" data-drive={`map-detail-${item.id}`}>
      {detailLines(evidence, undefined, carriedBy(map, item.id)?.title).map((line) => (
        <p key={line} className="map-fact">
          <Line text={line} />
        </p>
      ))}
      <ItemMarks folder={folder} item={item.id} />
      {evidence.note && <p className="map-note">What broke last time: {evidence.note}</p>}
      <NoticedLines folder={folder} lines={evidence.noticed ?? []} />
      <Links label="Uses" ids={item.uses} {...around} />
      <Links label="Used later by" ids={item.used_by} {...around} />
      {file && (
        <p className="map-where">
          {whereWords(file, item.anchor_start, item.anchor_end)}
          <Act drive={`map-read-${item.id}`} onClick={() => openBeside(folder, file, pageOf(file, item.anchor_start))}>
            Read it
          </Act>
        </p>
      )}
    </div>
  );
}

function Outline({ open, ...around }: Around & { open: string | null }) {
  const { map, byId, onPick } = around;
  const groups = useMemo(() => groupsOf(map), [map]);
  return (
    <div className="map-outline">
      {groups.map((group) => (
        <Part key={group.id} head={group.head ?? undefined} group className="map-group">
          <p className="map-group-title">
            <Line text={group.title} />
          </p>
          <div role="list">
            {group.items.map((item) => (
              <OpenRow
                key={item.id}
                item={item.id}
                row
                drive={`map-item-${item.id}`}
                name={<Line text={itemName(item, byId, group.id)} />}
                end={
                  <span className="map-end">
                    {item.evidence.due && <span className="map-due">due</span>}
                    {shortWords(item.evidence)}
                  </span>
                }
                quiet={["new", "cut", "aside"].includes(stateOf(item.evidence))}
                open={open === item.id}
                onPick={() => onPick(item.id)}
              >
                <Detail item={item} {...around} />
              </OpenRow>
            ))}
          </div>
        </Part>
      ))}
    </div>
  );
}

function useOpenOne() {
  const [open, setOpen] = useState<string | null>(null);
  return { open, setOpen, pick: (id: string) => setOpen(open === id ? null : id) };
}

export function Beside({ folder, items, head, cue }: { folder: string; items: NoticedBeside[]; head: string; cue: string }) {
  const { open, pick } = useOpenOne();
  if (items.length === 0) return null;
  return (
    <Part head={head} className="map-beside">
      <p className="mg-cue">{cue}</p>
      <div role="list">
        {items.map((item) => (
          <OpenRow key={item.id} item={item.id} drive={`map-beside-${item.id}`} name={<Line text={besideName(item)} />} end={item.noticed.length} open={open === item.id} onPick={() => pick(item.id)}>
            <div className="map-detail">
              <NoticedLines folder={folder} lines={item.noticed} />
            </div>
          </OpenRow>
        ))}
      </div>
    </Part>
  );
}

function Tests({ map, byId, onOpen }: { map: CourseMap; byId: Map<string, MapItem>; onOpen: (id: string) => void }) {
  const { open, pick } = useOpenOne();
  const runs = useMemo(() => testsOf(map), [map]);
  if (runs.length === 0) return null;
  return (
    <Part head="Tests" className="map-tests">
      <div role="list">
        {runs.map((run) => {
          const key = `${run.test}@${run.day}`;
          return (
            <OpenRow key={key} drive={`map-test-${run.test}`} name={run.test} end={markCount(run.marks)} open={open === key} onPick={() => pick(key)}>
              <div className="map-detail">
                {run.marks.map(({ item, mark }) => (
                  <p key={item.id} className="map-fact">
                    <button type="button" className="map-link" onClick={() => onOpen(item.id)}>
                      <Line text={itemName(item, byId)} />
                    </button>
                    : {mark}
                  </p>
                ))}
              </div>
            </OpenRow>
          );
        })}
      </div>
    </Part>
  );
}

function CountRow({ drive, name, words }: { drive: string; name: string; words: string }) {
  return (
    <div role="listitem" className="mg-row" data-drive={drive}>
      <span className="mg-row-name">{name}</span>
      <span className="mg-row-end">{words}</span>
    </div>
  );
}

function SlipsAndGaps({ errors }: { errors: Errors }) {
  return (
    <Part head="Slips and gaps" className="map-errors">
      <p className="mg-cue">Answers marked not right with no help, by what went wrong. A slip is the right method with an arithmetic, sign or copying error: it clears no day you have earned.</p>
      <div role="list">
        {errorRows(errors).map((row) => (
          <Fragment key={row.key}>
            <CountRow drive={`errors-${row.key}`} name={row.name} words={row.words} />
            {row.key === "slip" && errors.latest_slips.length > 0 && (
              <div className="map-detail" data-role="slips">
                {errors.latest_slips.map(({ item, title, note, day }, at) => (
                  <p key={at} className="map-fact">
                    <Line text={`${title ?? item}${note ? `: ${note}` : ""} (${shortDay(day)})`} />
                  </p>
                ))}
              </div>
            )}
          </Fragment>
        ))}
      </div>
    </Part>
  );
}

function cutName({ title, ref }: CourseMap["cuts"][number]): ReactNode {
  if (!title) return ref;
  return title.includes("/") ? materialTitle(title.split("/").pop()!) : <Line text={title} />;
}

function summary(map: CourseMap): string {
  const counts = tally(map);
  const items = `${counts.items} ${counts.items === 1 ? "idea or problem" : "ideas and problems"}`;
  const states = [
    counts.passed > 0 ? `${counts.passed} passed from a blank page` : "None passed from a blank page yet",
    counts.practised > 0 && `${counts.practised} practised but not yet passed`,
    counts.due > 0 && `${counts.due} due today`,
    counts.untouched > 0 && `${counts.untouched} not started`,
  ];
  return `${map.label ?? map.target}: ${items} in the material for it. ${states.filter(Boolean).join(", ")}.`;
}

export function CourseMapParts({ folder, map }: { folder: string; map: CourseMap }) {
  const { open, setOpen, pick } = useOpenOne();
  const byId = useMemo(() => new Map(map.items.map((item) => [item.id, item])), [map]);
  const others = map.targets.filter((each) => each.target !== map.target);
  const sureness = map.sureness ?? [];
  return (
    <>
      <Part head="Your work" className="mg-work map-work">
        <p className="mg-cue map-summary">{summary(map)}</p>
        {map.carrying?.map((carrying) => (
          <p key={carrying.task} className="mg-cue map-carrying" data-role="carrying">
            <Line text={carryingWords(carrying)} />
          </p>
        ))}
        {others.length > 0 && (
          <p className="mg-controls map-targets">
            {others.map(({ target, label }) => (
              <Act key={target} drive={`map-target-${target}`} onClick={() => readMap(folder, target)}>
                {label ?? target}
              </Act>
            ))}
          </p>
        )}
      </Part>
      {map.not_tried && map.not_tried.count > 0 && <Untried key={map.target} folder={folder} found={map.not_tried} />}
      <Outline folder={folder} map={map} byId={byId} open={open} onPick={pick} />
      <Beside folder={folder} items={map.noticed_beside ?? []} head="Not on this map" cue="Your lessons showed something on these too." />
      <Tests map={map} byId={byId} onOpen={setOpen} />
      {sureness.length > 0 && (
        <Part head="How sure you were" className="map-sureness">
          <p className="mg-cue" data-role="sure-later">
            {sureLaterWords(map.sure_later) ?? "Your own sureness on each marked part, set against the same idea asked again on a later day with no help."}
          </p>
          <div role="list">
            {sureness.map((row) => (
              <CountRow key={row.said} drive={`sureness-${row.said}`} {...surenessRow(row)} />
            ))}
          </div>
        </Part>
      )}
      {map.errors && errorRows(map.errors).length > 0 && <SlipsAndGaps errors={map.errors} />}
      {map.cuts.length > 0 && (
        <Part head="Cut" className="map-cuts">
          <div role="list">
            {map.cuts.map((cut) => (
              <div key={cut.ref} role="listitem" className="mg-row map-cut">
                <span className="mg-row-name">
                  {cutName(cut)}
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
