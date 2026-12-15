import { forwardRef, useEffect, useImperativeHandle, useLayoutEffect, useRef } from "react";
import { flushSync } from "react-dom";
import { Annotation, Compartment, EditorState, Facet, Prec, StateField, findClusterBreak, type Range, type TransactionSpec } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView, type KeyBinding, WidgetType, drawSelection, keymap, placeholder } from "@codemirror/view";
import { history, historyKeymap, insertNewline, standardKeymap } from "@codemirror/commands";

import { keepBox, type LineBox } from "../lineBox";
import { buildUp, largeTex, readLine, texSpans } from "../maths";
import { renderPlain } from "../render";
import { whenShown } from "../shown";

export type LineKey = {
  key: string;
  code: string;
  keyCode: number;
  metaKey: boolean;
  ctrlKey: boolean;
  altKey: boolean;
  shiftKey: boolean;
  isComposing: boolean;
  preventDefault: () => void;
  stopPropagation: () => void;
};

export type LinePaste = { clipboardData: DataTransfer | null; preventDefault: () => void };

type Props = {
  value: string;
  drawn: boolean;
  reads: boolean;
  className?: string;
  drive: string;
  label: string;
  placeholder: string;
  hidden?: boolean;
  row?: boolean;
  onChange: (value: string) => void;
  onKey?: (event: LineKey, box: LineBox) => void;
  takenKey?: (event: KeyboardEvent) => boolean;
  onPaste?: (event: LinePaste) => void;
  onBlur?: (to: HTMLElement | null) => void;
  onPress?: () => void;
  shown?: boolean;
};

const PlainLine = forwardRef<LineBox, Props>(function PlainLine(props, ref) {
  const el = useRef<HTMLTextAreaElement>(null);
  const box = useRef<LineBox | null>(null);
  const length = useRef(props.value.length);
  const shrunk = useRef(false);

  useLayoutEffect(() => {
    const area = el.current;
    if (!area) return;
    const made: LineBox = {
      el: area,
      value: () => area.value,
      from: () => area.selectionStart,
      to: () => area.selectionEnd,
      select: (from, to = from) => area.setSelectionRange(from, to),
      focus: () => area.focus({ preventScroll: true }),
      focused: () => document.activeElement === area,
      blur: () => area.blur(),
      put: (value) => {
        Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")!.set!.call(area, value);
        area.dispatchEvent(new Event("input", { bubbles: true }));
      },
    };
    box.current = made;
    return keepBox(made);
  }, []);
  useImperativeHandle(ref, () => box.current!, []);

  useLayoutEffect(() => {
    const area = el.current;
    if (!area) return;
    const text = props.value;
    if (text.length < length.current || text === "") shrunk.current = true;
    length.current = text.length;
    return whenShown(area, () => {
      if (shrunk.current) {
        const row = area.parentElement;
        if (row) row.style.minHeight = `${row.offsetHeight}px`;
        area.style.height = "auto";
        area.style.height = `${area.scrollHeight}px`;
        if (row) row.style.minHeight = "";
      } else if (area.scrollHeight > area.clientHeight) {
        area.style.height = `${area.scrollHeight}px`;
      }
      shrunk.current = false;
    });
  }, [props.value]);

  return (
    <textarea
      ref={el}
      className={`field${props.className ? ` ${props.className}` : ""}`}
      hidden={props.hidden}
      data-drive={props.drive}
      data-row={props.row ? "" : undefined}
      aria-label={props.label}
      rows={1}
      value={props.value}
      spellCheck
      placeholder={props.placeholder}
      onChange={(event) => props.onChange(event.target.value)}
      onKeyDown={(event) =>
        box.current &&
        props.onKey?.(
          {
            key: event.key,
            code: event.code,
            keyCode: event.keyCode,
            metaKey: event.metaKey,
            ctrlKey: event.ctrlKey,
            altKey: event.altKey,
            shiftKey: event.shiftKey,
            isComposing: event.nativeEvent.isComposing,
            preventDefault: () => event.preventDefault(),
            stopPropagation: () => event.stopPropagation(),
          },
          box.current,
        )
      }
      onPaste={(event) => props.onPaste?.(event)}
      onBlur={(event) => props.onBlur?.(event.relatedTarget as HTMLElement | null)}
      onMouseDown={() => props.onPress?.()}
    />
  );
});

