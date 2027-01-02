import { startTransition, useEffect, useRef, useState } from "react";

import { api } from "../bridge";
import { taskOf, withMark, type Action } from "../lesson";
import { rebuild, type PageStart } from "../rebuild";
import { renderMarkdown } from "../render";
import { useStable } from "../stable";
import type { LessonPage, Mark, Turn } from "../types";

const OLDER_PAGE = 12;

type Held = { id: string; turns: Turn[]; start: PageStart };

const startOf = (page: LessonPage): PageStart => ({ open: page.open_task ?? null, beforeMs: page.before_ms ?? null });
const afterFrame = () => new Promise<void>((done) => requestAnimationFrame(() => setTimeout(done)));

async function warmReplies(turns: Turn[]): Promise<void> {
  const left = turns.map((turn) => turn.tutor).filter((tutor) => tutor.trim() !== "");
  while (left.length > 0) {
    await afterFrame();
    const until = performance.now() + 3;
    do renderMarkdown(left.pop() ?? "", true);
    while (left.length > 0 && performance.now() < until);
  }
}

export function useKeptTurns(folder: string, active: boolean, dispatch: (action: Action) => void) {
  const held = useRef<Held | null>(null);
  const marks = useRef<Mark[]>([]);
  const [unloaded, setUnloaded] = useState(0);

  const open = (id: string, page: LessonPage) => {
    held.current = { id, turns: page.turns, start: startOf(page) };
    dispatch({ type: "shown", turns: rebuild(page.turns, [], held.current.start), task: page.last_noted ? taskOf(page.last_noted.task, page.last_noted.check) : "not on record" });
    setUnloaded(page.from);
  };
  const forget = () => {
    held.current = null;
    setUnloaded(0);
  };
  const markAll = (all: Mark[]) => {
    marks.current = all;
    if (held.current) dispatch({ type: "marks", turns: rebuild(held.current.turns, all, held.current.start) });
  };
  const mark = (change: Mark | string) => {
    if (typeof change === "string") marks.current = marks.current.filter((each) => each.id !== change);
    else marks.current = marks.current.some((each) => each.id === change.id) ? withMark(marks.current, change) : [...marks.current, change];
  };

  const older = useStable(async (still: () => boolean) => {
    const from = held.current;
    const first = from?.turns[0];
    if (!from || !first) return;
    const page = await api.lessonPage(folder, from.id, first.ms, OLDER_PAGE);
    await warmReplies(page.turns);
    if (!still() || held.current !== from) return;
    held.current = { id: from.id, turns: [...page.turns, ...from.turns], start: startOf(page) };
    startTransition(() => {
      dispatch({ type: "older", turns: rebuild(page.turns, marks.current, startOf(page)) });
      setUnloaded(page.turns.length === 0 ? 0 : page.from);
    });
  });
  useEffect(() => {
    if (!active || unloaded === 0) return;
    let still = true;
    older(() => still).catch(() => {});
    return () => void (still = false);
  }, [active, unloaded]);

  return { open, forget, markAll, mark, marks };
}
