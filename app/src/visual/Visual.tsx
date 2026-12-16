import { Component, memo, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore, type ReactNode, type RefObject } from "react";

import { Pieces, useHeld, Words } from "./Pieces";
import { pathOf, visualOf, type Shown, type Visual as Held } from "./store";
import { titleIn } from "./title";
import type { Control } from "./shape";
import "../styles/visual.css";

const PLAY_MS = 1100;
const UNDRAWN = 300;
const TALLEST = 4000;

function useNear(box: RefObject<HTMLElement | null>, margin: string, first: boolean): boolean {
  const [near, setNear] = useState(first);
  useEffect(() => {
    const el = box.current;
    if (!el) return;
    const watch = new IntersectionObserver((seen) => setNear(seen[seen.length - 1].isIntersecting), { root: el.closest(".surface, .side-body"), rootMargin: margin });
    watch.observe(el);
    return () => watch.disconnect();
  }, [margin]);
  return near;
}

type Props = { source: string; place: string; tall?: boolean; onBeside?: (path: string) => void };

type Guard = { of: unknown; instead: ReactNode; onFall: (error: string) => void; children: ReactNode };

class Shelter extends Component<Guard, { of: unknown; down: boolean }> {
  state = { of: this.props.of, down: false };
  static getDerivedStateFromProps({ of }: Guard, was: { of: unknown }) {
    return of === was.of ? null : { of, down: false };
  }
  static getDerivedStateFromError() {
    return { down: true };
  }
  componentDidCatch(error: unknown) {
    this.props.onFall(String(error));
  }
  render() {
    return this.state.down ? this.props.instead : this.props.children;
  }
}

function Fallen({ visual }: { visual: Held }) {
  const box = useRef<HTMLElement>(null);
  useEffect(() => visual.stand(box.current!), [visual]);
  return (
    <figure ref={box} className="vis failed" data-role="visual" data-picture={visual.key} data-failed="it could not be shown">
      <p>{undrawn(titleIn(visual.source))}</p>
    </figure>
  );
}

export default memo(function Visual(props: Props) {
  const visual = visualOf(props.source, props.place);
  return (
    <Shelter of={props.source} onFall={visual.refuse} instead={<Fallen visual={visual} />}>
      <Picture {...props} />
    </Shelter>
  );
});

const pastLimit = (card: HTMLElement): boolean => card.scrollHeight > parseFloat(getComputedStyle(card).maxHeight);

const undrawn = (title: string) => `${title ? `The picture “${title}”` : "A picture here"} could not be drawn. The tutor is told with your next message.`;

function Picture({ source, place, tall = false, onBeside }: Props) {
  const visual = useMemo(() => visualOf(source, place), [source, place]);
  const shown = useSyncExternalStore(visual.hear, visual.get);
  const box = useRef<HTMLElement>(null);
  const near = useNear(box, "120% 0px", tall);
  const inView = useNear(box, "0px", tall);
  const [height, setHeight] = useState<number | null>(null);

  useEffect(() => (near ? visual.look() : undefined), [near, visual]);
  useEffect(() => (box.current ? visual.stand(box.current) : undefined));

  const drawn = shown.drawing !== null || shown.error !== null;
  const live = drawn && (near || height === null);
  const stood = height ?? visual.height() ?? UNDRAWN;
  const [laidOut, setLaidOut] = useState(false);
  useLayoutEffect(() => setLaidOut(live), [live]);
  const keepHeight = useCallback(
    (tallNow: number) => {
      if (box.current && pastLimit(box.current)) {
        requestAnimationFrame(() => box.current && pastLimit(box.current) && visual.refuse("the picture is too tall to show"));
        return;
      }
      setHeight(tallNow);
      if (!tall) visual.sized(tallNow);
    },
    [visual, tall],
  );
  useHeld(box, live, keepHeight);

  if (!live)
    return (
      <figure ref={box} className="vis waiting" style={{ height: stood }} data-role="visual" data-picture={visual.key}>
        {!drawn && <Waiting title={titleIn(source)} />}
      </figure>
    );
  const title = shown.about?.title ?? titleIn(source);
  if (!shown.drawing)
    return (
      <figure ref={box} className="vis failed" data-role="visual" data-picture={visual.key} data-failed={shown.error ?? ""}>
        {shown.stopped ? (
          <p>
            {`${title ? `“${title}”` : "A picture here"} was left undrawn, because the window closed while it was starting. `}
            <button type="button" className="vis-act" data-drive="visual-again" onClick={visual.again}>
              Draw it
            </button>
          </p>
        ) : (
          <p>{undrawn(title)}</p>
        )}
      </figure>
    );
  const gated = Boolean(shown.about?.predict) && shown.said === null;
  return (
    <figure ref={box} className={tall ? "vis tall" : "vis"} style={laidOut ? undefined : { minHeight: stood }} data-role="visual" data-picture={visual.key} data-failed={shown.error ?? undefined} aria-label={title || "An interactive picture"}>
      {(title || onBeside) && (
        <figcaption className="vis-top">
          <Words className="vis-title" text={title} />
          {shown.moved && (
            <button type="button" className="vis-act" data-drive="visual-reset" onClick={visual.reset}>
              Reset
            </button>
          )}
          {onBeside && (
            <button type="button" className="vis-act" data-drive="visual-beside" title="Open larger beside the lesson" onClick={() => onBeside(pathOf(visual))}>
              Open beside
            </button>
          )}
        </figcaption>
      )}
      {shown.drawing.steps > 1 && <Steps visual={visual} step={shown.step} steps={shown.drawing.steps} inView={inView} held={gated} />}
      <Body visual={visual} shown={shown} tall={tall} />
      {gated ? <Predict question={shown.about!.predict} onSay={visual.predict} /> : <Controls visual={visual} shown={shown} />}
    </figure>
  );
}

