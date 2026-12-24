import type { AgentEvent, Mark, Plan, PlanItem } from "./types";

type Emit = (event: AgentEvent) => void;

const EXAM = "2026-11-17";
const MOVED = "2026-11-24";

function firstItems(): PlanItem[] {
  return [
    { id: "diagnostic-paper", title: "Diagnostic paper", status: "done" },
    { id: "repair-reading-v-max-and-k-m", title: "Repair: reading $V_{max}$ and $K_m$", status: "todo" },
    { id: "paper-b", title: "Paper B", status: "todo" },
    { id: "cold-redos-of-the-gap-log", title: "Cold redos of the gap log", status: "todo" },
    { id: "paper-c", title: "Paper C", status: "todo" },
  ];
}

function planText(date: string, items: PlanItem[]): string {
  const rows = items.map((item, at) => `| ${at + 1} | ${item.title} | ${item.status} |`).join("\n");
  return [
    "# Midterm 1: study plan",
    "",
    "## 1. Facts",
    "",
    "| Item | Value |",
    "|---|---|",
    "| Target | Midterm 1 |",
    `| When | ${date} 10:00 to 11:30 |`,
    "| Coverage | Weeks 1 to 5 |",
    "",
    "## 6. Blocks",
    "",
    "| # | Block | Status |",
    "|---|---|---|",
    rows,
    "",
  ].join("\n");
}

let examDate = EXAM;
let items = firstItems();

export function demoPlan(): Plan {
  return {
    title: "Midterm 1",
    exam_date: examDate,
    goal: "PS3 Q3 · reading $V_{max}$ and $K_m$ from a Lineweaver–Burk plot",
    items: items.map((item) => ({ ...item })),
    text: planText(examDate, items),
  };
}

export function demoResetPlan(): void {
  examDate = EXAM;
  items = firstItems();
}

export function demoChangePlan(): void {
  examDate = examDate === EXAM ? MOVED : EXAM;
  const next = items.findIndex((item) => item.status !== "done");
  if (next >= 0 && next + 2 < items.length) {
    const swapped = [...items];
    [swapped[next + 1], swapped[next + 2]] = [swapped[next + 2], swapped[next + 1]];
    items = swapped;
  }
}

const asksForPlanChange = (lower: string) => lower.includes("change the plan") || lower.includes("change my plan");
const isOffPlan = (lower: string) => lower.includes("by the way");
const isReturn = (lower: string) => lower.includes("back to");

export function demoMayMark(text: string): boolean {
  const lower = text.toLowerCase();
  return !(asksForPlanChange(lower) || isOffPlan(lower) || isReturn(lower));
}

export function demoBaseReply(text: string): string | null {
  const lower = text.toLowerCase();
  if (asksForPlanChange(lower)) {
    return (
      "Done. Midterm 1 is now on Tue 24 Nov, and Paper B moves after the cold redos so the redos come first.\n\n" +
      "Nothing is lost by the days off: the plan starts from where you are. Your open task is still here when you want it."
    );
  }
  if (isOffPlan(lower)) {
    return (
      "Good question, and it is not on this plan, so nothing here is marked. " +
      "A Hanes–Woolf plot puts $[S]/v$ against $[S]$; its slope is $1/V_{max}$ and its x-intercept is $-K_m$. " +
      "It spreads the points more evenly than Lineweaver–Burk, which is why some courses prefer it.\n\n" +
      "Say when you want to go back to the task."
    );
  }
  if (isReturn(lower)) {
    return "Back to it. You were on step 3.\n\n**Task.** The line meets the y-axis at $0.25$ s/µM. What is $V_{max}$, with its units?";
  }
  return null;
}

export function demoAfterTurn(text: string, emit: Emit): void {
  if (!asksForPlanChange(text.toLowerCase())) return;
  demoChangePlan();
  emit({ type: "plan_changed" });
}

export function demoMarked(mark: Mark, emit: Emit): void {
  emit({ type: "marked", mark: { ...mark } });
}
