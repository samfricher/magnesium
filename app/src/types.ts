
export type Paper = { name: string; path: string; minutes: number | null; sat: boolean };

export type Home = {
  folder: string;
  name: string;
  state: "ready" | "not_set_up" | "unreadable";
  message: string | null;
  checks_due: number | null;
  next_up: { name: string; day: string | null; block: string | null } | null;
  papers: Paper[];
};

export type Signals = {
  answer?: boolean;
  line?: boolean;
  source?: "closed" | "open" | "peeked" | null;
  dispute?: string | null;
};

export type Turn = {
  ms: number;
  learner: string;
  tutor: string;
  interrupted: boolean;
  signals?: Signals | null;
  task?: string | null;
  posed?: boolean;
  noted?: boolean;
  mark_ids?: string[] | null;
  closing?: string[] | null;
};

export type LessonPage = {
  from: number;
  turns: Turn[];
  before_ms?: number;
  open_task?: string;
  last_noted?: { task: string | null; check?: boolean };
};

export type LessonInfo = {
  session: string;
  title: string | null;
  opened_ms: number;
};

export type Workspace = { folder: string; name: string; opened_ms: number | null; latest: LessonInfo | null };

export type MenuSpec = {
  workspaces: { id: string; title: string }[];
  tabs: { id: string; title: string }[];
  disabled: string[];
  titles: Record<string, string>;
};

export type MenuChoice = { command: string; arg: string | null };

export type ModelOption = { value: string; resolved?: string; name: string; description: string; efforts?: string[]; current: boolean };

type Pick = { model: string; name?: string; effort?: string };

export type ModelChoice = { provider: Provider | null; catalogs: Partial<Record<Provider, {models: ModelOption[]; failed: boolean}>>; pick: Pick | null; not_offered: boolean; waiting?: string[]; on?: On | null };

type On = { model: string; effort?: string | null; live: boolean };

export type ModelAt = { folder: string; session: string | null; live: boolean };

export type PlanItem = {
  id: string;
  title: string;
  status: "todo" | "done";
  solutions_given: number;
};

export type Plan = {
  title: string | null;
  exam_date: string | null;
  items: PlanItem[];
  text: string | null;
};

type Choice = { label: string; description: string | null };

export type Question = { question: string; header: string | null; options: Choice[]; several: boolean };

export type Decision = "allow_once" | "allow_always" | "refuse";

export type Answer = { question: string; chosen: string[] };

export type NoticeKind = "usage_limit" | "sign_in" | "retry" | "turn" | "other" | "record_unopened" | "record_unopened_at_effort" | "model_unavailable";

export type AgentEvent =
  | { type: "ready"; session_id: string; problems: string[]; plugin_missing: boolean; model?: string | null }
  | { type: "turn_started" }
  | { type: "text_delta"; text: string }
  | { type: "text_done"; text: string }
  | { type: "text_dropped" }
  | { type: "working"; doing: string | null }
  | { type: "permission"; id: string; title: string; detail: string; exact?: string | null; always?: string | null }
  | { type: "question"; id: string; questions: Question[] }
  | { type: "withdrawn"; id: string }
  | { type: "turn_ended"; ok: boolean; interrupted: boolean; error: string | null }
  | { type: "notice"; kind: NoticeKind; text: string }
  | { type: "exited"; detail: string }
  | { type: "plan_changed" }
  | { type: "marked"; mark: Mark; quiet?: boolean }
  | { type: "unmarked"; id: string }
  | { type: "open_task"; task: string | null; posed: boolean; check?: boolean }
  | { type: "closing"; lines: string[] }
  | { type: "settled" };


export type Mark = {
  id: string;
  at: string;
  label: string;
  mark: "right" | "partly" | "wrong";
  help: "none" | "hint" | "step" | "solution";
  cold: boolean;
  paper: string | null;
  pass?: number | null;
  next_day?: string | null;
  needed?: number | null;
  settled?: boolean;
  new_setting?: boolean;
  error?: "slip" | "gap" | null;
  receipt?: string | null;
  corrected?: boolean;
};

export type Added = { said: string[]; problems: string[]; to_search: string[] };
export type Materials = { names: string[]; files: number; keys: number };

export type Source = {
  kind: "pdf" | "text" | "image";
  text: string | null;
  truncated: boolean;
  image: string | null;
};

export const PROVIDERS = ["chatgpt", "claude"] as const;
export type Provider = (typeof PROVIDERS)[number];
export type Payment = "plan" | "api_key";

export type Account = {
  installed: boolean;
  signed_in: boolean;
  problem: string | null;
};

type RuntimeSetup = { state: "ready"; version: string } | { state: "missing" } | { state: "failed" };

export type Permissions = "auto" | "ask";

export type Setup = { runtime: RuntimeSetup; accounts: Partial<Record<Provider, Account>>; payment: Payment; permissions: Permissions };

export type About = { version: string; commit: string | null };


export type MapEvidence = {
  answers: number;
  passes: number;
  steps?: number;
  practised?: number;
  helped?: number;
  missed?: number;
  shown: number;
  tests?: { test: string; mark: string; day: string | null }[];
  last_day?: string | null;
  last_shown_day?: string | null;
  choice?: string | null;
  note?: string | null;
  noticed?: NoticedLine[] | null;
  due: boolean;
};

export type NoticedLine = {
  line?: number;
  turn?: number;
  item?: string;
  saw: "gap" | "used" | "explained";
  words: string;
  day: string;
  in_an_answer?: boolean;
  after?: "right" | "broke" | "again" | "nothing";
  credit?: "pass" | "once" | "soon" | "helped" | "open" | "unsaid" | "guess" | "supplied" | null;
  event: string | null;
};

export type NoticedBeside = { id: string; title: string | null; noticed: NoticedLine[] };

export type StandingWish = { id: string; words: string; every_course: boolean; no_checks: boolean; at_ms: number };

export type StandingChange = { add?: string; end?: string; move?: string; every_course?: boolean; no_checks?: boolean };

export type LoggedMessage = { speaker: string; text: string };

export type MapItem = {
  id: string;
  title: string;
  kind: string;
  parent: string | null;
  file: string | null;
  anchor_start: number | null;
  anchor_end: number | null;
  leaf: boolean;
  evidence: MapEvidence;
  uses: string[];
  used_by: string[];
};

export type NotTriedItem = {
  item: string;
  title: string;
  idea: string | null;
  section: { id: string; title: string } | null;
  file: string | null;
  page: number | null;
  coming_up: { n: number; title: string } | null;
  solution_given: boolean;
};

export type NotTried = { count: number; planned: boolean; items: NotTriedItem[] };

export type NoMap = { map: "none"; noticed_beside?: NoticedBeside[] | null };

export type CourseMap = {
  map?: undefined;
  target: string;
  label: string | null;
  items: MapItem[];
  cuts: { ref: string; title: string | null; reason: string | null; agreed: boolean }[];
  files: { file?: string }[];
  beside_scope?: { count: number; files: string[] };
  targets: { target: string; label: string | null }[];
  sureness?: Sureness[];
  carrying?: Carrying[];
  not_tried?: NotTried | null;
  noticed_beside?: NoticedBeside[] | null;
  errors?: Errors | null;
};

export type Errors = { slips: number; gaps: number; unsaid: number; latest_slips: { item: string; title: string | null; note: string | null; day: string }[] };

export type Carrying = { task: string; title: string; carries: { item: string; title: string }[] };
export type Sureness = { said: "sure" | "unsure" | "guess"; parts: number; right: number; asked_later: number; held: number };