function Body({ visual, shown, tall }: { visual: Held; shown: Shown; tall: boolean }) {
  const drawn = useRef<HTMLDivElement>(null);
  const [most, setMost] = useState({ width: 0, height: 0 });
  useEffect(() => {
    const el = drawn.current!;
    let frame = 0;
    let wide = -1;
    const keepTallest = () => {
      const { offsetWidth: width, offsetHeight: height } = el;
      if (height > TALLEST) {
        requestAnimationFrame(() => visual.refuse("the drawing is too tall to show"));
        return;
      }
      setMost((was) => (width !== was.width ? { width, height: 0 } : height > was.height ? { width, height } : was));
    };
    const afterResize = () => {
      frame = 0;
      keepTallest();
    };
    const watch = new ResizeObserver(() => {
      const turned = el.offsetWidth !== wide;
      wide = el.offsetWidth;
      if (turned || frame === 0) keepTallest();
      if (!turned) return;
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(() => {
        frame = requestAnimationFrame(afterResize);
      });
    });
    watch.observe(el);
    return () => {
      watch.disconnect();
      cancelAnimationFrame(frame);
    };
  }, []);
  const none = <p className="vis-none">It could not be drawn at this setting. Move it to another.</p>;
  return (
    <div style={{ minHeight: most.height }}>
      <div className="vis-body" ref={drawn}>
        {shown.error ? (
          none
        ) : (
          <Shelter of={shown.drawing} onFall={visual.refuse} instead={none}>
            <Pieces pieces={shown.drawing!.pieces} tall={tall} />
          </Shelter>
        )}
      </div>
    </div>
  );
}

export function Waiting({ title }: { title: string }) {
  return (
    <p className="vis-waiting">
      Drawing{title ? " " : ""}
      {title && <Words text={title} />}…
    </p>
  );
}

function Predict({ question, onSay }: { question: string; onSay: (said: string) => void }) {
  const [said, setSaid] = useState("");
  const ready = said.trim() !== "";
  return (
    <form
      className="vis-predict"
      onSubmit={(event) => {
        event.preventDefault();
        if (ready) onSay(said.trim());
      }}
    >
      <label>
        <Words text={question} />
        <input type="text" className="vis-field" value={said} placeholder="Your prediction" autoComplete="off" spellCheck={false} data-drive="visual-predict" onChange={(event) => setSaid(event.target.value)} />
      </label>
      <span className="vis-acts">
        <button type="submit" className="vis-act strong" data-drive="visual-try" disabled={!ready}>
          Now try it
        </button>
        <button type="button" className="vis-act" data-drive="visual-skip" onClick={() => onSay("")}>
          Skip
        </button>
      </span>
    </form>
  );
}

function Controls({ visual, shown }: { visual: Held; shown: Shown }) {
  const controls = shown.about?.controls ?? [];
  if (controls.length === 0 && !shown.said) return null;
  return (
    <div className="vis-controls">
      {shown.said && (
        <p className="vis-said">
          <span>You predicted</span> {shown.said}
        </p>
      )}
      {controls.map((control) => (
        <OneControl key={control.key} control={control} value={shown.values[control.key]} onChange={(value) => visual.change(control.key, value)} />
      ))}
    </div>
  );
}

function Steps({ visual, step, steps, inView, held }: { visual: Held; step: number; steps: number; inView: boolean; held: boolean }) {
  const [playing, setPlaying] = useState(false);
  const last = step >= steps - 1;
  useEffect(() => {
    if (!playing) return;
    if (last || !inView) return setPlaying(false);
    const timer = window.setTimeout(() => visual.go(step + 1), PLAY_MS);
    return () => window.clearTimeout(timer);
  }, [playing, step, last, inView]);
  const go = (to: number) => {
    setPlaying(false);
    visual.go(to);
  };
  return (
    <div className="vis-steps" role="group" aria-label="Steps">
      <button type="button" className="vis-step" aria-label="Back one step" data-drive="visual-back" disabled={held || step === 0} onClick={() => go(step - 1)}>
        Back
      </button>
      <button type="button" className="vis-step strong" aria-label="Next step" data-drive="visual-next" disabled={held || last} onClick={() => go(step + 1)}>
        Next
      </button>
      <span className="vis-run">
        <Slider label="Step" value={step} min={0} max={steps - 1} step={1} spoken={`Step ${step + 1} of ${steps}`} off={held} onChange={go} />
        <span className="vis-count">{`${step + 1} of ${steps}`}</span>
        <button
          type="button"
          className="vis-act"
          data-drive="visual-play"
          disabled={held}
          aria-pressed={playing}
          onClick={() => {
            if (!playing && last) visual.go(0);
            setPlaying(!playing);
          }}
        >
          {playing ? "Pause" : "Play"}
        </button>
      </span>
    </div>
  );
}