const readsOn = Facet.define<boolean, boolean>({ combine: (values) => values.some(Boolean) });
const fromOutside = Annotation.define<boolean>();

class Drawn extends WidgetType {
  constructor(
    readonly tex: string,
    readonly src: string,
  ) {
    super();
  }
  eq(other: Drawn): boolean {
    return other.tex === this.tex;
  }
  toDOM(): HTMLElement {
    const span = document.createElement("span");
    span.className = "line-maths";
    span.dataset.src = this.src;
    span.innerHTML = renderPlain(`$${largeTex(this.tex)}$`);
    for (const each of span.querySelectorAll("mi, mo, mn")) if (each.textContent === "\u25a1") each.classList.add("hole");
    return span;
  }
  ignoreEvent(): boolean {
    return false;
  }
}

const walked = StateField.define<boolean>({
  create: () => false,
  update: (old, tr) => (tr.docChanged ? false : tr.selection && tr.isUserEvent("select") ? true : old),
});

function draw(state: EditorState): DecorationSet {
  if (!state.facet(readsOn)) return Decoration.none;
  const doc = state.doc;
  if (doc.line(1).text.trimStart().startsWith("/")) return Decoration.none;
  const picked = state.selection.main;
  const typing = !state.field(walked);
  const marks: Range<Decoration>[] = [];
  const given = texSpans(doc.toString());
  for (const span of given) {
    const open = picked.empty ? picked.head > span.from && picked.head < span.to : picked.from < span.to && picked.to > span.from;
    if (!open) marks.push(Decoration.replace({ widget: new Drawn(span.tex, doc.sliceString(span.from, span.to)) }).range(span.from, span.to));
  }
  for (let n = 1; n <= doc.lines; n++) {
    const line = doc.line(n);
    if (line.length === 0) continue;
    let at = line.from;
    for (const part of readLine(line.text, true).parts) {
      const length = part.kind === "text" ? part.text.length : part.src.length;
      if (part.kind === "maths" && !given.some((span) => span.from < at + length && span.to > at)) {
        const to = at + length;
        const within = picked.empty && picked.head > at && picked.head < to;
        const closing = within && typing && /^[)\]]+$/.test(doc.sliceString(picked.head, to));
        const open = picked.empty ? within && !closing : picked.from < to && picked.to > at;
        if (!open) {
          marks.push(Decoration.replace({ widget: new Drawn(part.tex, part.src) }).range(at, closing ? picked.head : to));
          if (closing) marks.push(Decoration.replace({}).range(picked.head, to));
        }
      }
      at += length;
    }
  }
  return Decoration.set(marks, true);
}

const drawing = StateField.define<DecorationSet>({
  create: draw,
  update: (old, tr) => (tr.docChanged || tr.selection || tr.startState.facet(readsOn) !== tr.state.facet(readsOn) ? draw(tr.state) : old),
  provide: (field) => EditorView.decorations.from(field),
});

const KEYS = standardKeymap.filter((each) => each.key !== "Enter" && !/Page|Ctrl-v/.test(`${each.key ?? ""} ${each.mac ?? ""}`));

const unless = (taken: () => boolean, keys: readonly KeyBinding[]): KeyBinding[] =>
  keys.map((each) => ({
    ...each,
    run: each.run && ((editor) => !taken() && each.run!(editor)),
    shift: each.shift && ((editor) => !taken() && each.shift!(editor)),
  }));

