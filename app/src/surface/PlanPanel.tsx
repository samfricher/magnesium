import { memo, type ReactNode } from "react";

import type { Plan } from "../types";
import { shortDay, type PlanDiff } from "../words";
import { Line } from "./Line";

const MOVED_WORDS = { up: "moved up", down: "moved down", new: "new" };

export const PlanPanel = memo(function PlanPanel({ plan, changed, children }: { plan: Plan | null; changed: PlanDiff | null; children?: ReactNode }) {
  const current = plan?.items.find((item) => item.status !== "done")?.id;
  return (
    <div className="plan-view" aria-label="The plan" data-role="plan-panel">
      {plan === null ? (
        <p className="panel-note">Reading the plan…</p>
      ) : (
        <>
          {(plan.title ?? plan.exam_date) !== null && (
            <header className="panel-head">
              <span className="panel-title">
                <Line text={plan.title ?? "The plan"} />
              </span>
              {plan.exam_date && <span className="panel-date">{shortDay(plan.exam_date)}</span>}
            </header>
          )}
          {changed?.examFrom && changed.examFrom !== plan.exam_date && (
            <p className="panel-was changed" data-role="plan-moved">
              moved from {shortDay(changed.examFrom)}
            </p>
          )}
          {plan.items.length > 0 && (
            <ol className="panel-items" aria-label="What to work on">
              {plan.items.map((item) => {
                const moved = changed?.moved[item.id];
                const here = item.id === current;
                return (
                  <li
                    key={item.id}
                    className={`${item.status}${here ? " current" : ""}${moved ? " changed" : ""}`}
                    aria-current={here ? "step" : undefined}
                    data-drive={`plan-${item.id}`}
                  >
                    <span className={here ? "panel-mark here" : "panel-mark"} aria-hidden="true">
                      {item.status === "done" ? "✓" : here ? "●" : ""}
                    </span>
                    <span className="panel-item">
                      <Line text={item.title} />
                      {item.solutions_given > 0 && <span className="panel-day">{item.solutions_given === 1 ? "1 solution given" : `${item.solutions_given} solutions given`}</span>}
                      {moved && <span className="panel-day">{MOVED_WORDS[moved]}</span>}
                    </span>
                  </li>
                );
              })}
            </ol>
          )}
          {plan.items.length === 0 && !plan.exam_date && <p className="panel-note">No plan yet. Tell the tutor what this space is for, and it writes one.</p>}
        </>
      )}
      {children}
    </div>
  );
});
