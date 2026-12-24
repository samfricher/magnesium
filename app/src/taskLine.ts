import { PIECES } from "./render";

export const texKey = (tex: string): string => tex.replace(/\\text\{([^{}]*)\}/g, "$1").replace(/[\s{}]+/g, "");

export function taskPlain(markdown: string): string {
  const kept: string[] = [];
  const keep = (text: string) => `\u0000${kept.push(text) - 1}\u0000`;
  const text = markdown
    .replace(/^\s*(?:\*\*)?quick check\s+\d+(?:\s+of\s+\d+)?\s*[:.]?\s*(?:\*\*)?\s*[:.]?\s*/i, "")
    .replace(PIECES, (whole, ...found) => {
      const { dollars, square, block, round, dollar } = found.at(-1);
      const tex = dollars ?? square ?? block ?? round ?? dollar;
      if (tex !== undefined) return keep(texKey(tex));
      const code = /(`+)(?!`)([^]*[^`])\1/.exec(whole)?.[2];
      return code ? keep(code) : whole;
    })
    .replace(/!?\[([^\]]*)\]\([^)]*\)/g, "$1")
    .replace(/(\*\*|__)(?=\S)([\s\S]*?\S)\1/g, "$2")
    .replace(/(?<![\p{L}\p{N}*])\*(?=\S)([\s\S]*?\S)\*(?![\p{L}\p{N}*])/gu, "$1")
    .replace(/(?<![\p{L}\p{N}_])_(?=\S)([\s\S]*?\S)_(?![\p{L}\p{N}_])/gu, "$1")
    .replace(/^(\*{1,3}|_{1,3})(?=\S)|(?<=\S)(\*{1,3}|_{1,3})$/g, "")
    .replace(/\\([\\`*_{}[\]()#+\-.!|<>~$])/g, "$1")
    .replace(/\u0000(\d+)\u0000/g, (_whole, n) => kept[n]);
  return text.replace(/\s+/g, " ").trim();
}

export const ASK_LABEL = /^(?:task|check|quick check|question|your (?:turn|task|step|go)|try (?:it|this|one)|redo|paper redo|now you|still open|one more|next (?:one|task|question|problem))\b/i;
export const asksUnder = (lead: string, paragraph: string) => /^\p{L}{3}/u.test(lead.trim()) && paragraph.includes("?");
const LABELLED = /^ {0,3}(?:\*\*|__)([^*_\n]{1,60})(?:\*\*|__)/;
const HEADING = /^ {0,3}#{1,6}[ \t]+(.*?)[ \t]*#*[ \t]*$/;
const RULED_OFF = /^ {0,3}(?:-{3,}|\*{3,}|_{3,})[ \t]*$/;
const FENCE = /^ {0,3}(`{3,}|~{3,})/;
const BLOCK_START = /^[ \t]{0,3}(?:```|~~~|#{1,6}[ \t]|[-*+][ \t]|\d+[.)][ \t]|\||>|\$\$|\\\[)/m;
const PARKED_AT_MOST = 320;

export function askOf(reply: string): string {
  let named = -1;
  let ruled = -1;
  let led = -1;
  let fence: string | null = null;
  let blank = true;
  let at = 0;
  for (const line of reply.split("\n")) {
    const mark = FENCE.exec(line)?.[1] ?? null;
    if (fence !== null) {
      if (mark !== null && mark[0] === fence[0] && mark.length >= fence.length && line.trim() === mark) fence = null;
    } else if (mark !== null) fence = mark;
    else {
      const lead = LABELLED.exec(line)?.[1] ?? "";
      if (HEADING.test(line) || ASK_LABEL.test(lead)) named = at;
      else if (blank && RULED_OFF.test(line)) ruled = at + line.length + 1;
      else if (blank && asksUnder(lead, line)) led = at;
    }
    blank = line.trim() === "";
    at += line.length + 1;
  }
  const ask = reply.slice(Math.max(0, named >= 0 ? named : ruled >= 0 ? ruled : led)).trim();
  return ask === "" ? reply.trim() : ask;
}

function headed(reply: string): { heading: string | null; body: string } {
  const ask = askOf(reply);
  const [first, ...rest] = ask.split("\n");
  const heading = HEADING.exec(first)?.[1] ?? null;
  const body = heading === null ? ask : rest.join("\n").trim();
  return body === "" ? { heading: null, body: heading ?? ask } : { heading, body };
}

export function parkedAsk(reply: string): string | null {
  const { body } = headed(reply);
  if (body === "" || /\n[ \t]*\n/.test(body) || BLOCK_START.test(body)) return null;
  return taskPlain(body).length <= PARKED_AT_MOST ? body : null;
}

export function askInShort(reply: string): string {
  const { heading, body } = headed(reply);
  return heading !== null && parkedAsk(reply) === null ? heading : body;
}
