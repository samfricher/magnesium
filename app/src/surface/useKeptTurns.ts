import { startTransition, useEffect, useLayoutEffect, useMemo, useRef, useState, type Dispatch, type RefObject } from "react";

import { DRAWN_AT_MOST, OLDER_PAGE } from "../ahead";
import { api } from "../bridge";
import type { Action, LessonTurn } from "../lesson";
import { rebuild, type PageStart } from "../rebuild";
import { renderMarkdown } from "../render";
import { useLatest, useStable } from "../stable";
import type { LessonPage, Mark, Turn } from "../types";

type Held = { id: string | null; turns: Turn[]; start: PageStart; asking: boolean };
type Before = { id: string; turns: Turn[]; start: PageStart };

const heldFrom = (id: string | null, page: LessonPage): Held => ({ id, turns: page.turns, start: startOf(page), asking: false });
const startOf = (page: LessonPage): PageStart => ({ open: page.open_task ?? null, beforeMs: page.before_ms ?? null });
const NO_PAGE: LessonPage = { total: 0, from: 0, turns: [] };

const afterFrame = () =>
  new Promise<void>((done) =>
    requestAnimationFrame(() => {
      const channel = new MessageChannel();
      channel.port1.onmessage = () => done();
      channel.port2.postMessage(0);
    }),
  );

async function warmReplies(turns: Turn[]): Promise<void> {
  const left = turns.filter((turn) => !turn.interrupted && turn.tutor.trim() !== "").map((turn) => turn.tutor);
  while (left.length > 0) {
    await afterFrame();
    const until = performance.now() + 3;
    do renderMarkdown(left.shift() as string, true);
    while (left.length > 0 && performance.now() < until);
  }
}

type Given = {
  folder: string;
  session: string | null;
  turns: LessonTurn[];
  view: RefObject<HTMLElement>;
  reads: boolean;
  panel: boolean;
  dispatch: Dispatch<Action>;
};

export function useKeptTurns({ folder, session, turns, view, reads, panel, dispatch }: Given) {
  const held = useRef<Held>(heldFrom(null, NO_PAGE));
  const [unloaded, setUnloaded] = useState(0);
  const [before, setBefore] = useState<Before | null>(null);
  const [marks, setMarks] = useState<Mark[] | null>(null);
  const marksNow = useLatest(marks);

  const open = (id: string, page: LessonPage) => {
    held.current = heldFrom(id, page);
    setUnloaded(page.from);
    dispatch({ type: "shown", turns: rebuild(page.turns, null, id, held.current.start), task: page.last_noted });
  };
  const forget = () => {
    held.current = heldFrom(null, NO_PAGE);
    setUnloaded(0);
    setBefore(null);
  };
  const markAll = (id: string, all: Mark[]) => {
    setMarks(all);
    dispatch({ type: "marks", turns: rebuild(held.current.turns, all, id, held.current.start) });
  };

  const olderIfNear = useStable(() => {
    const from = held.current;
    const first = from.turns[0]?.ms;
    const el = view.current;
    if (!reads || from.asking || unloaded === 0 || first === undefined || from.id === null || from.id !== session) return;
    if (turns.length >= DRAWN_AT_MOST || !el || el.clientHeight === 0 || el.scrollTop > el.clientHeight * 2) return;
    from.asking = true;
    const read = async (id: string) => {
      const page = await api.lessonPage(folder, id, first, OLDER_PAGE);
      if (held.current === from && page.turns.length > 0) await warmReplies(page.turns);
      if (held.current !== from || page.turns.length === 0) return void (from.asking = false);
      from.start = startOf(page);
      from.turns = [...page.turns, ...from.turns];
      const older = rebuild(page.turns, marksNow.current, id, from.start);
      startTransition(() => {
        dispatch({ type: "older", turns: older });
        setUnloaded(page.from);
      });
    };
    read(from.id).catch(() => (from.asking = false));
  });
  useEffect(() => {
    if (!reads || unloaded === 0) return;
    const frame = requestAnimationFrame(olderIfNear);
    return () => cancelAnimationFrame(frame);
  }, [reads, unloaded, turns.length]);
  useLayoutEffect(() => {
    held.current.asking = false;
  }, [unloaded]);

  useEffect(() => {
    const from = held.current;
    const { id } = from;
    const first = from.turns[0]?.ms;
    if (!panel || unloaded === 0 || id === null || first === undefined || before?.id === id) return;
    let gone = false;
    const read = async () => {
      const page = await api.lessonPage(folder, id, first, DRAWN_AT_MOST * 3);
      if (!gone && held.current === from) startTransition(() => setBefore({ id, turns: page.turns, start: startOf(page) }));
    };
    read().catch(() => {});
    return () => {
      gone = true;
    };
  }, [panel, unloaded, before?.id]);

  const firstMs = turns[0]?.ms ?? Infinity;
  const undrawn = useMemo(() => {
    if (!before || before.id !== session) return [];
    return rebuild(before.turns.filter((turn) => turn.ms < firstMs), marks, before.id, before.start);
  }, [before, marks, firstMs, session]);
  const recorded = useMemo(() => [...undrawn, ...turns], [undrawn, turns]);

  return { open, forget, markAll, setMarks, olderIfNear, unloaded, marks: marksNow, recorded };
}
