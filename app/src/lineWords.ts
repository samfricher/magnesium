type Line = { text: () => string; write: (text: string) => void };

const lines = new Map<string, Line>();
const waiting = new Map<string, string>();
const lastPut = new Map<string, string>();

export function withWords(line: string, words: string, before: string | undefined): string {
  const kept = line.trimEnd();
  const own = before !== undefined && kept.endsWith(before) ? kept.slice(0, kept.length - before.length).trimEnd() : kept;
  return own === "" ? words : `${own}\n${words}`;
}

function put(key: string, line: Line, words: string): void {
  const next = withWords(line.text(), words, lastPut.get(key));
  lastPut.set(key, words);
  line.write(next);
}

export function putOnLine(key: string, words: string): void {
  const line = lines.get(key);
  if (line) put(key, line, words);
  else waiting.set(key, words);
}

export function takeWords(key: string, line: Line): () => void {
  lines.set(key, line);
  const words = waiting.get(key);
  if (words !== undefined) {
    waiting.delete(key);
    put(key, line, words);
  }
  return () => {
    if (lines.get(key) === line) lines.delete(key);
  };
}
