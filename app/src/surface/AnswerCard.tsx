import type { ComponentProps, ReactNode } from "react";

import { selecting } from "../selection";
import { Line, Rich } from "./Rich";

type Props = {
  task: string;
  short: string;
  asks: boolean;
  hidden: boolean;
  onAsk: () => void;
  children: ReactNode;
} & Pick<ComponentProps<typeof Rich>, "folder" | "linksOpen" | "opensNow" | "onSource" | "onNote" | "place">;

export function AnswerCard({ task, short, asks, hidden, onAsk, children, ...question }: Props) {
  const onClick = (event: React.MouseEvent) => {
    if (!(event.target as HTMLElement).closest("a, button, code.path, .fmt-blank") && !selecting()) onAsk();
  };
  return (
    <section className={`answer-card${asks ? "" : " beneath"}`} aria-label="The open task" data-role="answer-card" hidden={hidden}>
      {asks && (
        <div className="asked" data-role="card-question" onClick={onClick}>
          <Rich text={task} final {...question} />
        </div>
      )}
      <p className="asked-short" aria-hidden="true">
        <Line text={short} />
      </p>
      {children}
    </section>
  );
}
