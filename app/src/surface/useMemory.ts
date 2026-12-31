import { useEffect, useMemo } from "react";

import { isPaper, onLooked, tellLooked } from "../docs";
import { fromMemory, linksOpenBeside, lookedAt, openTask, sourceOf, turnMemory, type Memory, type SessionState } from "../lesson";
import { flushPlaces, keepPlace, placeOf, usePlaced } from "../prefs";
import { useStable } from "../stable";
import type { MemoryControl } from "./MemorySwitch";

export function useMemory(folder: string, place: string, session: SessionState, shown: string | null, inView: boolean) {
  const kept = usePlaced(place, "memory");
  const task = openTask(session);
  const text = task?.text ?? null;
  const on = fromMemory(task, kept);
  const practice = task?.check === true && !on;
  const covers = on && shown !== null && !isPaper(shown);
  const looking = task !== null && !on && inView && shown !== null && !isPaper(shown);

  const keep = (memory: Memory) => {
    keepPlace(place, { memory });
    flushPlaces();
  };
  const looked = useStable(() => {
    const { memory } = placeOf(place);
    const next = task && lookedAt(task, memory);
    if (next && next !== memory) keep(next);
  });
  useEffect(() => onLooked((at) => at === folder && looked()), [folder]);
  useEffect(() => {
    if (looking) tellLooked(folder);
  }, [looking, text, folder]);

  const turn = useStable((next: boolean) => {
    if (task) keep(turnMemory(task, kept, next));
  });
  const control = useMemo<MemoryControl | null>(() => (text === null ? null : { on, practice, turn }), [text === null, on, practice]);
  return { control, covers, linksOpen: linksOpenBeside(session, on), source: sourceOf(task, kept) };
}
