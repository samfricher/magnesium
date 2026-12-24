import type { Prefs } from "./prefs";

type FixedKey = [keys: string[], what: string];

export function fixedKeys(answer: Prefs["answer"]): FixedKey[][] {
  return [
    [
      [["↩"], "send"],
      [["⇧↩"], "a new line"],
      [["esc"], "stop the reply, or leave the line"],
    ],
    [
      [["⇥"], "from your answer, to the buttons under it"],
      [["Space"], "from memory, or not"],
    ],
    ...(answer === "card"
      ? [
          [
            [["↓"], "from the end of your answer, to the line"],
            [["↑"], "from the start of the line, to your answer"],
          ] as FixedKey[],
        ]
      : []),
    [
      [["⌘1", "⌘9"], "a tab"],
      [["⇧⌘[", "⇧⌘]"], "the tab before or after"],
    ],
  ];
}
