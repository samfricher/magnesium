import { forwardRef, memo, useEffect, useImperativeHandle, useLayoutEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import type { ReactNode } from "react";

import { CONFIDENCE, holdsWords, NO_DRAFT, onTheLine, saysSomething, type Confidence, type Draft } from "../draft";
import { bareLine as bare, sentWords, STUCK, type Role, type SourceState } from "../lesson";
import type { Signals } from "../types";
import { buildUp, enclosed, fieldFromLine, fieldMaths, findSymbols, lineFromTex, mathsAmongWords, previewOf, putFor, sentMaths, typeOnto, wordsFor, type MathsFound } from "../maths";
import { takeWords } from "../lineWords";
import { flushPlaces, keepPlace, type KeyAction, type MathsWay } from "../prefs";
import { renderPlain } from "../render";
import { selecting } from "../selection";
import type { LineBox } from "../lineBox";
import { AnswerLine, type LineKey, type LinePaste } from "./AnswerLine";
import { LineMenu, type LineRow } from "./LineMenu";
import { MathsField, type MathsFieldHandle } from "./MathsField";

export type Sending = { text: string; role: Role; signals?: Signals; draft: Draft };

export type MemoryControl = { on: boolean; practice: boolean; turn: (on: boolean) => void };

const SURE_WORDS: Record<Confidence, string> = { sure: "Sure", unsure: "Unsure", guess: "Guess" };

const SYMBOLS: { show: string; name: string; insert: string; tex?: boolean }[] = [
  { show: "x̄", name: "x bar", insert: "x̄" },
  { show: "σ", name: "sigma", insert: "σ" },
  { show: "μ", name: "mu", insert: "μ" },
  { show: "√", name: "square root", insert: "√" },
  { show: "x₂", name: "subscript", insert: "_{|}", tex: true },
  { show: "x²", name: "superscript", insert: "^{|}", tex: true },
  { show: "≤", name: "less than or equal to", insert: "≤" },
  { show: "≥", name: "greater than or equal to", insert: "≥" },
  { show: "±", name: "plus or minus", insert: "±" },
  { show: "×", name: "times", insert: "×" },
  { show: "÷", name: "divided by", insert: "÷" },
  { show: "∑", name: "sum", insert: "∑" },
  { show: "≠", name: "not equal to", insert: "≠" },
  { show: "≈", name: "approximately", insert: "≈" },
  { show: "∞", name: "infinity", insert: "∞" },
  { show: "a⁄b", name: "fraction", insert: "\\frac{|}{}", tex: true },
];

function inMath(before: string): boolean {
  let display = false;
  let inline = false;
  for (let i = 0; i < before.length; i++) {
    const c = before[i];
    if (c === "\\") i += 1;
    else if (c === "$" && before[i + 1] === "$" && !inline) {
      display = !display;
      i += 1;
    } else if (c === "$" && !display) inline = !inline;
  }
  return display || inline;
}

const composing = (event: LineKey) => event.isComposing || event.keyCode === 229;

export const fileName = (path: string) => path.split("/").pop() ?? path;

export type ComposerHandle = {
  focus: () => void;
  pick: () => void;
  add: (saved: string[]) => void;
  toggleSymbols: () => void;
  write: (chars: string, passage?: string) => void;
  draft: () => Draft;
  put: (draft: Draft, take: boolean) => void;
  unqueue: () => void;
  go: () => boolean;
  holds: () => boolean;
};

type Props = {
  role: Role;
  placeKey: string | null;
  initial: Draft;
  active: boolean;
  busy: boolean;
  paused: boolean;
  taskOpen: boolean;
  besideTask?: boolean;
  memory?: MemoryControl | null;
  source?: SourceState | null;
  label?: string | null;
  maths?: MathsWay;
  taskMaths?: string[];
  placeholder?: string;
  end?: { keys: string; what: string } | null;
  toolBeside?: ReactNode;
  more?: LineRow[];
  moreHeld?: boolean;
  onMenuClosed?: () => void;
  onMenuOpened?: () => void;
  onTakePhoto?: (at: { x: number; y: number }, working: boolean) => void;
  keyFor?: (action: KeyAction) => string;
  takenKey?: (event: KeyboardEvent) => boolean;
  shown?: boolean;
  stopKey?: string;
  onSend: (sending: Sending) => void;
  onQueue?: (waiting: boolean) => void;
  onNote: (text: string) => void;
  onAttach: (paths: string[], working: boolean) => Promise<string[]>;
  onPasteImage?: (name: string, bytes: Uint8Array, working: boolean) => Promise<string>;
  onPick: () => Promise<string[]>;
  onHelp?: (words: string, signals: Signals) => void;
  onStop?: () => void;
  stopWords?: string;
  cardWaits?: boolean;
  onEmptyReturn?: () => void;
  onWrite?: () => void;
  onEdit?: () => void;
  onPutAway?: () => void;
  onLeftEmpty?: () => void;
  onAcross?: () => void;
  onGone?: (draft: Draft) => void;
  onLate?: (saved: string[]) => void;
};

export function MemorySwitch({ on, practice, turn, stop }: MemoryControl & { stop?: boolean }) {
  return (
    <span className="memory">
      <button
        type="button"
        role="switch"
        aria-checked={on}
        className={`memory-switch${on ? " on" : ""}`}
        data-drive="from-memory"
        data-stop={stop ? "" : undefined}
        title={on ? "The lesson’s links and the document beside it are closed" : undefined}
        onMouseDown={(event) => event.preventDefault()}
        onClick={() => turn(!on)}
      >
        <span className="memory-track" aria-hidden="true" />
        From memory
      </button>
      {practice && (
        <span className="memory-note" data-role="memory-note">
          counts as practice
        </span>
      )}
    </span>
  );
}

export const Composer = memo(
  forwardRef<ComposerHandle, Props>(function Composer(props, ref) {
    const rest = props.role === "rest";
    const way: MathsWay = rest ? "plain" : (props.maths ?? "plain");
    const [draft, setDraft] = useState<Draft>(() => (way === "plain" ? onTheLine(props.initial) : props.initial));
    const { text, quote, files, confidence, asTyped } = draft;
    const [cramped, setCramped] = useState(false);
    const [queued, setQueued] = useState(false);
    const [symbols, setSymbols] = useState(false);
    const [fieldOpen, setFieldOpen] = useState(draft.field !== null);
    const [fieldBelow, setFieldBelow] = useState(!bare(draft.text));
    const [fieldStart, setFieldStart] = useState(draft.field ?? "");
    const [fieldMade, setFieldMade] = useState(0);
    const [query, setQuery] = useState("");
    const [picked, setPicked] = useState(0);
    const findBox = useRef<HTMLInputElement>(null);
    const lineCaret = useRef<{ from: number; to: number } | null>(null);
    const slashed = useRef(false);
    const pairs = useRef(0);
    const mathsField = useRef<MathsFieldHandle>(null);
    const fieldTakes = useRef(props.active && !props.paused);
    const going = useRef(false);
    const gone = useRef(false);
    const reads = way === "built" && !asTyped;
    const [menu, setMenu] = useState<"stuck" | "more" | null>(null);
    const stuckRef = useRef<HTMLButtonElement>(null);
    const moreRef = useRef<HTMLButtonElement>(null);
    const row = useRef<HTMLDivElement>(null);
    const veilHost = useRef<HTMLElement | null>(null);
    const box = useRef<LineBox>(null);
    const caretAt = useRef<number | null>(null);
    const latest = useRef(props);
    latest.current = props;
    const held = useRef(draft);
    held.current = draft;

    useLayoutEffect(() => {
      if (caretAt.current === null || !box.current) return;
      box.current.focus();
      box.current.select(caretAt.current);
      caretAt.current = null;
    });

    useEffect(() => {
      if (!props.active || props.paused) return;
      const el = box.current;
      if (!el) return;
      const active = document.activeElement;
      if (el.focused()) return;
      if (active && active !== document.body && active.closest(".card, .line-tools, .line-menu, .model-list, .symbols, .attached, .panel.side, .maths-field, .maths-words, .answer-row, .vis")) return;
      if (selecting()) return;
      if (fieldOpen) return mathsField.current?.focus();
      el.focus();
      el.select(el.value().length);
    }, [props.active, props.paused, props.busy]);

    const finding = way === "built" && symbols && !fieldOpen;
    useLayoutEffect(() => {
      if (finding) findBox.current?.focus({ preventScroll: true });
    }, [finding]);

    const set = (part: Partial<Draft>) => {
      held.current = { ...held.current, ...part };
      setDraft(held.current);
      const { placeKey, role } = latest.current;
      if (placeKey) keepPlace(placeKey, role === "answer" ? { answer: held.current } : { line: held.current });
    };

    const change = (value: string) => {
      const was = held.current;
      set({ text: value, ...(bare(value) && was.files.length === 0 && was.field === null ? { confidence: null } : {}), ...(value === "" ? { asTyped: false } : {}) });
      if (bare(value) !== bare(was.text)) latest.current.onEdit?.();
      if (value !== "") latest.current.onWrite?.();
    };

    const fieldChanged = (latex: string) => set({ field: latex.trim() === "" ? null : latex });

    useLayoutEffect(() => {
      if (way !== "plain" || !fieldOpen) return;
      setFieldOpen(false);
      setFieldStart("");
      set(onTheLine(held.current));
    }, [way]);

    const inField = way === "built" && fieldOpen && draft.field !== null;
    const said = inField ? `${text.trim()} $${draft.field}$`.trim() : text;
    const typed = !bare(said);
    const content = typed || files.length > 0;
    const command = text.trimStart().startsWith("/");
    const draws = useMemo(() => reads && !command && text.split("\n").some((each) => previewOf(each, true) !== null), [reads, text, command]);
    const amongWords = useMemo(() => draws && mathsAmongWords(text), [draws, text]);
    const fieldOnLine = way === "built" && fieldOpen && !fieldBelow;
    const words = useMemo(
      () => (way === "plain" || !props.taskOpen || finding ? [] : wordsFor(props.taskMaths ?? [], fieldOpen)),
      [way, props.taskOpen, props.taskMaths, finding, fieldOpen],
    );
    const found = useMemo(() => (finding ? findSymbols(query, props.taskMaths ?? []) : []), [finding, query, props.taskMaths]);
    useEffect(() => {
      if (held.current.confidence !== null && !saysSomething(held.current)) set({ confidence: null });
    }, [content]);

    const answers = props.role === "answer" || (props.role === "line" && props.taskOpen);
    const sures = answers || (props.role === "chat" && props.besideTask === true);
    useEffect(() => {
      if (!sures && held.current.confidence !== null) set({ confidence: null });
    }, [sures]);

    const send = (force = false) => {
      const { role, busy, taskOpen } = latest.current;
      if (!content) {
        if (latest.current.onEmptyReturn) latest.current.onEmptyReturn();
        else if (role === "rest") latest.current.onSend({ text: "", role, draft: NO_DRAFT });
        return;
      }
      if (busy && !force) {
        going.current = true;
        setQueued(true);
        latest.current.onQueue?.(true);
        backToWords();
        return;
      }
      going.current = false;
      latest.current.onQueue?.(false);
      const { source } = latest.current;
      let line = text;
      let expr: string | null = null;
      let given = draft;
      if (reads && !command) {
        const drawn = sentMaths(text);
        line = drawn.text;
        expr = drawn.expr;
      }
      if (inField) {
        const latex = mathsField.current?.latex() ?? draft.field ?? "";
        const drawn = fieldMaths(latex);
        given = { ...draft, field: latex };
        expr = line.trim() === "" ? drawn.expr : null;
        line = [line.trim(), "$" + drawn.tex + "$"].filter((each) => each !== "").join(" ");
      }
      latest.current.onSend({ ...sentWords({ role, text: line, files, quote, confidence, source: source ?? null, expr, taskOpen, besideTask: latest.current.besideTask }), role, draft: given });
      set(NO_DRAFT);
      flushPlaces();
      setQueued(false);
      setSymbols(false);
      setQuery("");
      setPicked(0);
      setMenu(null);
      pairs.current = 0;
      slashed.current = false;
      if (fieldOpen) {
        setFieldOpen(false);
        setFieldStart("");
        setFieldBelow(false);
        caretAt.current = 0;
      }
    };

    useLayoutEffect(() => {
      gone.current = false;
      return () => {
        gone.current = true;
        latest.current.onQueue?.(false);
        if (holdsWords(held.current)) latest.current.onGone?.(held.current);
      };
    }, []);

    const add = (saved: string[]) => {
      if (saved.length === 0) return;
      if (gone.current) return latest.current.onLate?.(saved);
      set({ files: [...held.current.files, ...saved.filter((path) => !held.current.files.includes(path))] });
      latest.current.onWrite?.();
    };

    const working = () => latest.current.role === "answer" || (latest.current.role === "line" && latest.current.taskOpen && held.current.quote === null);

    const pick = async () => {
      latest.current.onWrite?.();
      try {
        const picked = await latest.current.onPick();
        if (picked.length > 0) add(await latest.current.onAttach(picked, working()));
      } catch (error) {
        latest.current.onNote(String(error));
      }
      box.current?.focus();
    };

    useEffect(() => {
      if (!props.placeKey || props.role === "answer") return;
      return takeWords(props.placeKey, {
        text: () => held.current.text,
        write: (next) => {
          caretAt.current = next.length;
          change(next);
        },
      });
    }, [props.placeKey]);

    useImperativeHandle(ref, () => ({
      focus: () => box.current?.focus(),
      pick: () => void pick(),
      add,
      toggleSymbols: () => {
        latest.current.onWrite?.();
        toggleMaths();
      },
      write: (chars, passage) => {
        if (passage) set({ quote: passage });
        if (chars.length === 1 && fieldOpen && mathsField.current?.type(chars)) return latest.current.onWrite?.();
        const next = held.current.text + chars;
        if (chars === "") backToWords();
        else {
          caretAt.current = next.length;
          setFieldBelow(!bare(next));
          change(next);
        }
        latest.current.onWrite?.();
      },
      draft: () => held.current,
      put: (given, take) => {
        const was = held.current;
        const next = way === "plain" ? onTheLine(given) : given;
        going.current = false;
        setQueued(false);
        latest.current.onQueue?.(false);
        setSymbols(false);
        setQuery("");
        set(next);
        setFieldBelow(!bare(next.text));
        if (next.field !== null && next.field !== was.field) {
          fieldTakes.current = take;
          setFieldStart(next.field);
          setFieldMade((n) => n + 1);
          setFieldOpen(true);
        } else if (next.field === null && was.field !== null) {
          setFieldOpen(false);
          setFieldStart("");
        }
        if (!take) return;
        if (next.field === null) caretAt.current = next.text.length;
        latest.current.onWrite?.();
      },
      unqueue: () => {
        going.current = false;
        setQueued(false);
        latest.current.onQueue?.(false);
      },
      go: () => {
        if (!going.current) return false;
        if (!content) {
          going.current = false;
          setQueued(false);
          return false;
        }
        send(true);
        return true;
      },
      holds: () => holdsWords(held.current),
    }));

    const closeField = () => {
      const latex = mathsField.current?.latex() ?? held.current.field ?? "";
      const line = held.current.text;
      setFieldOpen(false);
      setFieldStart("");
      set({ field: null });
      if (latex.trim() === "") {
        caretAt.current = line.length;
        return;
      }
      const back = lineFromTex(latex);
      const head = line === "" || /\s$/.test(line) ? line : `${line} `;
      const next = back.startsWith("$") ? `${head}${back} ` : typeOnto(head, `${back} `);
      caretAt.current = next.length;
      change(next);
    };

    const openField = () => {
      const moved = asTyped || held.current.text.trimStart().startsWith("/") ? null : fieldFromLine(held.current.text);
      const line = moved ? moved.before : held.current.text;
      slashed.current = false;
      setSymbols(false);
      setQuery("");
      setPicked(0);
      setFieldStart(moved ? moved.tex : "");
      set({ asTyped: false, field: moved ? moved.tex : null });
      if (moved) change(line);
      setFieldBelow(!bare(line));
      fieldTakes.current = true;
      setFieldOpen(true);
    };

    const closeFind = (literal = false) => {
      const at = lineCaret.current;
      const line = held.current.text;
      const kept = literal && slashed.current && at ? `\\${query}` : "";
      slashed.current = false;
      setSymbols(false);
      setQuery("");
      setPicked(0);
      if (kept !== "" && at) {
        caretAt.current = at.from + kept.length;
        change(line.slice(0, at.from) + kept + line.slice(at.to));
        return;
      }
      caretAt.current = at?.to ?? line.length;
    };

    const toggleMaths = () => {
      if (way === "plain") return void setSymbols((open) => !open);
      if (fieldOpen) return closeField();
      if (symbols) return closeFind();
      const el = box.current;
      lineCaret.current = el ? { from: el.from(), to: el.to() } : null;
      slashed.current = false;
      setSymbols(true);
    };

    const putWord = (type: string) => {
      const el = box.current;
      if (fieldOpen || !el) return;
      const line = held.current.text;
      const { put, tight } = putFor(type);
      const head = line.slice(0, el.from());
      const shown = tight ? head + put : typeOnto(head, put);
      caretAt.current = shown.length;
      change(shown + line.slice(el.to()));
    };

    const putFound = (each: MathsFound) => {
      const line = held.current.text;
      const at = lineCaret.current ?? { from: line.length, to: line.length };
      const shown = each.tight ? line.slice(0, at.from) + each.put : typeOnto(line.slice(0, at.from), each.put);
      slashed.current = false;
      setSymbols(false);
      setQuery("");
      setPicked(0);
      caretAt.current = shown.length;
      change(shown + line.slice(at.to));
    };

    const onFindKey = (event: React.KeyboardEvent<HTMLInputElement>) => {
      if (event.nativeEvent.isComposing) return;
      const plain = !event.metaKey && !event.ctrlKey && !event.altKey && !event.shiftKey;
      if (!plain) return;
      if (event.key === "Enter") {
        event.preventDefault();
        const each = found[picked] ?? found[0];
        if (each) putFound(each);
        else closeFind();
      } else if (event.key === "Escape" || (event.key === "Backspace" && query === "")) {
        event.preventDefault();
        event.stopPropagation();
        closeFind(event.key === "Escape");
      } else if (event.key === "ArrowDown" || event.key === "ArrowUp" || (query === "" && (event.key === "ArrowRight" || event.key === "ArrowLeft"))) {
        event.preventDefault();
        const step = event.key === "ArrowDown" || event.key === "ArrowRight" ? 1 : -1;
        setPicked((old) => (found.length === 0 ? 0 : (old + step + found.length) % found.length));
      } else if (event.key === "Tab") {
        event.preventDefault();
        openField();
      }
    };

    const onFieldKey = (event: KeyboardEvent, empty: boolean) => {
      if (event.isComposing) return;
      const plain = !event.metaKey && !event.ctrlKey && !event.altKey && !event.shiftKey;
      if (event.key === "Enter" && plain) {
        event.preventDefault();
        event.stopPropagation();
        send();
        return;
      }
      if (event.key === "Tab" && !event.metaKey && !event.ctrlKey && !event.altKey) {
        if (!mathsField.current?.toPlaceholder(event.shiftKey) && !event.shiftKey && !toRow()) return;
        event.preventDefault();
        event.stopPropagation();
        return;
      }
      if ((event.key === "Escape" && plain) || (event.key === "Backspace" && plain && empty)) {
        event.preventDefault();
        event.stopPropagation();
        closeField();
      }
    };

    const onPaste = (event: LinePaste) => {
      const data = event.clipboardData;
      if (!data) return;
      const images = Array.from(data.files).filter((file) => file.type.startsWith("image/") || file.type === "application/pdf");
      if (images.length === 0 || !latest.current.onPasteImage) return;
      if (data.getData("text/plain").trim() === "") event.preventDefault();
      void (async () => {
        for (const file of images) {
          try {
            const bytes = new Uint8Array(await file.arrayBuffer());
            const name = file.name && file.name !== "image.png" ? file.name : `Pasted ${new Date().toTimeString().slice(0, 5).replace(":", ".")}.${file.type.split("/")[1] ?? "png"}`;
            add([await latest.current.onPasteImage!(name, bytes, working())]);
          } catch (error) {
            latest.current.onNote(String(error));
          }
        }
      })();
    };

    const insert = (symbol: (typeof SYMBOLS)[number]) => {
      const el = box.current;
      if (!el) return;
      const from = el.from();
      const to = el.to();
      if (!symbol.tex) {
        caretAt.current = from + symbol.insert.length;
        change(`${text.slice(0, from)}${symbol.insert}${text.slice(to)}`);
        return;
      }
      const mark = symbol.insert.indexOf("|");
      const picked = text.slice(from, to);
      const snippet = `${symbol.insert.slice(0, mark)}${picked}${symbol.insert.slice(mark + 1)}`;
      const wrap = inMath(text.slice(0, from)) ? "" : "$";
      caretAt.current = from + wrap.length + (picked === "" ? mark : snippet.length - 1);
      change(`${text.slice(0, from)}${wrap}${snippet}${wrap}${text.slice(to)}`);
    };

    const onKeyDown = (event: LineKey, el: LineBox) => {
      if (composing(event)) return;
      const plain = !event.metaKey && !event.ctrlKey && !event.altKey && !event.shiftKey;
      if (event.key === "Enter" && plain) {
        event.preventDefault();
        send();
        return;
      }
      if (event.key === "Tab" && plain && toRow()) {
        event.preventDefault();
        return;
      }
      const { onAcross, role } = latest.current;
      const edge = role === "answer" ? event.key === "ArrowDown" && el.from() === el.value().length : event.key === "ArrowUp" && el.to() === 0;
      if (onAcross && plain && edge) {
        event.preventDefault();
        onAcross();
        return;
      }
      if (event.key === "Tab" && event.shiftKey && !event.metaKey && !event.ctrlKey && !event.altKey && el.el.closest(".foot.asking")) {
        const choice = el.el.closest(".session")?.querySelector<HTMLElement>(".card .act");
        if (choice) {
          event.preventDefault();
          choice.focus();
          return;
        }
      }
      if (event.key === "Escape" && plain && !latest.current.busy && (symbols || menu || !rest)) {
        event.preventDefault();
        event.stopPropagation();
        if (symbols || menu) {
          setSymbols(false);
          setMenu(null);
          return;
        }
        el.blur();
        latest.current.onPutAway?.();
        return;
      }
      if (event.key === "Backspace" && plain && el.value() === "" && quote !== null) {
        event.preventDefault();
        set({ quote: null });
        return;
      }
      if (event.key.startsWith("Arrow") || event.key === "Home" || event.key === "End") pairs.current = 0;
      if (reads && !event.metaKey && !event.ctrlKey && !event.altKey && !el.value().trimStart().startsWith("/")) onMathsKey(event, el);
    };

    const backToWords = () => (fieldOpen ? mathsField.current?.focus() : box.current?.focus());

    const toRow = (): boolean => {
      const stop = sures ? row.current?.querySelector<HTMLElement>("[data-stop]") : null;
      stop?.focus();
      return stop !== null && stop !== undefined;
    };

    const sure = (each: Confidence) => set({ confidence: held.current.confidence === each ? null : each });

    const typeOnWords = (char: string) => {
      if (fieldOpen && mathsField.current?.type(char)) return;
      const line = box.current;
      if (!line) return;
      const typedTo = line.value().slice(0, line.to()) + char;
      const head = (reads && !command ? buildUp(typedTo, char) : null) ?? typedTo;
      caretAt.current = head.length;
      change(head + line.value().slice(line.to()));
    };

    const onRowKey = (event: React.KeyboardEvent<HTMLDivElement>) => {
      const at = document.activeElement as HTMLElement | null;
      if (event.nativeEvent.isComposing || event.metaKey || event.ctrlKey || event.altKey || !at?.closest("[data-stop], [role='radio']")) return;
      const stops = Array.from(row.current?.querySelectorAll<HTMLElement>("[data-stop]") ?? []);
      const radios = Array.from(row.current?.querySelectorAll<HTMLElement>('[role="radio"]') ?? []);
      const done = () => {
        event.preventDefault();
        event.stopPropagation();
      };
      if (event.key === "Tab") {
        const here = radios.includes(at) ? stops.findIndex((each) => radios.includes(each)) : stops.indexOf(at);
        const next = stops[here + (event.shiftKey ? -1 : 1)];
        done();
        if (next) next.focus();
        else if (!event.shiftKey && latest.current.onAcross) latest.current.onAcross();
        else backToWords();
      } else if (event.key === "Enter" && radios.includes(at)) {
        done();
        const here = CONFIDENCE[radios.indexOf(at)];
        if (confidence === here) send();
        else set({ confidence: here });
      } else if (event.key === "Escape") {
        done();
        backToWords();
      } else if (event.key.startsWith("Arrow") && radios.includes(at)) {
        const step = event.key === "ArrowRight" || event.key === "ArrowDown" ? 1 : -1;
        const next = (radios.indexOf(at) + step + radios.length) % radios.length;
        done();
        radios[next].focus();
        set({ confidence: CONFIDENCE[next] });
      } else if (event.key.length === 1 && event.key !== " ") {
        const letter = radios.length > 0 ? CONFIDENCE.find((each) => each[0] === event.key.toLowerCase()) : undefined;
        done();
        if (!letter) return typeOnWords(event.key);
        set({ confidence: letter });
        backToWords();
      }
    };

    const onMathsKey = (event: LineKey, el: LineBox): boolean => {
      const from = el.from();
      const to = el.to();
      const line = el.value();
      const before = line.slice(0, from);
      const after = line.slice(to);
      const put = (head: string, tail: string) => {
        event.preventDefault();
        if (head + tail === line) el.select(head.length);
        else {
          caretAt.current = head.length;
          change(head + tail);
        }
        return true;
      };
      const typedOn = (key: string) => buildUp(before + key, key) ?? before + key;
      if (inMath(before) || /`[^`]*$/.test(before)) return false;
      if (event.key === "\\" && !event.shiftKey) {
        event.preventDefault();
        lineCaret.current = { from, to };
        slashed.current = true;
        setSymbols(true);
        return true;
      }
      if (from !== to && (event.key === "(" || event.key === "/" || event.key === "^")) {
        const picked = line.slice(from, to);
        const whole = /^[\p{L}\p{M}\p{N}.]+$/u.test(picked) || enclosed(picked);
        if (event.key === "(") return put(typeOnto(`${before}(${picked}`, ")"), after);
        return put(typeOnto(`${before}${whole ? "" : "("}${picked}`, `${whole ? "" : ")"}${event.key}`), after);
      }
      if (from !== to) return false;
      const closer = event.key === "(" ? ")" : event.key === "[" ? "]" : null;
      if (closer && (after === "" || /^[\s)\]},;]/.test(after))) {
        pairs.current += 1;
        return put(typedOn(event.key), closer + after);
      }
      if ((event.key === ")" || event.key === "]") && pairs.current > 0 && after.startsWith(event.key)) {
        pairs.current -= 1;
        return put(typedOn(event.key), after.slice(1));
      }
      if (event.key === "Backspace" && !event.shiftKey && pairs.current > 0 && /[([]$/.test(before) && after.startsWith(before.endsWith("(") ? ")" : "]")) {
        pairs.current -= 1;
        return put(before.slice(0, -1), after.slice(1));
      }
      return false;
    };

    const onBlur = (to: HTMLElement | null) => {
      pairs.current = 0;
      if (!to || to.closest(".line")) return;
      if (!holdsWords(held.current)) latest.current.onLeftEmpty?.();
    };

    const field = <MathsField key={fieldMade} ref={mathsField} label="Your answer in maths" initial={fieldStart} takes={fieldTakes.current} onChange={fieldChanged} onKey={onFieldKey} />;
    const help = (words: string) => {
      setMenu(null);
      const { role, source, taskOpen, besideTask } = latest.current;
      latest.current.onHelp?.(words, sentWords({ role, text: words, files: [], quote: null, confidence: null, source: source ?? null, taskOpen, besideTask, help: true }).signals ?? {});
    };
    const keep_ = (event: React.MouseEvent) => event.preventDefault();

    const key = (action: KeyAction) => props.keyFor?.(action) || undefined;
    const closeMenu = (back: boolean) => {
      if (menu === "more") latest.current.onMenuClosed?.();
      setMenu(null);
      if (back) box.current?.focus();
    };
    const takePhoto = () => {
      const at = moreRef.current?.getBoundingClientRect();
      closeMenu(false);
      latest.current.onTakePhoto?.({ x: at ? at.left : 0, y: at ? at.top : 0 }, working());
      box.current?.focus();
    };
    const card = props.role === "answer";
    const noHelp = props.busy;
    const stuckRows: LineRow[] = [
      { id: "hint", label: "Hint", keys: key("hint"), group: "help", disabled: noHelp, run: () => help(STUCK.hint) },
      { id: "lost", label: "I’m lost", keys: key("lost"), group: "help", disabled: noHelp, run: () => help(STUCK.lost) },
      { id: "dont-know", label: "I don’t know", keys: key("unknown"), group: "help", disabled: noHelp, run: () => help(STUCK.unknown) },
    ];
    const moreRows: LineRow[] = [
      ...(props.onTakePhoto ? [{ id: "take-photo", label: "Take photo", icon: "camera", group: "attach", run: takePhoto }] : []),
      { id: "attach", label: "Photo or file", icon: "photo", keys: key("attach"), group: "attach", run: () => (closeMenu(false), void pick()) },
      {
        id: "symbols",
        label: way === "plain" ? (symbols ? "Hide symbols" : "Symbols") : fieldOpen ? "Back to words" : symbols ? "Hide the symbol finder" : "Find a symbol",
        keys: key("symbols"),
        group: "line",
        icon: "symbols",
        run: () => (closeMenu(way === "plain"), toggleMaths()),
      },
      ...(way === "built" && !fieldOpen ? [{ id: "maths-field", label: "Maths field", icon: "maths", group: "line", run: () => (closeMenu(false), openField()) }] : []),
      ...(way === "built" && !fieldOpen && (draws || asTyped)
        ? [{ id: "as-typed", label: asTyped ? "Read the line as maths" : "Send as typed", group: "line", run: () => (closeMenu(true), set({ asTyped: !asTyped })) }]
        : []),
      ...(props.more ?? []).map((row) => ({ ...row, run: row.leads ? row.run : () => (closeMenu(false), row.run()) })),
    ];
    const moreOrder = ["attach", "session", "line"];
    moreRows.sort((a, b) => moreOrder.indexOf(a.group) - moreOrder.indexOf(b.group));
    const word = (which: "stuck" | "more", label: string, ref: React.RefObject<HTMLButtonElement>, held = false) => (
      <button
        key={which}
        ref={ref}
        type="button"
        className={`quiet-act${menu === which || held ? " open" : ""}`}
        data-drive={which}
        aria-haspopup="menu"
        aria-expanded={menu === which}
        data-stop={card ? "" : undefined}
        onMouseDown={keep_}
        onClick={() => setMenu((open) => (open === which ? null : which))}
      >
        {label}
      </button>
    );
    const tools: React.ReactNode[] = [];
    if (way === "built" && !fieldOpen && (asTyped || amongWords))
      tools.push(
        <button
          key="as-typed"
          type="button"
          className="quiet-act maths-as-typed"
          data-drive={asTyped ? "as-maths" : "as-typed"}
          data-role={asTyped ? "maths-as-typed" : undefined}
          title={asTyped ? "Draw the maths on the line again" : "Send the line as you typed it, with no maths drawn"}
          onMouseDown={keep_}
          data-stop={card ? "" : undefined}
          onClick={() => set({ asTyped: !asTyped })}
        >
          {asTyped ? "Read as maths" : "As typed"}
        </button>,
      );
    const sendWord = rest ? (props.end ? props.end.what.charAt(0).toUpperCase() + props.end.what.slice(1) : "Start") : "Send";
    if (content || (rest && props.end))
      tools.push(
        <button key="send" type="button" className={`quiet-act send${content ? " ready" : ""}`} data-drive={card ? "send-answer" : "send"} data-stop={card ? "" : undefined} title={!rest && props.busy ? "Goes when the tutor finishes" : undefined} onMouseDown={keep_} onClick={() => send()}>
          {sendWord} <span className="keys">↩</span>
        </button>,
      );
    else if (props.busy && props.onStop)
      tools.push(
        <button key="stop" type="button" className="quiet-act" data-drive="stop" title={`${(props.stopWords ?? "stop the reply").replace(/^./, (first) => first.toUpperCase())}   ${props.stopKey ?? "esc"}`} onMouseDown={keep_} onClick={() => latest.current.onStop?.()}>
          Stop
        </button>,
      );
    else if (props.onHelp && !rest && !(card && props.busy)) tools.push(word("stuck", "Stuck", stuckRef));
    const plusOpen = menu === "more" || props.moreHeld === true;
    veilHost.current = menu === "more" ? (moreRef.current?.closest<HTMLElement>(".surface") ?? null) : null;
    const plus = (
      <button
        ref={moreRef}
        type="button"
        className={`plus${plusOpen ? " open" : ""}`}
        data-drive="more"
        aria-label={plusOpen ? "Close" : card ? "Add a photo or file to your answer, or maths" : "Add a photo or file, change the model, and more"}
        aria-haspopup="menu"
        aria-expanded={menu === "more"}
        title={plusOpen ? undefined : card ? "Photos, files, symbols" : "Photos, files, the model, symbols"}
        onMouseDown={keep_}
        onClick={() => {
          if (menu === "more") return closeMenu(true);
          latest.current.onMenuOpened?.();
          const line = moreRef.current?.closest(".line")?.getBoundingClientRect();
          const room = moreRef.current?.closest(".surface")?.getBoundingClientRect();
          const rem = parseFloat(getComputedStyle(document.documentElement).fontSize) || 17;
          setCramped(line !== undefined && room !== undefined && line.left - 49 + 35 * rem > room.right - 12);
          setMenu("more");
        }}
      >
        <svg viewBox="0 0 12 12" width="12" height="12" aria-hidden="true">
          {plusOpen ? <path d="M2.5 2.5l7 7M9.5 2.5l-7 7" /> : <path d="M6 1.5v9M1.5 6h9" />}
        </svg>
      </button>
    );

    const lineTools = (
      <span className="line-tools" role="group" aria-label={card ? undefined : "The line's tools"}>
        {tools}
      </span>
    );
    const chosenAt = confidence ? CONFIDENCE.indexOf(confidence) : 0;
    const answerRow = sures && (
      <div className={`answer-row${content ? " said" : ""}`} ref={row} role="group" aria-label="How you are answering" data-role="answer-row" onKeyDown={onRowKey}>
        {card && plus}
        {props.memory && <MemorySwitch {...props.memory} stop />}
        <span className="answer-end">
          {content && (
            <span className="sureness" role="radiogroup" aria-label="How sure are you?" data-role="sureness">
              <span className="keys" aria-hidden="true">
                ⇥
              </span>
              {CONFIDENCE.map((each, at) => (
                <button
                  key={each}
                  type="button"
                  role="radio"
                  aria-checked={confidence === each}
                  className={`choice${confidence === each ? " chosen" : ""}`}
                  tabIndex={at === chosenAt ? 0 : -1}
                  data-stop={at === chosenAt ? "" : undefined}
                  data-drive={`sure-${each}`}
                  onMouseDown={keep_}
                  onClick={() => sure(each)}
                >
                  <span className="letter">{SURE_WORDS[each][0]}</span>
                  {SURE_WORDS[each].slice(1)}
                </button>
              ))}
            </span>
          )}
          {card && lineTools}
        </span>
      </div>
    );

    return (
      <div className={`line lesson for-${props.role}${rest ? " first" : ""}${props.active ? " on" : ""}${typed ? " typed" : ""}${cramped && menu === "more" ? " cramped" : ""}`} data-line={props.role}>
        {menu === "stuck" && <LineMenu label="Stuck" rows={stuckRows} opener={stuckRef} onClose={closeMenu} inline />}
        {quote !== null && (
          <p className="quote" title="⌫ on an empty line takes it off" dangerouslySetInnerHTML={{ __html: `“${renderPlain(quote)}”` }} />
        )}
        <div className="field-row">
          <span className="attached" role="group" aria-label="Files that go with the next message" aria-live="polite">
            {files.map((file) => (
              <span key={file} className="file">
                {fileName(file)}
                <button type="button" className="take-off" aria-label={`Take ${fileName(file)} off`} title="Take it off" onClick={() => set({ files: files.filter((each) => each !== file) })}>
                  ×
                </button>
              </span>
            ))}
          </span>
          {!card && plus}
          <AnswerLine
            ref={box}
            drawn={way === "built"}
            reads={reads}
            hidden={fieldOnLine}
            drive={card ? "answer" : "composer"}
            label={rest ? "Start, or say what to work on" : card ? "Your answer" : quote !== null ? "Say something about the passage" : answers ? "Your answer, or anything else to say" : "Say something to the tutor"}
            value={text}
            placeholder={(!rest && props.label) || (props.placeholder ?? "")}
            onChange={change}
            onKey={onKeyDown}
            takenKey={props.takenKey}
            shown={props.shown}
            onPaste={onPaste}
            onBlur={onBlur}
            onPress={() => (pairs.current = 0)}
          />
          {fieldOnLine && field}
          {!card && lineTools}
        </div>
        {way === "built" && fieldOpen && fieldBelow && <div className="maths-row">{field}</div>}

        {menu === "more" && (
          <>
            {veilHost.current &&
              createPortal(<div className="plus-veil" aria-hidden="true" onMouseDown={(event) => (event.preventDefault(), closeMenu(true))} />, veilHost.current)}
            <LineMenu label="More" rows={moreRows} opener={moreRef} onClose={closeMenu} plus />
          </>
        )}
        {props.toolBeside}
        {queued && (
          <p className="with">
            <span className="queued">goes when the tutor finishes</span>
          </p>
        )}
        {!rest && props.cardWaits && (
          <p className="with to-card" aria-hidden="true">
            <span className="keys">⇧⇥</span> answer the tutor
          </p>
        )}
        {finding && (
          <p className="with maths-words asked finding" data-role="maths-find">
            <input
              ref={findBox}
              className="maths-find"
              data-drive="maths-find"
              aria-label="Name a symbol to put on the line"
              placeholder="Name a symbol"
              value={query}
              spellCheck={false}
              autoCapitalize="off"
              autoCorrect="off"
              onChange={(event) => {
                const asked = event.target.value;
                if (slashed.current && /[{}_^$\\]/.test(asked)) {
                  const at = lineCaret.current ?? { from: held.current.text.length, to: held.current.text.length };
                  const line = held.current.text;
                  const kept = `\\${asked}`;
                  slashed.current = false;
                  setSymbols(false);
                  setQuery("");
                  setPicked(0);
                  caretAt.current = at.from + kept.length;
                  change(line.slice(0, at.from) + kept + line.slice(at.to));
                  return;
                }
                setQuery(asked);
                setPicked(0);
              }}
              onKeyDown={onFindKey}
            />
            {found.map((each, n) => (
              <button key={each.put} type="button" className={`maths-word found${n === picked ? " on" : ""}`} aria-pressed={n === picked} onMouseDown={keep_} onClick={() => putFound(each)}>
                <span dangerouslySetInnerHTML={{ __html: renderPlain("$" + each.tex + "$") }} />
                {each.type !== null && <kbd>{each.type}</kbd>}
              </button>
            ))}
            {found.length === 0 && <span className="maths-none">No symbol by that name</span>}
            <span className="maths-find-keys" aria-hidden="true">
              <span className="keys">↩</span> on the line <span className="keys">↑↓</span> choose <span className="keys">⇥</span> maths field
            </span>
          </p>
        )}
        {words.length > 0 && (
          <p className="with maths-words" data-role="maths-words" aria-label="What to type for the maths here">
            {words.map((each) =>
              fieldOpen ? (
                <span key={each.type} className="maths-word">
                  <span dangerouslySetInnerHTML={{ __html: renderPlain(`$${each.tex}$`) }} /> <kbd>{each.type}</kbd>
                </span>
              ) : (
                <button key={each.type} type="button" className="maths-word put" title="Put it on the line" onMouseDown={keep_} onClick={() => putWord(each.type)}>
                  <span dangerouslySetInnerHTML={{ __html: renderPlain(`$${each.tex}$`) }} /> <kbd>{each.type}</kbd>
                </button>
              ),
            )}
            {!fieldOpen && (
              <button type="button" className="maths-word put maths-find-open" data-drive="maths-find-open" onMouseDown={keep_} onClick={toggleMaths}>
                Find a symbol{key("symbols") ? <span className="keys"> {key("symbols")}</span> : null}
              </button>
            )}
          </p>
        )}
        {symbols && way === "plain" && (
          <p className="symbols" role="group" aria-label="Symbols">
            {SYMBOLS.map((symbol) => (
              <button key={symbol.name} className="symbol" title={symbol.name} aria-label={symbol.name} onMouseDown={keep_} onClick={() => insert(symbol)}>
                {symbol.show === "x̄" ? <span className="overline">x</span> : symbol.show}
              </button>
            ))}
          </p>
        )}
        {answerRow}
      </div>
    );
  }),
);
