type FixedKey = [keys: string[], what: string];

export const FIXED_KEYS: FixedKey[][] = [
  [
    [["↩"], "send"],
    [["⇧↩"], "a new line"],
    [["esc"], "stop the reply, or leave the line"],
  ],
  [
    [["⇥"], "from your answer, to the buttons under it"],
    [["Space"], "from memory, or not"],
  ],
  [
    [["↓"], "from the end of your answer, to the line"],
    [["↑"], "from the start of the line, to your answer"],
  ],
  [
    [["⌘2", "⌘9"], "a tab"],
    [["⇧⌘[", "⇧⌘]"], "the tab before or after"],
  ],
];
