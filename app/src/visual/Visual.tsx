import { Component, memo, useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore, type CSSProperties, type KeyboardEvent, type PointerEvent, type ReactNode, type RefObject } from "react";

import { useWidth } from "../stable";
import { names, Pieces, Words } from "./Pieces";
import { isMoved, LEFT, pathOf, visualOf, type Shown, type Visual as Held } from "./store";
import type { Control, Value } from "./read";
import "../styles/visual.css";

const PLAY_MS = 1100;
const UNDRAWN = 300;
const TALLEST = 5000;

function useNear(box: RefObject<HTMLElement | null>, margin: string, first = false): boolean {
  const [near, setNear] = useState(first);
  useEffect(() => {
    const el = box.current!.closest(".vis")!;
    const watch = new IntersectionObserver((seen) => setNear(seen[seen.length - 1].isIntersecting), { root: el.closest(".surface, .side-body"), rootMargin: margin });
    watch.observe(el);
    return () => watch.disconnect();
  }, [margin]);
  return near;
}

class Shelter extends Component<{ onFall: (error: string) => void; children: ReactNode }, { down: boolean }> {
  state = { down: false };
  static getDerivedStateFromError() {
    return { down: true };
  }
  componentDidCatch(error: unknown) {
    this.props.onFall(String(error));
  }
  render() {
    return this.state.down ? null : this.props.children;
  }
}

type Props = { source: string; place: string; tall?: boolean; onBeside?: (path: string) => void };

export default memo(function Visual({ source, place, tall = false, onBeside }: Props) {
  const visual = visualOf(source, place);
  const shown = useSyncExternalStore(visual.hear, visual.get);
  const { title, drawing, error } = shown;
  const drawn = drawing !== null || error !== null;
  const box = useRef<HTMLElement>(null);
  const near = useNear(box, "120% 0px", drawn);
  const live = drawn && near;
  const [laidOut, setLaidOut] = useState(false);
  useLayoutEffect(() => setLaidOut(live), [live]);
  useEffect(() => (near ? visual.look() : undefined), [near, visual]);
  useEffect(() => {
    const card = box.current!;
    const watch = new ResizeObserver(() => {
      if (card.scrollHeight > TALLEST) requestAnimationFrame(() => visual.refuse("the picture is too tall to show"));
      else if (live && !tall) visual.sized(card.getBoundingClientRect().height);
    });
    watch.observe(card);
    return () => watch.disconnect();
  }, [visual, live, tall]);

  const stood = visual.kept.height ?? UNDRAWN;
  const undrawn = <p>{title ? `The picture “${title}”` : "A picture here"} could not be drawn. The tutor is told with your next message.</p>;
  const left = (
    <p>
      {title ? `“${title}”` : "A picture here"} was left undrawn, because the window closed while it was starting.{" "}
      <button type="button" className="vis-act" data-drive="visual-again" onClick={visual.again}>
        Draw it
      </button>
    </p>
  );
  const waiting = (
    <p className="vis-waiting">
      Drawing{title && " "}
      <Words text={title} />…
    </p>
  );
  return (
    <figure
      ref={box}
      className={names("vis", !live ? "waiting" : !drawing && "failed")}
      style={live ? { minHeight: laidOut ? undefined : stood } : { height: stood }}
      data-role="visual"
      data-picture={visual.key}
      data-failed={error ?? undefined}
      aria-label={drawing ? title || "An interactive picture" : undefined}
    >
      {!drawn && waiting}
      {live && !drawing && (error === LEFT ? left : undrawn)}
      {live && drawing && (
        <Shelter onFall={visual.refuse}>
          <Card visual={visual} shown={shown} tall={tall} onBeside={onBeside} />
        </Shelter>
      )}
    </figure>
  );
});

type Card = { visual: Held; shown: Shown; tall: boolean; onBeside?: (path: string) => void };

