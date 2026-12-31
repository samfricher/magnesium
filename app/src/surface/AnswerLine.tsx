import { forwardRef, useImperativeHandle, useLayoutEffect, useRef, useState } from "react";
import { flushSync } from "react-dom";
import { Annotation, Compartment, EditorState, Facet, Prec, StateField, type Range } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView, WidgetType, drawSelection, keymap, placeholder } from "@codemirror/view";
import { history, historyKeymap, insertNewline, standardKeymap } from "@codemirror/commands";

import { largeTex, readLine, texSpans } from "../maths";
import { renderPlain } from "../render";
import { composing, useLatest } from "../stable";

type Props = {
  value: string;
  reads: boolean;
  drive: string;
  label: string;
  placeholder: string;
  onChange: (value: string) => void;
  onKey: (event: KeyboardEvent, line: EditorView) => void;
  onPaste: (event: ClipboardEvent) => void;
};

const readsOn = Facet.define<boolean, boolean>({ combine: (values) => values.some(Boolean) });
const fromOutside = Annotation.define<boolean>();

class Drawn extends WidgetType {
  constructor(readonly tex: string) {
    super();
  }
  eq(other: Drawn): boolean {
    return other.tex === this.tex;
  }
  toDOM(): HTMLElement {
    const span = document.createElement("span");
    span.className = "line-maths";
    span.innerHTML = renderPlain(`$${largeTex(this.tex)}$`);
    for (const each of span.querySelectorAll("mi, mo, mn")) if (each.textContent === "\u25a1") each.classList.add("hole");
    return span;
  }
  ignoreEvent(): boolean {
    return false;
  }
}

function mathsIn(text: string): { from: number; to: number; tex: string }[] {
  if (text.trimStart().startsWith("/")) return [];
  const given = texSpans(text);
  const read = readLine(text, true).parts.flatMap(({ from, src, tex }) => (tex === null ? [] : [{ from, to: from + src.length, tex }]));
  return [...given, ...read.filter((part) => !given.some((span) => span.from < part.to && span.to > part.from))];
}

function draw(state: EditorState): DecorationSet {
  if (!state.facet(readsOn)) return Decoration.none;
  const { from, to, empty } = state.selection.main;
  const marks = mathsIn(state.doc.toString()).flatMap((part): Range<Decoration>[] => {
    const open = empty ? from > part.from && from < part.to : from < part.to && to > part.from;
    return open ? [] : [Decoration.replace({ widget: new Drawn(part.tex) }).range(part.from, part.to)];
  });
  return Decoration.set(marks, true);
}

const drawing = StateField.define<DecorationSet>({
  create: draw,
  update: (old, tr) => (tr.docChanged || tr.selection || tr.startState.facet(readsOn) !== tr.state.facet(readsOn) ? draw(tr.state) : old),
  provide: (field) => EditorView.decorations.from(field),
});

const KEYMAP = [
  { key: "Enter", run: insertNewline, shift: insertNewline },
  ...standardKeymap.filter((each) => each.key !== "Enter" && !/Page|Ctrl-v/.test(`${each.key ?? ""} ${each.mac ?? ""}`)),
  ...historyKeymap.filter((each) => each.key !== "Mod-u"),
];

function openFormula(event: MouseEvent, line: EditorView): boolean {
  const formula = event.target instanceof Element ? event.target.closest(".line-maths") : null;
  if (!formula || event.button !== 0 || event.detail > 1 || event.shiftKey) return false;
  const from = line.posAtDOM(formula);
  const length = mathsIn(line.state.doc.toString()).reduce((found, part) => (part.from === from ? part.to - from : found), 0);
  if (length < 2) return false;
  const { left, width } = formula.getBoundingClientRect();
  const at = Math.round(((event.clientX - left) / Math.max(width, 1)) * length);
  event.preventDefault();
  line.dispatch({ selection: { anchor: from + Math.min(length - 1, Math.max(1, at)) }, userEvent: "select.pointer" });
  line.focus();
  return true;
}

const shownBy = ({ reads, placeholder: hint, drive, label }: Props) => [
  readsOn.of(reads),
  placeholder(hint),
  EditorView.contentAttributes.of({
    "data-drive": drive,
    "aria-label": label,
    "aria-multiline": "true",
    spellcheck: "true",
    autocapitalize: "sentences",
    writingsuggestions: "false",
  }),
];

export const putWords = (line: EditorView, from: number, to: number, words: string): void =>
  line.dispatch({ changes: { from, to, insert: words }, selection: { anchor: from + words.length }, scrollIntoView: true, userEvent: "input" });

export function focusLine(line: EditorView): void {
  const picked = window.getSelection();
  if (!line.hasFocus && picked?.anchorNode && line.contentDOM.contains(picked.anchorNode)) picked.removeAllRanges();
  line.focus();
}

export const AnswerLine = forwardRef<EditorView | null, Props>(function AnswerLine(props, ref) {
  const host = useRef<HTMLDivElement>(null);
  const line = useRef<EditorView | null>(null);
  const latest = useLatest(props);
  const [part] = useState(() => new Compartment());

  useLayoutEffect(() => {
    if (!host.current) return;
    const made = new EditorView({
      parent: host.current,
      doc: latest.current.value,
      selection: { anchor: latest.current.value.length },
      extensions: [
        Prec.highest(
          EditorView.domEventHandlers({
            keydown(event, view) {
              if (composing(event)) return false;
              latest.current.onKey(event, view);
              return event.defaultPrevented;
            },
            paste(event) {
              latest.current.onPaste(event);
              return event.defaultPrevented;
            },
            mousedown: openFormula,
          }),
        ),
        history(),
        keymap.of(KEYMAP),
        EditorView.lineWrapping,
        drawSelection(),
        drawing,
        part.of(shownBy(latest.current)),
        EditorView.updateListener.of((update) => {
          if (!update.docChanged || update.transactions.some((tr) => tr.annotation(fromOutside))) return;
          flushSync(() => latest.current.onChange(update.state.doc.toString()));
        }),
      ],
    });
    line.current = made;
    return () => made.destroy();
  }, []);
  useImperativeHandle<EditorView | null, EditorView | null>(ref, () => line.current, []);

  useLayoutEffect(() => {
    const { current } = line;
    if (!current || current.state.doc.toString() === props.value) return;
    current.dispatch({ changes: { from: 0, to: current.state.doc.length, insert: props.value }, selection: { anchor: props.value.length }, annotations: fromOutside.of(true) });
  }, [props.value]);
  useLayoutEffect(() => {
    line.current?.dispatch({ effects: part.reconfigure(shownBy(props)) });
  }, [props.reads, props.placeholder, props.drive, props.label]);

  return <div ref={host} className="field" />;
});