const DrawnLine = forwardRef<LineBox, Props>(function DrawnLine(props, ref) {
  const host = useRef<HTMLDivElement>(null);
  const view = useRef<EditorView | null>(null);
  const kept = useRef<EditorState | null>(null);
  const box = useRef<LineBox | null>(null);
  const latest = useRef(props);
  latest.current = props;
  const shown = props.shown !== false;
  const change = (spec: TransactionSpec) => {
    if (view.current) view.current.dispatch(spec);
    else if (kept.current) kept.current = kept.current.update(spec).state;
  };
  const built = useRef<{ after: string; raw: string; caret: number; at: number } | null>(null);
  const taken = useRef(false);
  const parts = useRef({ reads: new Compartment(), hint: new Compartment(), named: new Compartment() });

  const named = (given: Props) =>
    EditorView.contentAttributes.of({
      "data-drive": given.drive,
      "aria-label": given.label,
      "aria-multiline": "true",
      spellcheck: "true",
      autocapitalize: "sentences",
      writingsuggestions: "false",
      ...(given.row ? { "data-row": "" } : {}),
    });

  useLayoutEffect(() => {
    const { reads, hint, named: name } = parts.current;
    kept.current = EditorState.create({
      doc: latest.current.value,
      extensions: [
        Prec.highest(
          EditorView.domEventHandlers({
            keydown(event, editor) {
              taken.current = false;
              if (event.isComposing || event.keyCode === 229) return false;
              taken.current = latest.current.takenKey?.(event) === true;
              const undo = built.current;
              const picked = editor.state.selection.main;
              const plain = !event.metaKey && !event.ctrlKey && !event.altKey && !event.shiftKey;
              if (event.key === "Backspace" && plain && undo && picked.empty && picked.head === undo.at && editor.state.doc.toString() === undo.after) {
                event.preventDefault();
                built.current = null;
                editor.dispatch({ changes: { from: 0, to: undo.after.length, insert: undo.raw }, selection: { anchor: undo.caret }, userEvent: "delete.backward" });
                return true;
              }
              if (box.current) latest.current.onKey?.(event, box.current);
              return event.defaultPrevented;
            },
            paste(event) {
              latest.current.onPaste?.(event);
              return event.defaultPrevented;
            },
            blur(event) {
              latest.current.onBlur?.(event.relatedTarget as HTMLElement | null);
              return false;
            },
            mousedown(event, editor) {
              latest.current.onPress?.();
              const target = event.target instanceof Element ? event.target.closest<HTMLElement>(".line-maths") : null;
              if (!target || event.button !== 0 || event.detail > 1 || event.shiftKey) return false;
              const from = editor.posAtDOM(target);
              let to = -1;
              editor.state.field(drawing).between(from, from, (start, end) => {
                if (start === from) to = end;
              });
              if (to - from < 2) return false;
              const rect = target.getBoundingClientRect();
              const across = rect.width > 0 ? (event.clientX - rect.left) / rect.width : 1;
              const text = editor.state.sliceDoc(from, to);
              const aimed = Math.min(to - from - 1, Math.max(1, Math.round(across * (to - from))));
              let edge = 0;
              while (edge < aimed) edge = findClusterBreak(text, edge);
              if (edge >= text.length) return false;
              event.preventDefault();
              editor.dispatch({ selection: { anchor: from + edge }, userEvent: "select.pointer" });
              editor.focus();
              return true;
            },
          }),
        ),
        EditorView.inputHandler.of((editor, from, to, text) => {
          built.current = null;
          if (!editor.state.facet(readsOn) || editor.composing || from !== to) return false;
          const doc = editor.state.doc.toString();
          const before = doc.slice(0, from) + text;
          const after = doc.slice(to);
          if ((before + after).trimStart().startsWith("/")) return false;
          const shown = buildUp(before, text);
          if (shown === null) return false;
          let same = 0;
          while (same < from && same < shown.length && doc[same] === shown[same]) same += 1;
          editor.dispatch({ changes: { from: same, to, insert: shown.slice(same) }, selection: { anchor: shown.length }, userEvent: "input.type", scrollIntoView: true });
          built.current = { after: shown + after, raw: before + after, caret: before.length, at: shown.length };
          return true;
        }),
        history(),
        keymap.of(unless(() => taken.current, [{ key: "Enter", run: insertNewline, shift: insertNewline }, ...KEYS, ...historyKeymap])),
        EditorView.lineWrapping,
        drawSelection(),
        walked,
        drawing,
        reads.of(readsOn.of(latest.current.reads)),
        hint.of(placeholder(latest.current.placeholder)),
        name.of(named(latest.current)),
        EditorView.updateListener.of((update) => {
          if (!update.docChanged || update.transactions.some((tr) => tr.annotation(fromOutside))) return;
          const value = update.state.doc.toString();
          flushSync(() => latest.current.onChange(value));
        }),
      ],
    });
    const now = () => view.current?.state ?? kept.current!;
    box.current = {
      get el() {
        return view.current?.contentDOM ?? host.current!;
      },
      value: () => now().doc.toString(),
      from: () => now().selection.main.from,
      to: () => now().selection.main.to,
      select: (from, to = from) => {
        const end = now().doc.length;
        change({ selection: { anchor: Math.min(from, end), head: Math.min(to, end) } });
        view.current?.requestMeasure({
          read: (editor) => ({ caret: editor.coordsAtPos(editor.state.selection.main.head), shown: editor.scrollDOM.getBoundingClientRect() }),
          write: ({ caret, shown }, editor) => {
            if (!caret) return;
            if (caret.bottom > shown.bottom) editor.scrollDOM.scrollTop += caret.bottom - shown.bottom;
            else if (caret.top < shown.top) editor.scrollDOM.scrollTop -= shown.top - caret.top;
          },
        });
      },
      focus: () => {
        const editor = view.current;
        if (!editor) return;
        const picked = window.getSelection();
        if (picked && picked.rangeCount > 0 && document.activeElement !== editor.contentDOM && editor.contentDOM.contains(picked.anchorNode)) picked.removeAllRanges();
        editor.focus();
      },
      focused: () => view.current !== null && document.activeElement === view.current.contentDOM,
      blur: () => view.current?.contentDOM.blur(),
      put: (value) => {
        built.current = null;
        change({ changes: { from: 0, to: now().doc.length, insert: value }, selection: { anchor: value.length }, userEvent: "input.type" });
        if (!view.current) latest.current.onChange(value);
      },
    };
  }, []);
  useImperativeHandle(ref, () => box.current!, []);

  useLayoutEffect(() => {
    const parent = host.current;
    if (!parent || !shown || !kept.current || !box.current) return;
    const made = new EditorView({ parent, state: kept.current });
    view.current = made;
    const forget = keepBox(box.current);
    return () => {
      kept.current = made.state;
      forget();
      made.destroy();
      view.current = null;
    };
  }, [shown]);

  useLayoutEffect(() => {
    const state = view.current?.state ?? kept.current;
    if (!state) return;
    const doc = state.doc.toString();
    const next = props.value;
    if (next === doc) return;
    let head = 0;
    while (head < doc.length && head < next.length && doc[head] === next[head]) head += 1;
    let tail = 0;
    while (tail < doc.length - head && tail < next.length - head && doc[doc.length - 1 - tail] === next[next.length - 1 - tail]) tail += 1;
    built.current = null;
    change({ changes: { from: head, to: doc.length - tail, insert: next.slice(head, next.length - tail) }, annotations: fromOutside.of(true) });
  }, [props.value]);

  useEffect(() => {
    change({ effects: parts.current.reads.reconfigure(readsOn.of(props.reads)) });
  }, [props.reads]);
  useEffect(() => {
    change({ effects: parts.current.hint.reconfigure(placeholder(props.placeholder)) });
  }, [props.placeholder]);
  useEffect(() => {
    change({ effects: parts.current.named.reconfigure(named(props)) });
  }, [props.drive, props.label, props.row]);

  return <div ref={host} className={`field drawn${props.className ? ` ${props.className}` : ""}`} hidden={props.hidden} />;
});

export const AnswerLine = forwardRef<LineBox, Props>(function AnswerLine(props, ref) {
  return props.drawn ? <DrawnLine ref={ref} {...props} /> : <PlainLine ref={ref} {...props} />;
});