const placesOf = (step: number) => (String(step).split(".")[1] ?? "").length;

function OneControl({ control, value, onChange }: { control: Control; value: number | string | boolean; onChange: (value: number | string | boolean) => void }) {
  const name = control.label ?? (control.key.length <= 2 ? `$${control.key}$` : control.key);
  if (control.kind === "slider") {
    const shown = Number(value).toFixed(placesOf(control.step)).replace("-", "−");
    return (
      <div className="vis-control">
        <Words className="vis-name" text={name} />
        <Slider label={control.label ?? control.key} value={Number(value)} min={control.min} max={control.max} step={control.step} spoken={shown} drive={control.key} onChange={onChange} />
        <span className="vis-value" style={{ minWidth: `${Math.max(control.max.toFixed(placesOf(control.step)).length, control.min.toFixed(placesOf(control.step)).length)}ch` }}>
          {shown}
        </span>
      </div>
    );
  }
  if (control.kind === "choice")
    return (
      <div className="vis-control pick" role="radiogroup" aria-label={control.label ?? control.key}>
        {control.label && <Words className="vis-name" text={control.label} />}
        <span className="vis-choices">
          {control.options.map((option) => (
            <button key={option} type="button" role="radio" aria-checked={value === option} className={`vis-choice${value === option ? " chosen" : ""}`} data-drive={`visual-${control.key}-${option}`} onClick={() => onChange(option)}>
              <Words text={option} />
            </button>
          ))}
        </span>
      </div>
    );
  if (control.kind === "switch")
    return (
      <div className="vis-control pick">
        <button type="button" role="switch" aria-checked={value === true} className="vis-switch" data-drive={`visual-${control.key}`} onClick={() => onChange(value !== true)}>
          <i aria-hidden="true" />
          <Words text={control.label ?? control.key} />
        </button>
      </div>
    );
  return (
    <div className="vis-control pick">
      <button type="button" className="vis-step" data-drive={`visual-${control.key}`} onClick={() => onChange(Number(value) + 1)}>
        {control.label}
      </button>
    </div>
  );
}

type SliderProps = { label: string; value: number; min: number; max: number; step: number; spoken: string; drive?: string; off?: boolean; onChange: (value: number) => void };

export function Slider({ label, value, min, max, step, spoken, drive, off = false, onChange }: SliderProps) {
  const track = useRef<HTMLDivElement>(null);
  const held = useRef(value);
  useLayoutEffect(() => {
    held.current = value;
  });
  const put = (wanted: number) => {
    const places = Math.max(placesOf(step), placesOf(min));
    const next = Number(Math.min(max, Math.max(min, min + Math.round((wanted - min) / step) * step)).toFixed(places));
    if (next === held.current) return;
    held.current = next;
    onChange(next);
  };
  const toPointer = (event: React.PointerEvent) => {
    const box = track.current!.getBoundingClientRect();
    put(min + Math.min(1, Math.max(0, (event.clientX - box.left - 6) / (box.width - 12))) * (max - min));
  };
  const onKeyDown = (event: React.KeyboardEvent) => {
    if (off || event.metaKey || event.ctrlKey || event.altKey) return;
    const far = Math.max(step, (max - min) / 10);
    const now = held.current;
    const to = { ArrowRight: now + step, ArrowUp: now + step, ArrowLeft: now - step, ArrowDown: now - step, PageUp: now + far, PageDown: now - far, Home: min, End: max }[event.key];
    if (to === undefined) return;
    event.preventDefault();
    event.stopPropagation();
    put(event.shiftKey && event.key.startsWith("Arrow") ? now + Math.sign(to - now) * far : to);
  };
  const share = max > min ? (value - min) / (max - min) : 0;
  return (
    <div
      ref={track}
      className="vis-slider"
      role="slider"
      tabIndex={off ? -1 : 0}
      aria-disabled={off || undefined}
      aria-label={label}
      aria-valuemin={min}
      aria-valuemax={max}
      aria-valuenow={value}
      aria-valuetext={spoken}
      data-drive={drive ? `visual-${drive}` : "visual-step"}
      style={{ "--at": share } as React.CSSProperties}
      onPointerDown={(event) => {
        if (off || event.button !== 0) return;
        event.currentTarget.setPointerCapture(event.pointerId);
        toPointer(event);
      }}
      onPointerMove={(event) => event.currentTarget.hasPointerCapture(event.pointerId) && toPointer(event)}
      onKeyDown={onKeyDown}
    >
      <i />
    </div>
  );
}
