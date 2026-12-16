export type Box = "card" | "line";

export type Waiting = { boxes: Box[]; going: boolean };

export const NONE_WAITING: Waiting = { boxes: [], going: false };

export function waits(waiting: Waiting, box: Box, on: boolean): Waiting {
  const others = waiting.boxes.filter((each) => each !== box);
  if (on && waiting.boxes.includes(box)) return waiting;
  if (!on && others.length === waiting.boxes.length) return waiting;
  return { ...waiting, boxes: on ? [...others, box] : others };
}

export function nextToGo(waiting: Waiting, free: (box: Box) => boolean): { waiting: Waiting; box: Box | null } {
  const box = waiting.boxes[0];
  if (waiting.going || box === undefined || !free(box)) return { waiting, box: null };
  return { waiting: { boxes: waiting.boxes.slice(1), going: true }, box };
}

export function reached(waiting: Waiting): Waiting {
  return waiting.going ? { ...waiting, going: false } : waiting;
}
