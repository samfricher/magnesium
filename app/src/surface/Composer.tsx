import { forwardRef, memo, useEffect, useId, useImperativeHandle, useMemo, useRef, useState } from "react";
import type { EditorView } from "@codemirror/view";

import type { Draft } from "../draft";
import { bareLine, type Role } from "../lesson";
import { drawsMaths, inSpan, putFor, wordsFor } from "../maths";
import { keyFor, usePlaced } from "../prefs";
import { renderPlain } from "../render";
import { selectedRange } from "../selection";
import { AnswerLine, focusLine, putWords } from "./AnswerLine";
import { MathsFinder, MathsWords } from "./MathsHelp";
import { keepKeys, MemorySwitch, type MemoryControl } from "./MemorySwitch";
import { ModelList, type ModelMenu } from "./ModelList";
import { Popup, toggleMenu } from "./Popup";
import type { FilesOnTheWay } from "./useAttaching";

export type ComposerHandle = { focus: () => void; symbols: () => void };

type Props = {
  role: Role;
  place: string;
  active: boolean;
  busy: boolean;
  queued: boolean;
  placeholder?: string;
  begins?: boolean;
  hint?: boolean;
  taskMaths?: string[];
  memory?: MemoryControl | null;
  models?: ModelMenu;
  files: FilesOnTheWay;
  onEdit: (role: Role, change: Partial<Draft>) => void;
  onSend: (role: Role) => void;
  onStop?: () => void;
  onAcross?: () => void;
};

const NO_MATHS: string[] = [];
const ICONS = {
  attach: "M2.5 3.5h11v9h-11z M2.5 10.5l3.2-3 2.6 2.4 1.8-1.6 3.4 3 M10.6 6.3a.9.9 0 1 0 0-1.8.9.9 0 0 0 0 1.8z",
  model: "M8 2.2l1.3 3.5 3.5 1.3-3.5 1.3L8 11.8 6.7 8.3 3.2 7l3.5-1.3z M12.6 10.6l.5 1.3 1.3.5-1.3.5-.5 1.3-.5-1.3-1.3-.5 1.3-.5z",
  symbols: "M11.8 3.5H4.5l3.6 4.5-3.6 4.5h7.3",
};
const LABELS: Record<Role, string> = { rest: "Start, or say what to work on", answer: "Your answer", chat: "Say something to the tutor" };

const fileName = (path: string) => path.split("/").pop() ?? path;

