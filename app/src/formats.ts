export type FormatKind = "steps" | "compare" | "predict";

export type FormatBlock = { kind: FormatKind; body: string; start: number; end: number; closed: boolean };

const OPEN = /^ {0,3}(`{3,}|~{3,})\s*(steps|compare|predict)\s*$/;

export function formatBlocks(src: string): FormatBlock[] {
  const out: FormatBlock[] = [];
  let at = 0;
  while (at < src.length) {
    const lineEnd = src.indexOf("\n", at);
    const line = src.slice(at, lineEnd === -1 ? src.length : lineEnd);
    const open = OPEN.exec(line);
    const fence = /^ {0,3}(`{3,}|~{3,})/.exec(line);
    if (fence) {
      const bodyStart = lineEnd === -1 ? src.length : lineEnd + 1;
      let close = bodyStart;
      let end = src.length;
      let bodyEnd = src.length;
      let closed = false;
      while (close < src.length) {
        const next = src.indexOf("\n", close);
        const each = src.slice(close, next === -1 ? src.length : next);
        const trimmed = each.trimStart();
        if (trimmed.startsWith(fence[1]) && trimmed.replace(new RegExp(`^\\${fence[1][0]}+`), "").trim() === "") {
          bodyEnd = close;
          end = next === -1 ? src.length : next + 1;
          closed = true;
          break;
        }
        if (next === -1) break;
        close = next + 1;
      }
      if (open) out.push({ kind: open[2] as FormatKind, body: src.slice(bodyStart, bodyEnd).replace(/\n$/, ""), start: at, end, closed });
      at = end;
      continue;
    }
    if (lineEnd === -1) break;
    at = lineEnd + 1;
  }
  return out;
}

export type Step = { n: number; text: string; blank: boolean; wanted: string };

const GAP = String.raw`(?:\?|_{2,}|\.{3}\s*\?|\[\s*\?\s*\]|\{\s*\?\s*\})`;
const BLANK = new RegExp(String.raw`(?:^|(?<=\s)|(?<==)|(?<=\\[,;:!]))${GAP}(?=\s|\$|$)`, "g");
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
    const item = numbered ? STEP.exec(line) : null;
    const words = line.trim();
    const last = texts.length - 1;
    if (item) {
      texts.push(`${item[1] && !item[2] && !item[3] ? "**" : ""}${item[4].trim()}`);
      continue;
    }
    if (!byLine && last < 0) {
      intro.push(line);
      continue;
    }
    if (words === "") continue;
    const begins = byLine ? last < 0 || !/^\s/.test(line) : ALONE.test(words) && !UNFINISHED.test(texts[last]);
    if (begins) texts.push(byLine ? words.replace(BULLET, "") : words);
    else texts[last] = `${texts[last]}\n${words}`;
  }
  const steps = texts.map((text, at) => {
    const wanted = text.replace(BLANK, "").replace(/\s+/g, " ").trim();
    return { n: at + 1, text, blank: wanted !== text.replace(/\s+/g, " "), wanted };
  });
  return { intro: intro.join("\n").trim(), steps };
}

export type Case = { title: string; body: string };

export function casesOf(body: string): { intro: string; cases: Case[] } {
  const intro: string[] = [];
  const cases: Case[] = [];
  for (const line of body.split("\n")) {
    const head = /^\s*#{2,3}\s+(.*)$/.exec(line);
    if (head) cases.push({ title: head[1].trim(), body: "" });
    else if (cases.length > 0) cases[cases.length - 1].body += `${line}\n`;
    else intro.push(line);
  }
  return { intro: intro.join("\n").trim(), cases: cases.map((each) => ({ ...each, body: each.body.trim() })) };
}

export type Ask = { label: string; prefix: string };

export function answerAsk(reply: string): Ask | null {
  const blocks = formatBlocks(reply);
  for (let i = blocks.length - 1; i >= 0; i--) {
    const block = blocks[i];
    if (block.kind === "predict") return { label: "Your prediction", prefix: "Prediction: " };
    if (block.kind === "steps") {
      const blanks = stepsOf(block.body, block.closed).steps.filter((step) => step.blank);
      if (blanks.length === 1) return { label: `Step ${blanks[0].n}`, prefix: `Step ${blanks[0].n}: ` };
    }
  }
  return null;
}
