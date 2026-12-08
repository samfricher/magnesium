import { createElement, forwardRef, useEffect, useImperativeHandle, useRef, useState } from "react";

import { fieldShortcuts } from "../maths";

export type MathsFieldHandle = {
  focus: () => void;
  latex: () => string;
  clear: () => void;
};

type Field = HTMLElement & {
  mathVirtualKeyboardPolicy: string;
  inlineShortcuts: Record<string, unknown>;
  menuItems: unknown[];
  popoverPolicy: string;
  smartMode: boolean;
  getValue: (format: string) => string;
  setValue: (value: string) => void;
  executeCommand: (command: unknown) => boolean;
};

let loading: Promise<void> | null = null;
let loaded = false;

export function loadMathsField(): Promise<void> {
  if (loading) return loading;
  const from = performance.now();
  loading = Promise.all([import("mathlive"), import("mathlive/fonts.css")]).then(([lib]) => {
    lib.MathfieldElement.fontsDirectory = null;
    lib.MathfieldElement.soundsDirectory = null;
    loaded = true;
    performance.measure("maths-field-load", { start: from });
  });
  return loading;
}

type Props = {
  label: string;
  initial?: string;
  onChange: (latex: string) => void;
  onKey: (event: KeyboardEvent, empty: boolean) => void;
};

export const MathsField = forwardRef<MathsFieldHandle, Props>(function MathsField(props, ref) {
  const [ready, setReady] = useState(loaded);
  const field = useRef<Field | null>(null);
  const latest = useRef(props);
  latest.current = props;

  useEffect(() => {
    let live = true;
    void loadMathsField().then(() => live && setReady(true));
    return () => {
      live = false;
    };
  }, []);

  useEffect(() => {
    const el = field.current;
    if (!ready || !el) return;
    el.mathVirtualKeyboardPolicy = "manual";
    el.popoverPolicy = "off";
    el.smartMode = false;
    el.menuItems = [];
    el.inlineShortcuts = fieldShortcuts(el.inlineShortcuts);
    if (latest.current.initial) {
      el.setValue(latest.current.initial);
      if (latest.current.initial.includes("\\placeholder")) {
        el.executeCommand("moveToMathfieldStart");
        el.executeCommand("moveToNextPlaceholder");
      } else el.executeCommand("moveToMathfieldEnd");
    }
    const onInput = () => latest.current.onChange(el.getValue("latex"));
    const onKey = (event: KeyboardEvent) => latest.current.onKey(event, el.getValue("latex").trim() === "");
    let tries = 40;
    let frame = 0;
    const take = () => {
      frame = 0;
      if (document.activeElement === el || tries-- <= 0) return;
      el.focus();
      if (document.activeElement !== el) el.shadowRoot?.querySelector<HTMLElement>("[part=keyboard-sink]")?.focus({ preventScroll: true });
      if (document.activeElement !== el) frame = requestAnimationFrame(take);
    };
    el.addEventListener("input", onInput);
    el.addEventListener("keydown", onKey, true);
    el.addEventListener("mount", take);
    take();
    return () => {
      if (frame) cancelAnimationFrame(frame);
      el.removeEventListener("input", onInput);
      el.removeEventListener("keydown", onKey, true);
      el.removeEventListener("mount", take);
    };
  }, [ready]);

  useImperativeHandle(ref, () => ({
    focus: () => field.current?.focus(),
    latex: () => field.current?.getValue("latex") ?? "",
    clear: () => {
      field.current?.setValue("");
      latest.current.onChange("");
    },
  }));

  if (!ready) return <span className="field maths-field waiting" aria-hidden="true" />;
  return createElement("math-field", { ref: field, class: "field maths-field", "data-drive": "maths-field", "aria-label": props.label, placeholder: "\\text{Maths here. esc goes back to words}" });
});