export const Composer = memo(
  forwardRef<ComposerHandle, Props>(function Composer(props, ref) {
    const { role, place, active, busy, queued, begins = false, taskMaths = NO_MATHS, memory, models, files, onEdit, onStop } = props;
    const card = role === "answer";
    const { text, quote, files: attached, asTyped } = usePlaced(place, card ? "answer" : "line");
    const saving = files.saving.includes(role);
    const box = useRef<EditorView>(null);
    const menu = useId();
    const [finder, setFinder] = useState<"asked" | "slashed" | null>(null);

    const edit = (change: Partial<Draft>) => onEdit(role, change);
    const focus = () => box.current && focusLine(box.current);
    const symbols = () => {
      if (finder) focus();
      setFinder(finder ? null : "asked");
    };
    const putHere = (words: string) => {
      if (!box.current) return;
      const { from, to } = box.current.state.selection.main;
      if (words !== "") putWords(box.current, from, to, words);
      focus();
    };
    useImperativeHandle(ref, () => ({ focus, symbols }));
    useEffect(() => {
      const at = document.activeElement;
      if (active && !selectedRange() && (!at || at === document.body || at.closest(".line > .field-row > .field"))) focus();
    }, [active, busy]);

    const content = !bareLine(text) || attached.length > 0;
    const draws = useMemo(() => role !== "rest" && !asTyped && drawsMaths(text), [role, asTyped, text]);
    const words = useMemo(() => wordsFor(taskMaths), [taskMaths]);

    const onKeyDown = (event: KeyboardEvent, line: EditorView) => {
      if (event.metaKey || event.ctrlKey || event.altKey || event.shiftKey) return;
      const { from, to } = line.state.selection.main;
      const typed = line.state.doc.toString();
      const atEdge = card ? event.key === "ArrowDown" && from === typed.length : event.key === "ArrowUp" && to === 0;
      const finds = event.key === "\\" && role !== "rest" && !asTyped && !typed.trimStart().startsWith("/") && !inSpan(typed.slice(0, from));
      if (event.key === "Enter") props.onSend(role);
      else if (props.onAcross && atEdge) props.onAcross();
      else if (event.key === "Backspace" && typed === "" && quote !== null) edit({ quote: null });
      else if (finds) setFinder("slashed");
      else return;
      event.preventDefault();
    };
    const onPaste = (event: ClipboardEvent) => {
      const pictures = Array.from(event.clipboardData?.files ?? []).filter((file) => file.type.startsWith("image/") || file.type === "application/pdf");
      if (pictures.length === 0) return;
      if (event.clipboardData?.getData("text/plain").trim() === "") event.preventDefault();
      files.paste(role, pictures);
    };

    const chosen = (run: () => void) => () => {
      toggleMenu(menu);
      run();
    };
    const row = (id: keyof typeof ICONS, label: string, end: string, run: () => void) => (
      <button type="button" role="menuitem" className="line-menu-row" data-nav data-drive={id} onClick={chosen(run)}>
        <svg className="line-menu-icon" viewBox="0 0 16 16" width="16" height="16" aria-hidden="true">
          <path d={ICONS[id]} />
        </svg>
        <span className="line-menu-label">{label}</span>
        <span className="line-menu-key">{end}</span>
      </button>
    );
    const plus = (
      <>
        <button type="button" className="plus" data-drive="more" aria-label="Photos, files, symbols and more" title="Photos, files, symbols and more" aria-haspopup="menu" tabIndex={card ? 0 : undefined} {...{ popovertarget: menu }} onMouseDown={keepKeys}>
          <svg viewBox="0 0 12 12" width="12" height="12" aria-hidden="true">
            <path d="M6 1.5v9M1.5 6h9" />
          </svg>
        </button>
        <Popup id={menu} className="plus-menu" role="menu" label="More">
          {row("attach", "Photo or file", keyFor("attach"), () => files.pick(role))}
          {models && row("model", "Model", `${models.name ?? ""} ›`, () => toggleMenu(models.id))}
          {role !== "rest" && row("symbols", "Find a symbol", keyFor("symbols"), symbols)}
        </Popup>
        {models && <ModelList {...models} />}
      </>
    );
    const tool = { type: "button", tabIndex: card ? 0 : undefined, onMouseDown: keepKeys } as const;
    const tools = (
      <span className="line-tools">
        {(asTyped || draws) && (
          <button {...tool} className="quiet-act" data-drive="as-typed" title={asTyped ? "Draw the maths on the line again" : "Send the line as you typed it, with no maths drawn"} onClick={() => edit({ asTyped: !asTyped })}>
            {asTyped ? "Read as maths" : "As typed"}
          </button>
        )}
        {content || begins ? (
          <button {...tool} className={`quiet-act send${content ? " ready" : ""}`} data-drive={card ? "send-answer" : "send"} title={busy ? "Goes when the tutor finishes" : undefined} onClick={() => props.onSend(role)}>
            {role === "rest" ? "Start" : "Send"} <span className="keys">↩</span>
          </button>
        ) : (
          onStop && (
            <button {...tool} className="quiet-act" data-drive="stop" title={`Stop the tutor   ${keyFor("stop-reply")}`} onClick={onStop}>
              Stop
            </button>
          )
        )}
      </span>
    );

    return (
      <div className={`line lesson for-${role}`}>
        {quote !== null && <p className="quote" title="⌫ on an empty line takes it off" dangerouslySetInnerHTML={{ __html: `“${renderPlain(quote)}”` }} />}
        <div className="field-row">
          <span className="attached" role="group" aria-label="Files that go with the next message" aria-live="polite">
            {attached.map((file) => (
              <span key={file} className="file">
                {fileName(file)}
                <button type="button" className="take-off" aria-label={`Take ${fileName(file)} off`} title="Take it off" onClick={() => edit({ files: attached.filter((each) => each !== file) })}>
                  ×
                </button>
              </span>
            ))}
            {saving && <span className="file coming">Adding a file…</span>}
          </span>
          {!card && plus}
          <AnswerLine
            ref={box}
            reads={role !== "rest" && !asTyped}
            drive={card ? "answer" : "composer"}
            label={quote === null ? LABELS[role] : "Say something about the passage"}
            value={text}
            placeholder={props.placeholder ?? ""}
            onChange={(next) => edit(next === "" ? { text: next, asTyped: false } : { text: next })}
            onKey={onKeyDown}
            onPaste={onPaste}
          />
          {!card && tools}
        </div>
        {queued && (
          <p className="with">
            <span className="queued">{saving ? "goes when the file is added" : "goes when the tutor finishes"}</span>
          </p>
        )}
        {props.hint && (
          <p className="with to-card" aria-hidden="true">
            <span className="keys">⇧⇥</span> answer the tutor
          </p>
        )}
        {finder ? (
          <MathsFinder
            taskMaths={taskMaths}
            slashed={finder === "slashed"}
            onDone={(put) => {
              setFinder(null);
              putHere(put);
            }}
          />
        ) : (
          card && words.length > 0 && <MathsWords words={words} onPut={(type) => putHere(putFor(type).put)} onFind={symbols} />
        )}
        {card && (
          <div className="answer-row" role="group" aria-label="How you are answering" data-role="answer-row">
            {plus}
            {memory && <MemorySwitch {...memory} />}
            <span className="answer-end">{tools}</span>
          </div>
        )}
      </div>
    );
  }),
);
