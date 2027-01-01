type FormatKind = "steps" | "compare" | "predict";
export type FormatBlock = { kind: FormatKind; body: string; start: number; end: number; closed: boolean };

const KINDS: FormatKind[] = ["steps", "compare", "predict"];

export const FENCED = /^ {0,3}(?<fence>(?<mark>[`~])\k<mark>{2,})(?<info>[^\n]*)(?:\n(?:(?<body>[^]*?)^[^\S\n]*\k<fence>\k<mark>*[^\S\n]*(?:\n|$)|(?<cut>[^]*)))?/gm;

export function formatBlocks(src: string): FormatBlock[] {
  return Array.from(src.matchAll(FENCED)).flatMap(({ 0: whole, index: start, groups: { info = "", body, cut = "" } = {} }) => {
    const kind = KINDS.find((each) => each === info.trim());
    return kind ? [{ kind, body: (body ?? cut).replace(/\n$/, ""), start, end: start + whole.length, closed: body !== undefined }] : [];
  });
}

export type Step = { n: number; text: string; blank: boolean; wanted: string };

const GAP = String.raw`(?:\?|_{2,}|\.{3}\s*\?|\[\s*\?\s*\]|\{\s*\?\s*\})`;
const BLANK = new RegExp(String.raw`(?:^|(?<=\s|=|\\[,;:!]))${GAP}(?=\s|\$|$)`, "g");
const ALONE = new RegExp(`^${GAP}$`);
const STEP = /^\s*(\*\*)?(?:step\s+[0-9]+(\*\*)?\s*[.):]|[0-9]+[.)])(\*\*)?\s+(.*)$/i;
const BULLET = /^[-*+•]\s+/;
const UNFINISHED = /(?::|=\s*(?:\{\s*\})?\s*\$?)$/;

export function closeMath(text: string): string {
  const parts = text.split("$");
  if (parts.length % 2 === 0) return text;
  return parts.map((part, at) => (at % 2 === 1 ? part.trim() : part)).join("$");
}

export function stepsOf(body: string, closed = true): { intro: string; steps: Step[] } {
  const lines = body.split("\n");
  const numbered = lines.some((line) => STEP.test(line));
  const byLine = !numbered && (closed || lines.filter((line) => line.trim() !== "").length > 2);
  const intro: string[] = [];
  const texts: string[] = [];
  for (const line of lines) {
    const words = line.trim();
    const item = numbered ? STEP.exec(line) : null;
    const last = texts.length - 1;
    if (item) texts.push(`${item[1] && !item[2] && !item[3] ? "**" : ""}${(item[4] ?? "").trim()}`);
    else if (last < 0 && !byLine) intro.push(line);
    else if (words === "") continue;
    else if (byLine && (last < 0 || !/^\s/.test(line))) texts.push(words.replace(BULLET, ""));
    else if (!byLine && ALONE.test(words) && !UNFINISHED.test(texts[last] ?? "")) texts.push(words);
    else texts[last] += `\n${words}`;
  }
  const steps = texts.map((text, at) => {
    const wanted = text.replace(BLANK, "").replace(/\s+/g, " ").trim();
    return { n: at + 1, text, blank: wanted !== text.replace(/\s+/g, " "), wanted };
  });
  return { intro: intro.join("\n").trim(), steps };
}

export function casesOf(body: string): { intro: string; cases: { title: string; body: string }[] } {
  const [intro = "", ...parts] = body.split(/^[^\S\n]*#{2,3}[^\S\n]+(.*)$/m);
  const cases = parts.flatMap((title, at) => (at % 2 === 0 ? [{ title: title.trim(), body: (parts[at + 1] ?? "").trim() }] : []));
  return { intro: intro.trim(), cases };
}

export function answerLabel(reply: string): string | null {
  for (const block of formatBlocks(reply).reverse()) {
    if (block.kind === "predict") return "Your prediction";
    const blanks = block.kind === "steps" ? stepsOf(block.body, block.closed).steps.filter((step) => step.blank) : [];
    const [blank, ...more] = blanks;
    if (blank && more.length === 0) return `Step ${blank.n}`;
  }
  return null;
}
