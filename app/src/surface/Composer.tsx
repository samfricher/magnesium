import { forwardRef, memo, useEffect, useImperativeHandle, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { ReactNode } from "react";

import { HELP, bareLine as bare, canSaySure, sentWords, type SourceState } from "../lesson";
import type { Signals } from "../types";
import { buildUp, builtInput, enclosed, fieldFromLine, fieldMaths, findSymbols, lineFromTex, previewOf, putFor, sentMaths, typeOnto, wordsFor, type MathsFound } from "../maths";
import { keepPlace, type KeyAction, type MathsWay } from "../prefs";
import { renderPlain } from "../render";
import { selecting } from "../selection";
import { whenShown } from "../shown";
import { LineMenu, type LineRow } from "./LineMenu";
import { MathsField, type MathsFieldHandle } from "./MathsField";

export type Place = "rest" | "lesson";

export type Sending = { text: string; place: Place; talk: boolean; signals?: Signals };

const CONFIDENCE = ["sure", "unsure", "guess"] as const;
type Confidence = (typeof CONFIDENCE)[number];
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

const composing = (event: React.KeyboardEvent) => event.nativeEvent.isComposing || event.keyCode === 229;

export type Passage = { text: string; fromTask: boolean };

export const fileName = (path: string) => path.split("/").pop() ?? path;

export type ComposerHandle = {
  focus: () => void;
  pick: () => void;
  add: (saved: string[]) => void;
  toggleSymbols: () => void;
  write: (chars: string, passage?: Passage) => void;
  holds: () => boolean;
};

type Props = {
  place: Place;
  placeKey: string | null;
  initial: string;
  active: boolean;
  busy: boolean;
  paused: boolean;
  taskOpen: boolean;
  taskUnseen?: boolean;
  check?: boolean;
  source?: SourceState | null;
  ask?: { label: string; prefix: string } | null;
  maths?: MathsWay;
  taskMaths?: string[];
  placeholder?: string;
  end?: { keys: string; what: string } | null;
  toolBeside?: ReactNode;
  more?: LineRow[];
  moreHeld?: boolean;
  keyFor?: (action: KeyAction) => string;
  stopKey?: string;
  onSend: (sending: Sending) => void;
  onNote: (text: string) => void;
  onAttach: (paths: string[], working: boolean) => Promise<string[]>;
  onPasteImage?: (name: string, bytes: Uint8Array, working: boolean) => Promise<string>;
  onPick: () => Promise<string[]>;
  onHelp?: (words: string) => void;
  onStop?: () => void;
  stopWords?: string;
  cardWaits?: boolean;
  onEmptyReturn?: () => void;
  onWrite?: (answering: boolean) => void;
  onEdit?: () => void;
  onPutAway?: () => void;
  onLeftEmpty?: () => void;
};

export const Composer = memo(
  forwardRef<ComposerHandle, Props>(function Composer(props, ref) {
    const [text, setText] = useState(props.initial);
    const [quote, setQuote] = useState<Passage | null>(null);
    const [confidence, setConfidence] = useState<Confidence | null>(null);
    const [files, setFiles] = useState<string[]>([]);
    const [queued, setQueued] = useState<null | { talk: boolean }>(null);
    const [symbols, setSymbols] = useState(false);
    const [fieldOpen, setFieldOpen] = useState(false);
    const [fieldTex, setFieldTex] = useState("");
    const [fieldBelow, setFieldBelow] = useState(false);
    const [query, setQuery] = useState("");
    const [picked, setPicked] = useState(0);
    const [asTyped, setAsTyped] = useState(false);
    const [fieldStart, setFieldStart] = useState("");
    const findBox = useRef<HTMLInputElement>(null);
    const lineCaret = useRef<{ from: number; to: number } | null>(null);
    const slashed = useRef(false);
    const pairs = useRef(0);
    const mathsField = useRef<MathsFieldHandle>(null);
    const built = useRef<{ after: string; raw: string; caret: number; at: number } | null>(null);
    const way: MathsWay = props.place === "lesson" ? (props.maths ?? "plain") : "plain";
    const reads = way === "built" && !asTyped;
    const [menu, setMenu] = useState<"stuck" | "more" | null>(null);
    const stuckRef = useRef<HTMLButtonElement>(null);
    const moreRef = useRef<HTMLButtonElement>(null);
    const box = useRef<HTMLTextAreaElement>(null);
    const length = useRef(props.initial.length);
    const shrunk = useRef(false);
    const caretAt = useRef<number | null>(null);
    const latest = useRef(props);
    latest.current = props;
    const held = useRef({ text, quote, files, fieldTex });
    held.current = { text, quote, files, fieldTex };
    const answering = () => held.current.quote === null || held.current.quote.fromTask;

    useLayoutEffect(() => {
      const el = box.current;
      if (!el) return;
      if (text.length < length.current || text === "") shrunk.current = true;
      length.current = text.length;
      return whenShown(el, () => {
        if (shrunk.current) {
          const row = el.parentElement;
          if (row) row.style.minHeight = `${row.offsetHeight}px`;
          el.style.height = "auto";
          el.style.height = `${el.scrollHeight}px`;
          if (row) row.style.minHeight = "";
        } else if (el.scrollHeight > el.clientHeight) {
          el.style.height = `${el.scrollHeight}px`;
        }
        shrunk.current = false;
      });
    }, [text]);

    useEffect(() => {
      if (caretAt.current === null || !box.current) return;
      box.current.focus({ preventScroll: true });
      box.current.setSelectionRange(caretAt.current, caretAt.current);
      caretAt.current = null;
    });

    useEffect(() => {
      if (!props.active || props.paused) return;
      const el = box.current;
      if (!el) return;
      const active = document.activeElement;
      if (active === el) return;
      if (active && active !== document.body && active.closest(".card, .line-tools, .line-menu, .model-list, .symbols, .attached, .panel.side, .maths-field, .maths-words")) return;
      if (selecting()) return;
      el.focus({ preventScroll: true });
      el.setSelectionRange(el.value.length, el.value.length);
    }, [props.active, props.paused, props.busy]);

    const finding = way === "built" && symbols && !fieldOpen;
    useLayoutEffect(() => {
      if (finding) findBox.current?.focus({ preventScroll: true });
    }, [finding]);

    const keep = (value: string) => {
      const { placeKey, place } = latest.current;
      if (!placeKey) return;
      keepPlace(placeKey, place === "rest" ? { draft: value } : { draft: value, answerDraft: "" });
    };

    const change = (value: string) => {
      setText(value);
      keep(value);
      if (bare(value) && held.current.files.length === 0) setConfidence(null);
      if (value === "") setAsTyped(false);
      if (latest.current.place === "lesson" && bare(value) !== bare(held.current.text)) latest.current.onEdit?.();
      if (latest.current.place === "lesson" && value !== "") latest.current.onWrite?.(answering());
    };

    const inField = way === "built" && fieldOpen && fieldTex.trim() !== "";
    const said = inField ? `${text.trim()} $${fieldTex}$`.trim() : text;
    const typed = !bare(said);
    const content = typed || files.length > 0;
    const command = text.trimStart().startsWith("/");
    const echo = useMemo(() => (reads && !command ? previewOf(text, true) : null), [reads, text, command]);
    const amongWords = useMemo(() => echo !== null && sentMaths(text).expr === null, [echo, text]);
    const fieldOnLine = way === "built" && fieldOpen && !fieldBelow;
    const words = useMemo(
      () => (way === "plain" || !props.taskOpen || finding ? [] : wordsFor(props.taskMaths ?? [], fieldOpen)),
      [way, props.taskOpen, props.taskMaths, finding, fieldOpen],
    );
    const found = useMemo(() => (finding ? findSymbols(query, props.taskMaths ?? []) : []), [finding, query, props.taskMaths]);
    useEffect(() => {
      if (!content) setConfidence(null);
    }, [content]);

    const send = (talk: boolean, force = false) => {
      const { place, busy, taskOpen } = latest.current;
      if (!content) {
        if (latest.current.onEmptyReturn) latest.current.onEmptyReturn();
        else if (place === "rest") latest.current.onSend({ text: "", place, talk: false });
        return;
      }
      if (busy && !force) {
        setQueued({ talk });
        return;
      }
      const { ask, source } = latest.current;
      let line = text;
      let expr: string | null = null;
      if (reads && !command) {
        const drawn = sentMaths(text);
        line = drawn.text;
        expr = drawn.expr;
      }
      if (inField) {
        const drawn = fieldMaths(mathsField.current?.latex() ?? fieldTex);
        expr = line.trim() === "" ? drawn.expr : null;
        line = [line.trim(), "$" + drawn.tex + "$"].filter((each) => each !== "").join(" ");
      }
      const sent = sentWords({ text: line, files, quote: quote?.text ?? null, confidence, source: source ?? null, ask: ask ?? null, expr, place, taskOpen, talk });
      latest.current.onSend({ text: sent.text, place, talk: sent.talk, ...(sent.signals ? { signals: sent.signals } : {}) });
      setText("");
      setQuote(null);
      setConfidence(null);
      setFiles([]);
      setQueued(null);
      setSymbols(false);
      setQuery("");
      setPicked(0);
      setMenu(null);
      setAsTyped(false);
      pairs.current = 0;
      slashed.current = false;
      if (fieldOpen) {
        setFieldOpen(false);
        setFieldTex("");
        setFieldStart("");
        setFieldBelow(false);
        caretAt.current = 0;
      }
      built.current = null;
      length.current = 0;
      keep("");
    };

    useEffect(() => {
      if (queued && !props.busy) send(queued.talk, true);
    });

    const add = (saved: string[]) => {
      if (saved.length === 0) return;
      setFiles((old) => [...old, ...saved.filter((path) => !old.includes(path))]);
      latest.current.onWrite?.(answering());
    };

    const working = () => latest.current.place === "lesson" && latest.current.taskOpen && held.current.quote === null;

    const pick = async () => {
      latest.current.onWrite?.(answering());
      try {
        const picked = await latest.current.onPick();
        if (picked.length > 0) add(await latest.current.onAttach(picked, working()));
      } catch (error) {
        latest.current.onNote(String(error));
      }
      box.current?.focus({ preventScroll: true });
    };

    useImperativeHandle(ref, () => ({
      focus: () => box.current?.focus({ preventScroll: true }),
      pick: () => void pick(),
      add,
      toggleSymbols: () => {
        latest.current.onWrite?.(answering());
        toggleMaths();
      },
      write: (chars, passage) => {
        if (passage && passage.text !== "") {
          setQuote(passage);
          held.current = { ...held.current, quote: passage };
        }
        const next = held.current.text + chars;
        caretAt.current = next.length;
        if (chars !== "") change(next);
        else box.current?.focus({ preventScroll: true });
        latest.current.onWrite?.(answering());
      },
      holds: () => !bare(held.current.text) || held.current.fieldTex.trim() !== "" || held.current.files.length > 0 || held.current.quote !== null,
    }));

    const closeField = () => {
      const latex = mathsField.current?.latex() ?? held.current.fieldTex;
      const line = held.current.text;
      setFieldOpen(false);
      setFieldTex("");
      setFieldStart("");
      if (latex.trim() === "") {
        caretAt.current = line.length;
        return;
      }
      const back = lineFromTex(latex);
      const head = line === "" || /\s$/.test(line) ? line : `${line} `;
      const next = back.startsWith("$") ? `${head}${back} ` : typeOnto(head, `${back} `);
      built.current = null;
      caretAt.current = next.length;
      change(next);
    };

    const openField = () => {
      const moved = asTyped || held.current.text.trimStart().startsWith("/") ? null : fieldFromLine(held.current.text);
      setAsTyped(false);
      const line = moved ? moved.before : held.current.text;
      slashed.current = false;
      setSymbols(false);
      setQuery("");
      setPicked(0);
      setFieldStart(moved ? moved.tex : "");
      setFieldTex(moved ? moved.tex : "");
      if (moved) change(line);
      setFieldBelow(!bare(line));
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
        built.current = null;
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
      lineCaret.current = el ? { from: el.selectionStart, to: el.selectionEnd } : null;
      slashed.current = false;
      setSymbols(true);
    };

    const putWord = (type: string) => {
      const el = box.current;
      if (fieldOpen || !el) return;
      const line = held.current.text;
      const { put, tight } = putFor(type);
      const head = line.slice(0, el.selectionStart);
      const shown = tight ? head + put : typeOnto(head, put);
      built.current = null;
      caretAt.current = shown.length;
      change(shown + line.slice(el.selectionEnd));
    };

    const putFound = (each: MathsFound) => {
      const line = held.current.text;
      const at = lineCaret.current ?? { from: line.length, to: line.length };
      const shown = each.tight ? line.slice(0, at.from) + each.put : typeOnto(line.slice(0, at.from), each.put);
      slashed.current = false;
      setSymbols(false);
      setQuery("");
      setPicked(0);
      built.current = null;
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

    const onInput = (event: React.ChangeEvent<HTMLTextAreaElement>) => {
      const el = event.target;
      const old = held.current.text;
      let value = el.value;
      const native = event.nativeEvent as InputEvent;
      built.current = null;
      if (reads && !native.isComposing && native.inputType !== "insertFromPaste" && native.inputType !== "insertFromDrop" && !value.trimStart().startsWith("/")) {
        const caret = el.selectionStart;
        const shown = el.selectionEnd === caret ? builtInput(old, value, caret) : null;
        if (shown !== null) {
          built.current = { ...shown, raw: value, caret };
          value = shown.after;
          caretAt.current = shown.at;
        }
      }
      change(value);
    };

    const onFieldKey = (event: KeyboardEvent, empty: boolean) => {
      if (event.isComposing) return;
      const plain = !event.metaKey && !event.ctrlKey && !event.altKey && !event.shiftKey;
      const { place, taskOpen, taskUnseen } = latest.current;
      if (event.key === "Enter" && !event.shiftKey && !event.metaKey && !event.ctrlKey) {
        event.preventDefault();
        event.stopPropagation();
        send(place === "lesson" && event.altKey && (taskOpen || taskUnseen === true));
        return;
      }
      if ((event.key === "Escape" && plain) || (event.key === "Backspace" && plain && empty)) {
        event.preventDefault();
        event.stopPropagation();
        closeField();
        return;
      }
      const digit = /^Digit([123])$/.exec(event.code);
      if (digit && event.altKey && !event.metaKey && !event.ctrlKey) {
        event.preventDefault();
        event.stopPropagation();
        const { text, files, quote, fieldTex } = held.current;
        const words = fieldTex.trim() === "" ? text : `${text.trim()} $${fieldTex}$`.trim();
        if (!canSaySure({ text: words, files, quote: quote?.text ?? null, place, taskOpen })) return;
        const picked = CONFIDENCE[Number(digit[1]) - 1];
        setConfidence((old) => (old === picked ? null : picked));
      }
    };

    const onPaste = (event: React.ClipboardEvent<HTMLTextAreaElement>) => {
      const images = Array.from(event.clipboardData.files).filter((file) => file.type.startsWith("image/") || file.type === "application/pdf");
      if (images.length === 0 || !latest.current.onPasteImage) return;
      if (event.clipboardData.getData("text/plain").trim() === "") event.preventDefault();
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
      const from = el.selectionStart;
      const to = el.selectionEnd;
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

    const onKeyDown = (event: React.KeyboardEvent<HTMLTextAreaElement>) => {
      if (composing(event)) return;
      const el = event.currentTarget;
      const { place, taskOpen, taskUnseen } = latest.current;
      const plain = !event.metaKey && !event.ctrlKey && !event.altKey && !event.shiftKey;
      if (event.key === "Enter" && !event.shiftKey && !event.metaKey && !event.ctrlKey) {
        event.preventDefault();
        send(place === "lesson" && event.altKey && (taskOpen || taskUnseen === true));
        return;
      }
      if (event.key === "Tab" && event.shiftKey && !event.metaKey && !event.ctrlKey && !event.altKey && el.closest(".foot.asking")) {
        const choice = el.closest(".session")?.querySelector<HTMLElement>(".card .act");
        if (choice) {
          event.preventDefault();
          choice.focus();
          return;
        }
      }
      if (event.key === "Escape" && plain && !latest.current.busy && (symbols || menu || place === "lesson")) {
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
      if (event.key === "Backspace" && plain && built.current && el.value === built.current.after && el.selectionStart === built.current.at && el.selectionEnd === built.current.at) {
        event.preventDefault();
        const { raw, caret } = built.current;
        built.current = null;
        caretAt.current = caret;
        change(raw);
        return;
      }
      if (event.key === "Backspace" && plain && el.value === "" && quote !== null) {
        event.preventDefault();
        setQuote(null);
        return;
      }
      if (event.key.startsWith("Arrow") || event.key === "Home" || event.key === "End") pairs.current = 0;
      if (reads && !event.metaKey && !event.ctrlKey && !event.altKey && !el.value.trimStart().startsWith("/") && onMathsKey(event, el)) return;
      const digit = /^Digit([123])$/.exec(event.code);
      if (digit && event.altKey && !event.metaKey && !event.ctrlKey && canSaySure({ text: said, files, quote: quote?.text ?? null, place, taskOpen })) {
        event.preventDefault();
        const picked = CONFIDENCE[Number(digit[1]) - 1];
        setConfidence((old) => (old === picked ? null : picked));
      }
    };

    const onMathsKey = (event: React.KeyboardEvent<HTMLTextAreaElement>, el: HTMLTextAreaElement): boolean => {
      const from = el.selectionStart;
      const to = el.selectionEnd;
      const line = el.value;
      const before = line.slice(0, from);
      const after = line.slice(to);
      const put = (head: string, tail: string) => {
        event.preventDefault();
        built.current = null;
        if (head + tail === line) el.setSelectionRange(head.length, head.length);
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

    const onBlur = (event: React.FocusEvent<HTMLTextAreaElement>) => {
      pairs.current = 0;
      const to = event.relatedTarget as HTMLElement | null;
      if (!to || to.closest(".line")) return;
      if (!(!bare(held.current.text) || held.current.files.length > 0 || held.current.quote !== null)) latest.current.onLeftEmpty?.();
    };

    const { place } = props;
    const field = <MathsField ref={mathsField} label="Your answer in maths" initial={fieldStart} onChange={setFieldTex} onKey={onFieldKey} />;
    const help = (words: string) => {
      setMenu(null);
      latest.current.onHelp?.(words);
    };
    const keep_ = (event: React.MouseEvent) => event.preventDefault();

    const key = (action: KeyAction) => props.keyFor?.(action) || undefined;
    const closeMenu = (back: boolean) => {
      setMenu(null);
      if (back) box.current?.focus({ preventScroll: true });
    };
    const rest = place === "rest";
    const taps = props.check === true && canSaySure({ text: said, files, quote: quote?.text ?? null, place, taskOpen: props.taskOpen });
    const noHelp = props.busy;
    const stuckRows: LineRow[] = [
      { id: "hint", label: "Hint", keys: key("hint"), group: "help", disabled: noHelp, run: () => help(HELP.hint) },
      { id: "lost", label: "I’m lost", keys: key("lost"), group: "help", disabled: noHelp, run: () => help(HELP.lost) },
      { id: "dont-know", label: "I don’t know", keys: key("unknown"), group: "help", disabled: noHelp, run: () => help(HELP.unknown) },
    ];
    const moreRows: LineRow[] = [
      ...((props.taskOpen || props.taskUnseen) && typed && quote === null
        ? [{ id: "send-talk", label: "Send without a mark", keys: "⌥↩", group: "send", run: () => send(true) }]
        : []),
      { id: "attach", label: "Attach a photo or PDF", keys: key("attach"), group: "line", run: () => (setMenu(null), void pick()) },
      {
        id: "symbols",
        label: way === "plain" ? (symbols ? "Hide symbols" : "Symbols") : fieldOpen ? "Back to words" : symbols ? "Hide the symbol finder" : "Find a symbol",
        keys: key("symbols"),
        group: "line",
        run: () => (closeMenu(way === "plain"), toggleMaths()),
      },
      ...(way === "built" && !fieldOpen ? [{ id: "maths-field", label: "Maths field", group: "line", run: () => (setMenu(null), openField()) }] : []),
      ...(way === "built" && !fieldOpen && (echo !== null || asTyped)
        ? [{ id: "as-typed", label: asTyped ? "Read the line as maths" : "Send as typed", group: "line", run: () => (closeMenu(true), setAsTyped((old) => !old)) }]
        : []),
      ...(props.more ?? []).map((row) => ({ ...row, run: () => (setMenu(null), row.run()) })),
    ];
    const word = (which: "stuck" | "more", label: string, ref: React.RefObject<HTMLButtonElement>, held = false) => (
      <button
        key={which}
        ref={ref}
        type="button"
        className={`quiet-act${menu === which || held ? " open" : ""}`}
        data-drive={which}
        aria-haspopup="menu"
        aria-expanded={menu === which}
        onMouseDown={keep_}
        onClick={() => setMenu((open) => (open === which ? null : which))}
      >
        {label}
      </button>
    );
    const tools: React.ReactNode[] = [];
    if (props.busy && props.onStop)
      tools.push(
        <button key="stop" type="button" className="quiet-act" data-drive="stop" onMouseDown={keep_} onClick={() => latest.current.onStop?.()}>
          <span className="keys">{props.stopKey ?? "esc"}</span> {props.stopWords ?? "stop the reply"}
        </button>,
      );
    if (rest && text.trim() !== "" && props.end)
      tools.push(
        <span key="end" className="line-end" aria-hidden="true">
          <span className="keys">{props.end.keys}</span> {props.end.what}
        </span>,
      );
    if (props.onHelp && !rest) tools.push(word("stuck", "Stuck", stuckRef));
    tools.push(word("more", "More", moreRef, props.moreHeld));

    return (
      <div className={`line lesson${rest ? " first" : ""}${props.active ? " on" : ""}${typed ? " typed" : ""}`} data-line={place}>
        {menu === "stuck" && <LineMenu label="Stuck" rows={stuckRows} opener={stuckRef} onClose={closeMenu} inline />}
        {quote !== null && (
          <p className="quote" title="⌫ on an empty line takes it off" dangerouslySetInnerHTML={{ __html: `“${renderPlain(quote.text)}”` }} />
        )}
        {echo !== null && (
          <p className="maths-echo" data-role="maths-echo">
            <span className="maths-drawn" aria-live="polite" aria-label="Your line, drawn" dangerouslySetInnerHTML={{ __html: renderPlain(echo) }} />
            <button type="button" className={`quiet-act maths-as-typed${amongWords ? " shown" : ""}`} data-drive="as-typed" title="Send the line as you typed it, with no maths drawn" onMouseDown={keep_} onClick={() => setAsTyped(true)}>
              As typed
            </button>
          </p>
        )}
        {asTyped && way === "built" && (
          <p className="maths-echo as-typed" data-role="maths-as-typed">
            <span className="maths-drawn">Goes as typed</span>
            <button type="button" className="quiet-act maths-as-typed" data-drive="as-maths" onMouseDown={keep_} onClick={() => setAsTyped(false)}>
              Read as maths
            </button>
          </p>
        )}
        <div className="field-row">
          <span className="attached" role="group" aria-label="Files that go with the next message" aria-live="polite">
            {files.map((file) => (
              <span key={file} className="file">
                {fileName(file)}
                <button type="button" className="take-off" aria-label={`Take ${fileName(file)} off`} title="Take it off" onClick={() => setFiles((old) => old.filter((each) => each !== file))}>
                  ×
                </button>
              </span>
            ))}
          </span>
          <textarea
            ref={box}
            className="field"
            hidden={fieldOnLine}
            data-drive="composer"
            aria-label={rest ? "Start, or say what to work on" : quote !== null ? "Say something about the passage" : props.taskOpen ? "Your answer, or anything else to say" : "Say something to the tutor"}
            rows={1}
            value={text}
            spellCheck
            placeholder={props.ask && !rest ? props.ask.label : (props.placeholder ?? "")}
            onChange={onInput}
            onKeyDown={onKeyDown}
            onPaste={onPaste}
            onBlur={onBlur}
            onMouseDown={() => (pairs.current = 0)}
          />
          {fieldOnLine && field}
          <span className="line-tools" role="group" aria-label="The line's tools">
            {tools}
          </span>
        </div>
        {way === "built" && fieldOpen && fieldBelow && <div className="maths-row">{field}</div>}
        {menu === "more" && <LineMenu label="More" rows={moreRows} opener={moreRef} onClose={closeMenu} />}
        {props.toolBeside}
        {taps && (
          <p className="with sure-taps" role="group" aria-label="How sure are you?" data-role="sure-taps">
            <span className="sure-ask">How sure?</span>
            {CONFIDENCE.map((each, at) => (
              <button
                key={each}
                type="button"
                className={`sure-tap${confidence === each ? " on" : ""}`}
                aria-pressed={confidence === each}
                title={`⌥${at + 1}`}
                data-drive={`sure-${each}`}
                onMouseDown={keep_}
                onClick={() => setConfidence((old) => (old === each ? null : each))}
              >
                {SURE_WORDS[each]}
              </button>
            ))}
          </p>
        )}
        {((confidence && !taps) || queued) && (
          <p className="with">
            {confidence && !taps && <span className="said-sure">{confidence}</span>}
            {queued && <span className="queued">goes when the tutor finishes</span>}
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
                  built.current = null;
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
      </div>
    );
  }),
);
