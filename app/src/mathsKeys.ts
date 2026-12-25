import { enclosed, typeOnto } from "./maths";

export type Caret = { from: number; to: number };
export type Edit = { head: string; tail: string };

function inMath(before: string): boolean {
  let display = false;
  let inline = false;
  for (let i = 0; i < before.length; i++) {
    const c = before[i];
    if (c === "\n") inline = false;
    else if (c === "\\") i += 1;
    else if (c === "$" && before[i + 1] === "$" && !inline) {
      display = !display;
      i += 1;
    } else if (c === "$" && !display) inline = !inline;
  }
  return display || inline;
}

const inCode = (before: string): boolean => before.slice(before.lastIndexOf("\n") + 1).split("`").length % 2 === 0;

type Press = { key: string; shiftKey: boolean };

export function mathsKey({ key, shiftKey }: Press, line: string, { from, to }: Caret, pairs: number): (Edit & { pairs: number }) | "find" | null {
  const before = line.slice(0, from);
  const after = line.slice(to);
  const edit = (head: string, tail: string, pairsNow = pairs) => ({ head, tail, pairs: pairsNow });
  if (inMath(before) || inCode(before)) return null;
  if (key === "\\" && !shiftKey) return "find";
  if (from !== to) {
    const picked = line.slice(from, to);
    if (key === "(") return edit(typeOnto(`${before}(${picked}`, ")"), after);
    if (key !== "/" && key !== "^") return null;
    const whole = /^[\p{L}\p{M}\p{N}.]+$/u.test(picked) || enclosed(picked);
    return edit(whole ? typeOnto(before + picked, key) : typeOnto(`${before}(${picked}`, `)${key}`), after);
  }
  const closer = key === "(" ? ")" : key === "[" ? "]" : null;
  if (closer && /^(?:$|[\s)\]},;])/.test(after)) return edit(typeOnto(before, key), closer + after, pairs + 1);
  if (pairs === 0) return null;
  if ((key === ")" || key === "]") && after.startsWith(key)) return edit(typeOnto(before, key), after.slice(1), pairs - 1);
  const empty = (before.endsWith("(") && after.startsWith(")")) || (before.endsWith("[") && after.startsWith("]"));
  return key === "Backspace" && !shiftKey && empty ? edit(before.slice(0, -1), after.slice(1), pairs - 1) : null;
}
