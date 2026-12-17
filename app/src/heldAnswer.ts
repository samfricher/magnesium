import type { LessonTurn, SessionState } from "./lesson";

export type HomeAnswer = { words: string; question: string; id: string | null };

export type Held = HomeAnswer & {
  key: string;
  ms: number;
  ended: boolean;
  sending: boolean;
  reading: boolean;
  back: boolean;
  posed?: string | null;
};

let made = 0;

export function hold(answer: HomeAnswer, now: number): Held {
  made += 1;
  return { ...answer, words: answer.words.trim(), key: `home-${made}`, ms: now, ended: false, sending: false, reading: false, back: false };
}

export function becameTurn(held: Held, session: Pick<SessionState, "earlier" | "live">): boolean {
  return session.live?.held === held.key || session.earlier.some((turn) => turn.held === held.key);
}

export function heldTurn(held: Held): LessonTurn {
  return { session: "", ms: held.ms, learner: held.words, tutor: "", interrupted: false, said: "answer", held: held.key };
}

export function withHeld(turns: LessonTurn[], held: Held | null, session: Pick<SessionState, "earlier" | "live">): LessonTurn[] {
  return held && !becameTurn(held, session) ? [...turns, heldTurn(held)] : turns;
}

export function turnKey(turn: LessonTurn, index: number): string {
  return turn.held ?? `${turn.ms}-${index}`;
}

export type LineTaking = { holds: () => boolean; write: (chars: string) => void };

export function giveToLine(held: Held, line: LineTaking | null, waited: number, patience: number): "given" | "wait" | "no-line" {
  if (!line) return "no-line";
  const holds = line.holds();
  if (holds && waited < patience) return "wait";
  line.write(holds ? ` ${held.words}` : held.words);
  return "given";
}