function Card({ visual, shown, tall, onBeside }: Card) {
  const { title, predict, said, controls, values } = shown;
  const caption = useRef<HTMLElement>(null);
  const asking = predict !== "" && said === null;
  return (
    <>
      {(title || onBeside) && (
        <figcaption className="vis-top" ref={caption}>
          <Words className="vis-title" text={title} />
          {isMoved(shown) && (
            <button type="button" className="vis-act" data-drive="visual-reset" onClick={visual.reset}>
              Reset
            </button>
          )}
          {onBeside && (
            <button type="button" className="vis-act" data-drive="visual-beside" title="Open larger beside the lesson" onClick={() => onBeside(pathOf(visual, caption.current!.querySelector(".vis-title")!.textContent!))}>
              Open beside
            </button>
          )}
        </figcaption>
      )}
      {shown.drawing!.steps > 1 && <Steps visual={visual} step={shown.step} steps={shown.drawing!.steps} off={asking} />}
      <Body visual={visual} shown={shown} tall={tall} />
      {asking && <Predict question={predict} onSay={visual.predict} />}
      {!asking && (controls.length > 0 || said) && (
        <div className="vis-controls">
          {said && (
            <p className="vis-said">
              <span>You predicted</span> {said}
            </p>
          )}
          {controls.map((control) => (
            <OneControl key={control.key} control={control} value={values[control.key] ?? control.value} onChange={(value) => visual.change(control.key, value)} />
          ))}
        </div>
      )}
    </>
  );
}

function Body({ visual, shown: { drawing, error }, tall }: Card) {
  const box = useRef<HTMLDivElement>(null);
  const width = useWidth(box);
  const most = useRef({ width, height: 0 });
  if (most.current.width !== width) most.current = { width, height: 0 };
  else if (box.current && !error) most.current.height = Math.max(most.current.height, box.current.offsetHeight);
  return (
    <div style={{ minHeight: most.current.height }}>
      <div className="vis-body" ref={box}>
        {error ? (
          <p className="vis-none">It could not be drawn at this setting. Move it to another.</p>
        ) : (
          <Shelter onFall={visual.refuse}>
            <Pieces pieces={drawing!.pieces} tall={tall} />
          </Shelter>
        )}
      </div>
    </div>
  );
}

function Predict({ question, onSay }: { question: string; onSay: (said: string) => void }) {
  const [words, setWords] = useState("");
  const said = words.trim();
  return (
    <form
      className="vis-predict"
      onSubmit={(event) => {
        event.preventDefault();
        if (said) onSay(said);
      }}
    >
      <label>
        <Words text={question} />
        <input type="text" className="vis-field" value={words} placeholder="Your prediction" autoComplete="off" spellCheck={false} data-drive="visual-predict" onChange={(event) => setWords(event.target.value)} />
      </label>
      <span className="vis-acts">
        <button type="submit" className="vis-act strong" data-drive="visual-try" disabled={!said}>
          Now try it
        </button>
        <button type="button" className="vis-act" data-drive="visual-skip" onClick={() => onSay("")}>
          Skip
        </button>
      </span>
    </form>
  );
}

function Steps({ visual, step, steps, off }: { visual: Held; step: number; steps: number; off: boolean }) {
  const box = useRef<HTMLDivElement>(null);
  const inView = useNear(box, "0px");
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
  const play = () => {
    if (!playing && last) visual.go(0);
    setPlaying(!playing);
  };
  return (
    <div className="vis-steps" role="group" aria-label="Steps" ref={box}>
      <button type="button" className="vis-step" aria-label="Back one step" data-drive="visual-back" disabled={off || step === 0} onClick={() => go(step - 1)}>
        Back
      </button>
      <button type="button" className="vis-step strong" aria-label="Next step" data-drive="visual-next" disabled={off || last} onClick={() => go(step + 1)}>
        Next
      </button>
      <span className="vis-run">
        <Slider label="Step" value={step} min={0} max={steps - 1} step={1} spoken={`Step ${step + 1} of ${steps}`} drive="step" off={off} onChange={go} />
        <span className="vis-count">{`${step + 1} of ${steps}`}</span>
        <button type="button" className="vis-act" data-drive="visual-play" disabled={off} aria-pressed={playing} onClick={play}>
          {playing ? "Pause" : "Play"}
        </button>
      </span>
    </div>
  );
}

function placesOf(number: number): number {
  const [digits, power = "0"] = String(number).split("e");
  return Math.max(0, (digits.split(".")[1] ?? "").length - Number(power));
}

