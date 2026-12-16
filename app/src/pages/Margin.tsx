import { useId, useLayoutEffect, useRef, useState, type ReactNode, type RefObject } from "react";

import { useHangs } from "../hangs";

const MARGIN_REM = 9.4;

export function useMargin(column: RefObject<HTMLElement | null>, scroller: string, again: unknown[] = []): boolean {
  return useHangs(column, scroller, () => MARGIN_REM * (parseFloat(getComputedStyle(document.documentElement).fontSize) || 17), again);
}

export function Part(props: { head?: ReactNode; sub?: ReactNode; group?: boolean; className?: string; label?: string; children?: ReactNode }) {
  const id = useId();
  const named = props.head !== undefined && props.head !== null;
  return (
    <section
      className={`mg-part${props.group ? " mg-group-part" : ""}${props.className ? ` ${props.className}` : ""}`}
      aria-labelledby={named && !props.label ? id : undefined}
      aria-label={props.label}
    >
      <div className="mg-head">
        {named && (
          <span id={id} className={props.group ? "mg-group" : "mg-name"}>
            {props.head}
          </span>
        )}
        {props.sub && <span className="mg-sub">{props.sub}</span>}
      </div>
      <div className="mg-body">{props.children}</div>
    </section>
  );
}

export function Row(props: { name: ReactNode; end?: ReactNode; quiet?: boolean; onClick?: () => void; drive?: string; current?: boolean; className?: string; nameClass?: string }) {
  const body = (
    <>
      <span className={`mg-row-name${props.nameClass ? ` ${props.nameClass}` : ""}`}>{props.name}</span>
      {props.end !== undefined && props.end !== null && props.end !== "" && <span className="mg-row-end">{props.end}</span>}
    </>
  );
  const className = `mg-row${props.quiet ? " quiet" : ""}${props.className ? ` ${props.className}` : ""}`;
  return props.onClick ? (
    <div role="listitem">
      <button className={`${className} mg-hit`} data-drive={props.drive} data-row="" aria-current={props.current ? "true" : undefined} onClick={props.onClick}>
        {body}
      </button>
    </div>
  ) : (
    <div className={className} role="listitem">
      {body}
    </div>
  );
}

export function Cue({ lead, said, last }: { lead: string; said: string | null; last: string | null }) {
  const probe = useRef<HTMLSpanElement>(null);
  const [fits, setFits] = useState(true);
  const joined = said ? `${lead} ${said}` : lead;
  useLayoutEffect(() => {
    const element = probe.current;
    const column = element?.parentElement;
    if (!element || !column) return;
    const measure = () => {
      if (column.clientWidth === 0) return;
      setFits(element.offsetWidth <= column.clientWidth);
    };
    measure();
    const watch = new ResizeObserver(measure);
    watch.observe(column);
    return () => watch.disconnect();
  }, [joined]);
  return (
    <div className="mg-cue-block">
      <span ref={probe} className="mg-cue mg-cue-probe" aria-hidden="true">
        {joined}
      </span>
      {fits || !said ? (
        <>
          <p className="mg-cue">{joined}</p>
          {last && <p className="mg-cue mg-last">{`Last time: ${last}.`}</p>}
        </>
      ) : (
        <>
          <p className="mg-cue">{lead}</p>
          <p className="mg-cue">{said}</p>
        </>
      )}
    </div>
  );
}
