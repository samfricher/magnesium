import type { MathfieldElement } from "mathlive";
import { createElement, forwardRef, useEffect, useImperativeHandle, useRef, useState } from "react";

import { fieldShortcuts } from "../maths";
import { useLatest } from "../stable";
import { addMathsFonts } from "./mathsFonts";

export type MathsFieldHandle = {
  focus: () => void;
  latex: () => string | null;
  toPlaceholder: (back: boolean) => boolean;
  type: (char: string) => boolean;
};

let loading: Promise<void> | null = null;
let loaded = false;

const loadMathsField = () =>
  (loading ??= Promise.all([import("mathlive"), addMathsFonts()]).then(([lib]) => {
    lib.MathfieldElement.fontsDirectory = null;
    lib.MathfieldElement.soundsDirectory = null;
    loaded = true;
  }));

type Props = {
  initial: string;
  takes: boolean;
  onChange: (latex: string) => void;
  onKey: (event: KeyboardEvent, empty: boolean) => void;
};

function focusOn(el: MathfieldElement): boolean {
  el.focus();
  if (document.activeElement !== el) el.shadowRoot?.querySelector<HTMLElement>("[part=keyboard-sink]")?.focus({ preventScroll: true });
  return document.activeElement === el;
}

export const MathsField = forwardRef<MathsFieldHandle, Props>(function MathsField(props, ref) {
  const [ready, setReady] = useState(loaded);
  const field = useRef<MathfieldElement | null>(null);
  const latest = useLatest(props);

  useEffect(() => void loadMathsField().then(() => setReady(true)), []);

  useEffect(() => {
    const el = field.current;
    if (!ready || !el) return;
    const { initial, takes } = latest.current;
    el.mathVirtualKeyboardPolicy = "manual";
    el.popoverPolicy = "off";
    el.menuItems = [];
    el.inlineShortcuts = fieldShortcuts(el.inlineShortcuts);
    if (initial) {
      el.setValue(initial);
      const blank = initial.includes("\\placeholder");
      el.executeCommand(blank ? "moveToMathfieldStart" : "moveToMathfieldEnd");
      if (blank) el.executeCommand("moveToNextPlaceholder");
    }
    const over = new AbortController();
    let tries = takes ? 40 : 0;
    const take = () => {
      if (over.signal.aborted || tries-- <= 0 || document.activeElement === el) return;
      if (!focusOn(el)) requestAnimationFrame(take);
    };
    el.addEventListener("input", () => latest.current.onChange(el.getValue("latex")), { signal: over.signal });
    el.addEventListener("keydown", (event) => latest.current.onKey(event, el.getValue("latex").trim() === ""), { capture: true, signal: over.signal });
    el.addEventListener("mount", take, { signal: over.signal });
    take();
    return () => over.abort();
  }, [ready]);

  useImperativeHandle(ref, () => ({
    focus: () => void (field.current && focusOn(field.current)),
    latex: () => field.current?.getValue("latex") ?? null,
    toPlaceholder: (back) => {
      const el = field.current;
      if (!el) return false;
      const at = el.selection;
      let left = false;
      const stay = (event: Event) => {
        left = true;
        event.preventDefault();
      };
      el.addEventListener("move-out", stay);
      const moved = el.executeCommand(back ? "moveToPreviousPlaceholder" : "moveToNextPlaceholder");
      el.removeEventListener("move-out", stay);
      if (moved && !left) return true;
      el.selection = at;
      return false;
    },
    type: (char) => {
      const el = field.current;
      if (!el) return false;
      el.focus();
      const ends = el.selection.ranges.flat();
      const over = Math.min(...ends) !== Math.max(...ends) && !/^\\placeholder\{[^{}]*\}$/.test(el.getValue(el.selection, "latex"));
      if (over) el.position = Math.max(...ends);
      el.executeCommand(["typedText", char, { focus: true, feedback: false, simulateKeystroke: true }]);
      return true;
    },
  }));

  if (!ready) return <span className="field maths-field waiting" aria-hidden="true" />;
  return createElement("math-field", { ref: field, class: "field maths-field", "data-drive": "maths-field", "aria-label": "Your answer in maths", placeholder: "\\text{Maths here. esc goes back to words}" });
});