function OneControl({ control, value, onChange }: { control: Control; value: Value; onChange: (value: Value) => void }) {
  const { key, label = key } = control;
  const drive = `visual-${key}`;
  if (control.kind === "slider") {
    const { min, max, step } = control;
    const places = Math.max(placesOf(step), placesOf(min), Math.min(placesOf(Number(control.value)), placesOf(step) + 2));
    const written = (number: Value) => Number(number).toFixed(places);
    const shown = written(value).replace("-", "−");
    return (
      <div className="vis-control">
        <Words className="vis-name" text={control.label ?? (key.length <= 2 ? `$${key}$` : key)} />
        <Slider label={label} value={Number(value)} min={min} max={max} step={step} spoken={shown} drive={key} onChange={onChange} />
        <span className="vis-value" style={{ minWidth: `${Math.max(written(min).length, written(max).length)}ch` }}>
          {shown}
        </span>
      </div>
    );
  }
  if (control.kind === "choice")
    return (
      <div className="vis-control pick" role="radiogroup" aria-label={label}>
        {control.label && <Words className="vis-name" text={control.label} />}
        <span className="vis-choices">
          {control.options.map((option) => (
            <button key={option} type="button" role="radio" aria-checked={value === option} className="vis-choice" data-drive={`${drive}-${option}`} onClick={() => onChange(option)}>
              <Words text={option} />
            </button>
          ))}
        </span>
      </div>
    );
  return (
    <div className="vis-control pick">
      {control.kind === "switch" ? (
        <button type="button" role="switch" aria-checked={value === true} className="vis-switch" data-drive={drive} onClick={() => onChange(value !== true)}>
          <i aria-hidden="true" />
          <Words text={label} />
        </button>
      ) : (
        <button type="button" className="vis-step" data-drive={drive} onClick={() => onChange(Number(value) + 1)}>
          {label}
        </button>
      )}
    </div>
  );
}

type Slide = { label: string; value: number; min: number; max: number; step: number; spoken: string; drive: string; off?: boolean; onChange: (value: number) => void };

function Slider({ label, value, min, max, step, spoken, drive, off = false, onChange }: Slide) {
  const held = useRef(value);
  useLayoutEffect(() => {
    held.current = value;
  });
  const put = (wanted: number) => {
    const places = Math.max(placesOf(step), placesOf(min));
    const inside = Math.min(max, Math.max(min, wanted));
    const next = Number(Math.min(max, min + Math.round((inside - min) / step) * step).toFixed(places));
    if (next === held.current) return;
    held.current = next;
    onChange(next);
  };
  const toPointer = ({ clientX, currentTarget }: PointerEvent) => {
    const { left, width } = currentTarget.getBoundingClientRect();
    put(min + ((clientX - left - 6) / (width - 12)) * (max - min));
  };
  const onPointerDown = (event: PointerEvent) => {
    if (off || event.button !== 0) return;
    event.currentTarget.setPointerCapture(event.pointerId);
    toPointer(event);
  };
  const onKeyDown = (event: KeyboardEvent) => {
    if (off || event.metaKey || event.ctrlKey || event.altKey) return;
    const far = Math.max(step, (max - min) / 10);
    const one = event.shiftKey ? far : step;
    const by = { ArrowRight: one, ArrowUp: one, ArrowLeft: -one, ArrowDown: -one, PageUp: far, PageDown: -far, Home: -Infinity, End: Infinity }[event.key];
    if (by === undefined) return;
    event.preventDefault();
    event.stopPropagation();
    put(held.current + by);
  };
  return (
    <div
      className="vis-slider"
      role="slider"
      tabIndex={off ? -1 : 0}
      aria-disabled={off || undefined}
      aria-label={label}
      aria-valuemin={min}
      aria-valuemax={max}
      aria-valuenow={value}
      aria-valuetext={spoken}
      data-drive={`visual-${drive}`}
      style={{ "--at": max > min ? (value - min) / (max - min) : 0 } as CSSProperties}
      onPointerDown={onPointerDown}
      onPointerMove={(event) => event.currentTarget.hasPointerCapture(event.pointerId) && toPointer(event)}
      onKeyDown={onKeyDown}
    >
      <i />
    </div>
  );
}
