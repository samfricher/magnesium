const LABEL = /^(?:task|check|quick check|question|your (?:turn|task|step|go)|try (?:it|this|one)|redo|paper redo|now you|still open|one more|next (?:one|task|question|problem))\b/i;
const LABELLED = /^ {0,3}(?:\*\*|__)([^*_\n]{1,60})(?:\*\*|__)/;
const HEADING = /^ {0,3}#{1,6}[ \t]+(.*?)(?:[ \t]*#+)?[ \t]*$/;
const RULED_OFF = /^ {0,3}(?:-{3,}|\*{3,}|_{3,})[ \t]*$/;
const FENCE = /^ {0,3}(`{3,}|~{3,})/;
const ONE_PARAGRAPH = 320;

export function askAt(reply: string): number {
  let [named, ruled, led] = [-1, -1, -1];
  let fence: string | null = null;
  let blank = true;
  let at = 0;
  for (const line of reply.split("\n")) {
    const mark = FENCE.exec(line)?.[1];
    if (fence !== null) {
      if (mark?.startsWith(fence) && line.trim() === mark) fence = null;
    } else if (mark) fence = mark;
    else {
      const lead = LABELLED.exec(line)?.[1] ?? "";
      if (HEADING.test(line) || LABEL.test(lead)) named = at;
      else if (blank && RULED_OFF.test(line)) ruled = at + line.length + 1;
      else if (blank && /^\p{L}{3}/u.test(lead) && line.includes("?")) led = at;
    }
    blank = line.trim() === "";
    at += line.length + 1;
  }
  const from = [named, ruled, led].find((each) => each >= 0) ?? 0;
  return reply.slice(from).trim() === "" ? 0 : from;
}

export const askOf = (reply: string): string => reply.slice(askAt(reply)).trim();

export function askInShort(reply: string): string {
  const ask = askOf(reply);
  const [first = "", ...rest] = ask.split("\n");
  const heading = HEADING.exec(first)?.[1];
  const body = rest.join("\n").trim();
  if (!heading || body === "") return heading ?? ask;
  return body.length > ONE_PARAGRAPH || /\n\s*\n/.test(body) ? heading : body;
}
