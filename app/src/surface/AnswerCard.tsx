import type { ReactNode } from "react";

import { Line, Rich } from "./Rich";

type Props = {
  task: string;
  short: string | null;
  asks: boolean;
  hidden: boolean;
  linksOpen: boolean;
  opensNow: (path: string) => boolean;
  onSource: React.ComponentProps<typeof Rich>["onSource"];
  onNote: (text: string) => void;
  onAsk: () => void;
  place: string | undefined;
  children: ReactNode;
};

export function AnswerCard(props: Props) {
  return (
    <section className={`answer-card${props.asks ? "" : " beneath"}`} aria-label="The open task" data-role="answer-card" hidden={props.hidden}>
      {props.asks && (
        <div className="asked" data-role="card-question" onClick={(event) => !(event.target as HTMLElement).closest("a, button, code.path, .fmt-blank") && window.getSelection()?.isCollapsed !== false && props.onAsk()}>
          <Rich text={props.task} final linksOpen={props.linksOpen} opensNow={props.opensNow} onSource={props.onSource} onNote={props.onNote} place={props.place} />
        </div>
      )}
      {props.short !== null && (
        <p className="asked-short" aria-hidden="true">
          <Line text={props.short} />
        </p>
      )}
      {props.children}
    </section>
  );
}
