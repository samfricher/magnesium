import { useCallback, useEffect, useLayoutEffect, useReducer, useRef, useState } from "react";

import { holdsWords, NO_DRAFT, sameDraft, together, type Draft, type Sent } from "../draft";
import { keepPlace, placeOf } from "../prefs";
import { useLatest, useStable } from "../stable";
import type { ComposerHandle } from "./Composer";

type Box = "card" | "line";

type Given = {
  cards: boolean;
  cardNumber: number;
  cardUp: boolean;
  place: string;
  loading: boolean;
  inLesson: boolean;
  settled: boolean;
  replying: boolean;
  paused: boolean;
  free: (box: Box) => boolean;
  onGivenBack: (sent: Sent) => void;
};

const unsure = (draft: Draft): Draft => ({ ...draft, confidence: null });

export function useBoxes({ cards, cardNumber, cardUp, place, loading, inLesson, settled, replying, paused, free, onGivenBack }: Given) {
  const line = useRef<ComposerHandle>(null);
  const card = useRef<ComposerHandle>(null);

  const [side, drawSide] = useState<"answer" | "chat">("answer");
  const sideNow = useLatest(side);
  const setSide = (next: "answer" | "chat") => {
    sideNow.current = next;
    drawSide(next);
  };
  const onCard = useStable(() => cardUp && sideNow.current === "answer" && card.current !== null);
  const front = useStable(() => (onCard() ? card.current : line.current));
  const boxInFront = () => {
    const answering = onCard();
    return () => (answering ? card.current : null) ?? line.current;
  };
  const toCard = useStable(() => {
    setSide("answer");
    card.current?.focus();
  });
  const toChat = useStable(() => {
    setSide("chat");
    line.current?.focus();
  });

  const queue = useRef<{ boxes: Box[]; going: boolean }>({ boxes: [], going: false });
  const waits = (box: Box, on: boolean) => {
    const others = queue.current.boxes.filter((each) => each !== box);
    if (on !== queue.current.boxes.includes(box)) queue.current.boxes = on ? [...others, box] : others;
  };
  const cardWaits = useStable((on: boolean) => waits("card", on));
  const lineWaits = useStable((on: boolean) => waits("line", on));
  const unqueue = () => {
    card.current?.unqueue();
    line.current?.unqueue();
    queue.current = { boxes: [], going: false };
  };
  useEffect(() => {
    if (replying) queue.current.going = false;
    while (!replying && !queue.current.going) {
      const [next, ...others] = queue.current.boxes;
      if (next === undefined || !free(next)) return;
      queue.current = { boxes: others, going: true };
      if (!(next === "card" ? card : line).current?.go()) queue.current.going = false;
    }
  });

  useLayoutEffect(() => {
    if (cardUp && !line.current?.holds()) setSide("answer");
  }, [cardUp, cardNumber]);

  const left = useRef<{ draft: Draft; card: number } | null>(null);
  const onGone = useCallback((draft: Draft) => void (left.current = { draft, card: cardNumber }), [cardNumber]);

  const cardsWere = useRef(cards);
  const apart = useRef<{ both: Draft; answer: Draft; chat: Draft } | null>(null);
  useLayoutEffect(() => {
    if (cardsWere.current === cards) return;
    cardsWere.current = cards;
    if (!inLesson || !line.current) return;
    const there = line.current.draft();
    const at = document.activeElement;
    const take = !paused && (at === null || at === document.body || at.closest(".line.lesson") !== null);
    if (!cards) {
      const answer = left.current?.draft;
      left.current = null;
      if (!answer) return;
      line.current.put(together(answer, there), take);
      apart.current = { both: line.current.draft(), answer, chat: there };
      return keepPlace(place, { answer: NO_DRAFT });
    }
    const was = apart.current;
    apart.current = null;
    if (!holdsWords(there)) return;
    if (card.current && was && sameDraft(was.both, there)) {
      line.current.put(was.chat, false);
      card.current.put(was.answer, take);
    } else if (card.current && there.quote === null) {
      line.current.put(NO_DRAFT, false);
      card.current.put(together(card.current.draft(), there), take);
    } else line.current.put(unsure(there), false);
  }, [cards]);

  useLayoutEffect(() => {
    const gone = left.current;
    if (!gone || !card.current || gone.card !== cardNumber) return;
    left.current = null;
    if (!sameDraft(card.current.draft(), gone.draft)) card.current.put(together(gone.draft, card.current.draft()), false);
  });

  const comingBack = useRef<Sent | null>(null);
  const [, drawAgain] = useReducer((n: number) => n + 1, 0);
  const giveBack = (sent: Sent) => {
    unqueue();
    comingBack.current = sent;
    drawAgain();
  };
  useLayoutEffect(() => {
    const sent = comingBack.current;
    if (!sent || loading) return;
    const wasAnswer = sent.role === "answer" || sent.role === "line";
    const answer = cards && sent.draft.quote === null && wasAnswer ? card.current : null;
    const to = answer ?? line.current;
    if (!to) return;
    comingBack.current = null;
    const other = answer ? line.current : card.current;
    const writing = document.activeElement?.closest(".line.lesson") ?? null;
    const writingElsewhere = other?.holds() === true && writing !== null && writing.classList.contains("for-answer") !== (answer !== null);
    const take = !paused && !writingElsewhere;
    if (answer && take) setSide("answer");
    to.put(together(answer || !cards || sent.role === "chat" ? sent.draft : unsure(sent.draft), to.draft()), take);
    onGivenBack(sent);
  });

  useEffect(() => {
    if (!settled || !line.current) return;
    const words = left.current?.draft ?? (cardNumber === 0 ? placeOf(place).answer : NO_DRAFT);
    left.current = null;
    if (!holdsWords(words)) return;
    line.current.put(together(line.current.draft(), cards ? unsure(words) : words), !paused && !cardUp);
    keepPlace(place, { answer: card.current?.draft() ?? NO_DRAFT });
  }, [settled, cardNumber, place]);

  return { line, card, side, setSide, onCard, front, boxInFront, toCard, toChat, cardWaits, lineWaits, onGone, giveBack, unqueue };
}
