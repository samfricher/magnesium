import { forwardRef, memo, useEffect, useImperativeHandle, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";

import { holdsWords, NO_DRAFT, type Draft } from "../draft";
import { bareLine, sentWords, type Role, type SourceState } from "../lesson";
import type { LineBox } from "../lineBox";
import { takeWords } from "../lineWords";
import { drawsMaths, fieldFromLine, fieldMaths, lineFromTex, mathsAmongWords, putFor, sentMaths, typeOnto, wordsFor } from "../maths";
import { mathsKey, type Caret, type Edit } from "../mathsKeys";
import { flushPlaces, keepPlace, keyFor } from "../prefs";
import { renderPlain } from "../render";
import { selecting } from "../selection";
import { useStable } from "../stable";
import type { Signals } from "../types";
import { AnswerLine } from "./AnswerLine";
import { AnswerRow, type MemoryControl } from "./AnswerRow";
import { LineMenu, type LineRow } from "./LineMenu";
import { MathsField, type MathsFieldHandle } from "./MathsField";
import { MathsFinder, MathsWords } from "./MathsHelp";

export type Sending = { text: string; role: Role; signals?: Signals; draft: Draft };

export type ComposerHandle = {
  focus: () => void;
  pick: () => void;
  add: (saved: string[]) => void;
  expect: (saving: Promise<string[]>, wanted: number) => void;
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
  placeKey: string;
  initial: Draft;
  active: boolean;
  busy: boolean;
  paused: boolean;
  besideTask?: boolean;
  memory?: MemoryControl | null;
  source?: SourceState | null;
  label?: string | null;
  taskMaths?: string[];
  placeholder?: string;
  begins?: boolean;
  model?: string | null;
  modelOpen?: boolean;
  modelList?: ReactNode;
  shown: boolean;
  cardWaits?: boolean;
  onModel?: () => void;
  onSend: (sending: Sending) => void;
  onQueue?: (waiting: boolean) => void;
  onNote: (text: string) => void;
  onAttach: (paths: string[], working: boolean) => Promise<string[]>;
  onPasteImage: (name: string, bytes: Uint8Array, working: boolean) => Promise<string>;
  onPick: () => Promise<string[]>;
  onStop?: () => void;
  onWrite?: () => void;
  onEdit?: () => void;
  onPutAway?: () => void;
  onAcross?: () => void;
  onGone?: (draft: Draft) => void;
  onLate?: (saved: string[]) => void;
};

type Field = { start: string; below: boolean; takes: boolean; made: number };

const NO_MATHS: string[] = [];
const KEEPS_KEYS =
  ".card, .line-tools, .line-menu, .model-list, .attached, .panel.side, .maths-field, .maths-words, .answer-row, .vis";
const MARGIN = { plus: 49, menus: 35, edge: 12 };

const keepKeys = (event: React.MouseEvent) => event.preventDefault();
const isPlain = (event: KeyboardEvent) => !event.metaKey && !event.ctrlKey && !event.altKey && !event.shiftKey;
const fileName = (path: string) => path.split("/").pop() ?? path;

function pastedName(file: File): string {
  if (file.name && file.name !== "image.png") return file.name;
  return `Pasted ${new Date().toTimeString().slice(0, 5).replace(":", ".")}.${file.type.split("/")[1] ?? "png"}`;
}

export const Composer = memo(
  forwardRef<ComposerHandle, Props>(function Composer(props, ref) {
    const { role, busy, besideTask, source = null, taskMaths = NO_MATHS } = props;
    const rest = role === "rest";
    const card = role === "answer";

    const [draft, drawDraft] = useState<Draft>(props.initial);
    const held = useRef(draft);
    held.current = draft;
    const { text, quote, files, asTyped } = draft;

    const box = useRef<LineBox>(null);
    const row = useRef<HTMLDivElement>(null);
    const moreButton = useRef<HTMLButtonElement>(null);
    const caretAt = useRef<number | null>(null);
    const pairs = useRef(0);
    const gone = useRef(false);

    const mathsField = useRef<MathsFieldHandle>(null);
    const made = useRef(0);
    const newField = (start: string, line: string, takes: boolean): Field => ({ start, below: !bareLine(line), takes, made: made.current++ });
    const [field, setField] = useState<Field | null>(() => (draft.field === null ? null : newField(draft.field, draft.text, props.active && !props.paused)));
    const [finder, setFinder] = useState<(Caret & { slashed: boolean }) | null>(null);
    const [menu, setMenu] = useState<"more" | null>(null);
    const [cramped, setCramped] = useState(false);

    const [saving, setSaving] = useState(0);
    const [goesOnceSaved, setGoesOnceSaved] = useState(false);
    const going = useRef(false);
    const [queued, setQueued] = useState(false);
    const wait = (on: boolean) => {
      going.current = on;
      setQueued(on);
      props.onQueue?.(on);
    };

    useLayoutEffect(() => {
      if (caretAt.current === null || !box.current) return;
      box.current.focus();
      box.current.select(caretAt.current);
      caretAt.current = null;
    });
    useEffect(() => {
      const line = box.current;
      const at = document.activeElement;
      if (!props.active || props.paused || !line || line.focused() || selecting()) return;
      if (at && at !== document.body && at.closest(KEEPS_KEYS)) return;
      if (field) return mathsField.current?.focus();
      line.focus();
      line.select(line.value().length);
    }, [props.active, props.paused, busy]);
    const toWords = useStable(() => (field ? mathsField : box).current?.focus());

    const set = useStable((part: Partial<Draft>) => {
      held.current = { ...held.current, ...part };
      drawDraft(held.current);
      keepPlace(props.placeKey, card ? { answer: held.current } : { line: held.current });
    });
    const change = useStable((next: string) => {
      const was = held.current;
      const empty = bareLine(next);
      set({ text: next, ...(next === "" ? { asTyped: false } : {}) });
      if (empty !== bareLine(was.text)) props.onEdit?.();
      if (next !== "") props.onWrite?.();
    });
    const lay = ({ head, tail }: Edit) => {
      caretAt.current = head.length;
      change(head + tail);
    };
    const onto = (before: string, put: string) => (reads && !command ? typeOnto(before, put) : before + put);
    const putAt = ({ from, to }: Caret, { put, tight }: { put: string; tight: boolean }) => {
      const line = held.current.text;
      const before = line.slice(0, from);
      lay({ head: tight ? before + put : onto(before, put), tail: line.slice(to) });
    };

    const inField = field !== null && draft.field !== null;
    const typed = inField || !bareLine(text);
    const content = typed || files.length > 0;
    const command = text.trimStart().startsWith("/");
    const reads = !rest && !asTyped;
    const draws = useMemo(() => reads && !command && drawsMaths(text), [reads, text, command]);
    const amongWords = useMemo(() => draws && mathsAmongWords(text), [draws, text]);
    const finding = finder !== null && field === null;
    const words = useMemo(() => (card && !finding ? wordsFor(taskMaths, field !== null) : []), [taskMaths, finding, field !== null]);

    const send = (queuedNow = false) => {
      if (saving > 0) {
        setGoesOnceSaved(true);
        return toWords();
      }
      if (!content) {
        if (rest) props.onSend({ text: "", role, draft: NO_DRAFT });
        return;
      }
      if (busy && !queuedNow) {
        wait(true);
        return toWords();
      }
      wait(false);
      let given = draft;
      let said = reads && !command ? sentMaths(text) : text;
      if (inField) {
        given = { ...draft, field: mathsField.current?.latex() ?? draft.field };
        said = `${said.trim()} $${fieldMaths(given.field ?? "")}$`.trim();
      }
      props.onSend({ ...sentWords({ role, text: said, files, quote, source, besideTask }), role, draft: given });
      set(NO_DRAFT);
      flushPlaces();
      setFinder(null);
      setMenu(null);
      pairs.current = 0;
      if (!field) return;
      setField(null);
      caretAt.current = 0;
    };

    useEffect(() => {
      if (saving > 0 || !goesOnceSaved) return;
      setGoesOnceSaved(false);
      send();
    }, [saving, goesOnceSaved]);

    const leave = useStable(() => {
      props.onQueue?.(false);
      if (holdsWords(held.current)) props.onGone?.(held.current);
    });
    useLayoutEffect(() => {
      gone.current = false;
      return () => {
        gone.current = true;
        leave();
      };
    }, []);

    const add = useStable((saved: string[]) => {
      if (saved.length === 0) return;
      if (gone.current) return props.onLate?.(saved);
      const { files: had } = held.current;
      set({ files: [...had, ...saved.filter((path) => !had.includes(path))] });
      props.onWrite?.();
    });
    const expect = useStable(async (coming: Promise<string[]>, wanted: number) => {
      setSaving((n) => n + 1);
      const saved = await coming.catch((error) => (props.onNote(String(error)), []));
      add(saved);
      if (saved.length < wanted) setGoesOnceSaved(false);
      setSaving((n) => n - 1);
    });
    const pick = async () => {
      props.onWrite?.();
      try {
        const picked = await props.onPick();
        if (picked.length > 0) void expect(props.onAttach(picked, card), picked.length);
      } catch (error) {
        props.onNote(String(error));
      }
      toWords();
    };
    const onPaste = (event: ClipboardEvent) => {
      const given = event.clipboardData;
      const images = Array.from(given?.files ?? []).filter((file) => file.type.startsWith("image/") || file.type === "application/pdf");
      if (!given || images.length === 0) return;
      if (given.getData("text/plain").trim() === "") event.preventDefault();
      const saveAll = async () => {
        const saved: string[] = [];
        for (const file of images) {
          try {
            const bytes = new Uint8Array(await file.arrayBuffer());
            saved.push(await props.onPasteImage(pastedName(file), bytes, card));
          } catch (error) {
            props.onNote(String(error));
          }
        }
        return saved;
      };
      void expect(saveAll(), images.length);
    };

    useEffect(() => {
      if (card) return;
      return takeWords(props.placeKey, { text: () => held.current.text, write: (next) => lay({ head: next, tail: "" }) });
    }, [props.placeKey]);

    const openFinder = (slashed: boolean) => {
      const end = held.current.text.length;
      setFinder({ from: box.current?.from() ?? end, to: box.current?.to() ?? end, slashed });
    };
    const closeFinder = (typed?: string) => {
      if (!finder) return;
      const line = held.current.text;
      setFinder(null);
      if (typed === undefined) caretAt.current = finder.to;
      else lay({ head: `${line.slice(0, finder.from)}\\${typed}`, tail: line.slice(finder.to) });
    };
    const openField = () => {
      const line = held.current.text;
      const moved = reads && !command ? fieldFromLine(line) : null;
      const left = moved ? moved.before : line;
      setFinder(null);
      set({ asTyped: false, field: moved ? moved.tex : null });
      if (moved) change(left);
      setField(newField(moved?.tex ?? "", left, true));
    };
    const closeField = () => {
      const latex = mathsField.current?.latex() ?? held.current.field ?? "";
      const line = held.current.text;
      setFinder(null);
      setField(null);
      set({ field: null });
      if (latex.trim() === "") {
        caretAt.current = line.length;
        return;
      }
      const back = `${lineFromTex(latex)} `;
      const before = line === "" || /\s$/.test(line) ? line : `${line} `;
      lay({ head: back.startsWith("$") ? before + back : onto(before, back), tail: "" });
    };
    const toggleMaths = () => {
      if (field) closeField();
      else if (!finder) openFinder(false);
      else closeFinder();
    };

    useImperativeHandle(ref, () => ({
      focus: toWords,
      pick: () => void pick(),
      add,
      expect: (coming, wanted) => void expect(coming, wanted),
      toggleSymbols: () => {
        props.onWrite?.();
        toggleMaths();
      },
      write: (chars, passage) => {
        if (passage) set({ quote: passage });
        if (chars === "") toWords();
        else if (chars.length !== 1 || !field || !mathsField.current?.type(chars)) {
          const next = held.current.text + chars;
          setField((open) => open && { ...open, below: !bareLine(next) });
          lay({ head: next, tail: "" });
        }
        props.onWrite?.();
      },
      draft: () => held.current,
      put: (given, take) => {
        const was = held.current.field;
        wait(false);
        setGoesOnceSaved(false);
        setFinder(null);
        set(given);
        if (given.field === was) setField((open) => open && { ...open, below: !bareLine(given.text) });
        else setField(given.field === null ? null : newField(given.field, given.text, take));
        if (!take) return;
        if (given.field === null) caretAt.current = given.text.length;
        props.onWrite?.();
      },
      unqueue: () => {
        wait(false);
        setGoesOnceSaved(false);
      },
      go: () => {
        if (!going.current) return false;
        if (saving > 0) {
          wait(false);
          setGoesOnceSaved(true);
          return false;
        }
        if (content) send(true);
        else wait(false);
        return content;
      },
      holds: () => holdsWords(held.current),
    }));

    const toRow = (): boolean => {
      const stop = row.current?.querySelector<HTMLElement>("[data-stop]");
      stop?.focus();
      return stop != null;
    };
    const typeOnWords = (char: string) => {
      const line = box.current;
      if (!line || (field && mathsField.current?.type(char))) return;
      const before = line.value().slice(0, line.to());
      lay({ head: onto(before, char), tail: line.value().slice(line.to()) });
    };

    const onFieldKey = (event: KeyboardEvent, empty: boolean) => {
      const { key, shiftKey } = event;
      if (event.isComposing || event.metaKey || event.ctrlKey || event.altKey) return;
      if (key === "Tab") {
        if (!mathsField.current?.toPlaceholder(shiftKey) && !shiftKey && !toRow()) return;
      } else if (shiftKey) return;
      else if (key === "Enter") send();
      else if (key === "Escape" || (key === "Backspace" && empty)) closeField();
      else return;
      event.preventDefault();
      event.stopPropagation();
    };

    const onMathsKey = (event: KeyboardEvent, line: LineBox) => {
      const words = line.value();
      const found = mathsKey(event, words, { from: line.from(), to: line.to() }, pairs.current);
      if (!found || (found === "find" && field)) return;
      event.preventDefault();
      if (found === "find") return openFinder(true);
      pairs.current = found.pairs;
      if (found.head + found.tail === words) line.select(found.head.length);
      else lay(found);
    };

    const onKeyDown = (event: KeyboardEvent, line: LineBox) => {
      if (event.isComposing || event.keyCode === 229) return;
      const { key } = event;
      const plain = isPlain(event);
      const commanded = event.metaKey || event.ctrlKey || event.altKey;
      const taken = () => event.preventDefault();
      if (key === "Enter" && plain) {
        taken();
        return send();
      }
      if (key === "Tab" && plain && toRow()) return taken();
      const atEdge = card ? key === "ArrowDown" && line.from() === line.value().length : key === "ArrowUp" && line.to() === 0;
      if (props.onAcross && plain && atEdge) {
        taken();
        return props.onAcross();
      }
      if (key === "Tab" && event.shiftKey && !commanded && line.el.closest(".foot.asking")) {
        const choice = line.el.closest(".session")?.querySelector<HTMLElement>(".card .act");
        if (choice) {
          taken();
          return choice.focus();
        }
      }
      if (key === "Escape" && plain && !busy && (finder || menu || !rest)) {
        taken();
        event.stopPropagation();
        setFinder(null);
        setMenu(null);
        if (finder || menu) return;
        line.blur();
        return props.onPutAway?.();
      }
      if (key === "Backspace" && plain && line.value() === "" && quote !== null) {
        taken();
        return set({ quote: null });
      }
      if (key.startsWith("Arrow") || key === "Home" || key === "End") pairs.current = 0;
      if (reads && !commanded && !line.value().trimStart().startsWith("/")) onMathsKey(event, line);
    };

    const onBlur = (to: HTMLElement | null) => {
      pairs.current = 0;
      if (to && !to.closest(".line") && !holdsWords(held.current)) props.onPutAway?.();
    };

    const closeMenu = (back: boolean) => {
      if (menu === "more" && props.modelOpen) props.onModel?.();
      setMenu(null);
      if (back) toWords();
    };
    const openMore = () => {
      const line = moreButton.current?.closest(".line")?.getBoundingClientRect();
      const page = moreButton.current?.closest(".surface")?.getBoundingClientRect();
      const rem = parseFloat(getComputedStyle(document.documentElement).fontSize) || 17;
      setCramped(line !== undefined && page !== undefined && line.left - MARGIN.plus + MARGIN.menus * rem > page.right - MARGIN.edge);
      setMenu("more");
    };
    const moreRows = (): LineRow[] => {
      const closing = (run: () => void, back = false) => () => {
        closeMenu(back);
        run();
      };
      const symbols = field ? "Back to words" : finder ? "Hide the symbol finder" : "Find a symbol";
      const rows: (LineRow | false | undefined)[] = [
        { id: "attach", label: "Photo or file", icon: "photo", keys: keyFor("attach"), group: "attach", run: closing(() => void pick()) },
        props.onModel && { id: "model", label: "Model", icon: "model", detail: props.model ?? undefined, leads: true, group: "session", run: props.onModel },
        { id: "symbols", label: symbols, icon: "symbols", keys: keyFor("symbols"), group: "line", run: closing(toggleMaths) },
        !field && { id: "maths-field", label: "Maths field", icon: "maths", group: "line", run: closing(openField) },
        !field && (draws || asTyped) && { id: "as-typed", label: asTyped ? "Read the line as maths" : "Send as typed", group: "line", run: closing(flipTyped, true) },
      ];
      return rows.filter((each): each is LineRow => Boolean(each));
    };
    const flipTyped = () => set({ asTyped: !asTyped });

    const act = { type: "button", onMouseDown: keepKeys, "data-stop": card ? "" : undefined } as const;
    const stopKey = keyFor("stop-reply");
    const tools = (
      <span className="line-tools" role="group" aria-label={card ? undefined : "The line's tools"}>
        {!field && (asTyped || amongWords) && (
          <button
            {...act}
            className="quiet-act maths-as-typed"
            data-drive={asTyped ? "as-maths" : "as-typed"}
            data-role={asTyped ? "maths-as-typed" : undefined}
            title={asTyped ? "Draw the maths on the line again" : "Send the line as you typed it, with no maths drawn"}
            onClick={flipTyped}
          >
            {asTyped ? "Read as maths" : "As typed"}
          </button>
        )}
        {content || props.begins ? (
          <button
            {...act}
            className={`quiet-act send${content ? " ready" : ""}`}
            data-drive={card ? "send-answer" : "send"}
            title={busy ? "Goes when the tutor finishes" : undefined}
            onClick={() => send()}
          >
            {rest ? "Start" : "Send"} <span className="keys">↩</span>
          </button>
        ) : busy && props.onStop ? (
          <button {...act} className="quiet-act" data-drive="stop" title={`${props.cardWaits ? "Stop the tutor" : "Stop the reply"}   ${stopKey}`} onClick={props.onStop}>
            Stop
          </button>
        ) : null}
      </span>
    );

    const plusOpen = menu === "more" || props.modelOpen === true;
    const plus = (
      <button
        ref={moreButton}
        type="button"
        className={`plus${plusOpen ? " open" : ""}`}
        data-drive="more"
        aria-label={plusOpen ? "Close" : card ? "Add a photo or file to your answer, or maths" : "Add a photo or file, change the model, and more"}
        aria-haspopup="menu"
        aria-expanded={menu === "more"}
        title={plusOpen ? undefined : card ? "Photos, files, symbols" : "Photos, files, the model, symbols"}
        onMouseDown={keepKeys}
        onClick={() => (menu === "more" ? closeMenu(true) : openMore())}
      >
        <svg viewBox="0 0 12 12" width="12" height="12" aria-hidden="true">
          {plusOpen ? <path d="M2.5 2.5l7 7M9.5 2.5l-7 7" /> : <path d="M6 1.5v9M1.5 6h9" />}
        </svg>
      </button>
    );
    const veiled = menu === "more" ? moreButton.current?.closest(".surface") : null;

    const maths = field && (
      <MathsField
        key={field.made}
        ref={mathsField}
        label="Your answer in maths"
        initial={field.start}
        takes={field.takes}
        onChange={(latex) => set({ field: latex.trim() === "" ? null : latex })}
        onKey={onFieldKey}
      />
    );
    const fieldOnLine = field !== null && !field.below;
    const lineLabel = rest
      ? "Start, or say what to work on"
      : card
        ? "Your answer"
        : quote !== null
          ? "Say something about the passage"
          : "Say something to the tutor";

    return (
      <div
        className={`line lesson for-${role}${rest ? " first" : ""}${props.active ? " on" : ""}${typed ? " typed" : ""}${cramped && menu === "more" ? " cramped" : ""}`}
        data-line={role}
      >
        {quote !== null && <p className="quote" title="⌫ on an empty line takes it off" dangerouslySetInnerHTML={{ __html: `“${renderPlain(quote)}”` }} />}
        <div className="field-row">
          <span className="attached" role="group" aria-label="Files that go with the next message" aria-live="polite">
            {files.map((file) => (
              <span key={file} className="file">
                {fileName(file)}
                <button
                  type="button"
                  className="take-off"
                  aria-label={`Take ${fileName(file)} off`}
                  title="Take it off"
                  onClick={() => set({ files: files.filter((each) => each !== file) })}
                >
                  ×
                </button>
              </span>
            ))}
            {saving > 0 && <span className="file coming">Adding a file…</span>}
          </span>
          {!card && plus}
          <AnswerLine
            ref={box}
            reads={reads}
            hidden={fieldOnLine}
            drive={card ? "answer" : "composer"}
            label={lineLabel}
            value={text}
            placeholder={props.label || (props.placeholder ?? "")}
            shown={props.shown}
            onChange={change}
            onKey={onKeyDown}
            onPaste={onPaste}
            onBlur={onBlur}
            onPress={() => (pairs.current = 0)}
          />
          {fieldOnLine && maths}
          {!card && tools}
        </div>
        {field?.below && <div className="maths-row">{maths}</div>}
        {veiled && createPortal(<div className="plus-veil" aria-hidden="true" onMouseDown={(event) => (keepKeys(event), closeMenu(true))} />, veiled)}
        {menu === "more" && <LineMenu label="More" rows={moreRows()} opener={moreButton} onClose={closeMenu} plus />}
        {props.modelList}
        {(queued || goesOnceSaved) && (
          <p className="with">
            <span className="queued">{goesOnceSaved ? "goes when the file is added" : "goes when the tutor finishes"}</span>
          </p>
        )}
        {props.cardWaits && (
          <p className="with to-card" aria-hidden="true">
            <span className="keys">⇧⇥</span> answer the tutor
          </p>
        )}
        {finding && (
          <MathsFinder
            taskMaths={taskMaths}
            slashed={finder.slashed}
            onPut={(found) => {
              setFinder(null);
              putAt(finder, found);
            }}
            onClose={closeFinder}
            onField={openField}
          />
        )}
        {words.length > 0 && (
          <MathsWords
            words={words}
            inField={field !== null}
            onPut={(type) => box.current && putAt({ from: box.current.from(), to: box.current.to() }, putFor(type))}
            onFind={toggleMaths}
          />
        )}
        {card && (
          <AnswerRow
            row={row}
            memory={props.memory}
            before={plus}
            after={tools}
            onType={typeOnWords}
            onWords={toWords}
            onPast={props.onAcross ?? toWords}
          />
        )}
      </div>
    );
  }),
);
