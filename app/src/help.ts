export const HELP = { hint: "Can I have a hint?", unknown: "I don't know", lost: "I'm lost" } as const;

const ASKS_FOR_HELP = new Set([
  "hint",
  "a hint",
  "hint please",
  "can i have a hint",
  "can i get a hint",
  "i dont know",
  "dont know",
  "idk",
  "no idea",
  "i have no idea",
  "im lost",
  "i am lost",
  "im stuck",
  "i am stuck",
  "stuck",
  "skip",
]);

export function asksForHelp(text: string): boolean {
  const words = text
    .toLowerCase()
    .replace(/['‘’ʼ`]/g, "")
    .replace(/[^\p{L}\p{N}]+/gu, " ")
    .trim();
  return words === "" ? /^\s*\?+\s*$/.test(text) : ASKS_FOR_HELP.has(words);
}
