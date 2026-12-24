export type { Core } from "./bridge";

export type Paper = { target: string; name: string; path: string; minutes: number | null; sat: boolean };

export type PaperSitting = {
  target: string;
  name: string;
  path: string | null;
  minutes: number;
  started_ms: number;
};

export type Home = {
  folder: string;
  name: string;
  state: "ready" | "empty" | "not_set_up" | "no_runtime" | "unreadable";
  message: string | null;
  last: { goal: string; stopped_at: string | null } | null;
  checks_due: number | null;
  checks_alone: number | null;
  posed_check?: string | null;
  next_up: { name: string; day: string | null; block: string | null } | null;
  papers: Paper[];
  sitting: PaperSitting | null;
  block_minutes: number;
};

export type Signals = {
  answer?: boolean;
  line?: boolean;
  help?: boolean;
  confidence?: "sure" | "unsure" | "guess" | null;
  source?: "closed" | "open" | "peeked" | null;
  dispute?: string | null;
  expr?: string | null;
  picture?: string | null;
};

export type Turn = {
  session: string;
  ms: number;
  learner: string;
  tutor: string;
  interrupted: boolean;
  signals?: Signals | null;
  task?: string | null;
  posed?: boolean;
  noted?: boolean;
  check?: boolean;
  mark_ids?: string[] | null;
  closing?: string[] | null;
  step?: StepBegun | null;
};

export type StepBegun = { n: number; of: number; name: string };

export type LessonPage = {
  total: number;
  from: number;
  turns: Turn[];
  before_ms?: number;
  open_task?: string;
  last_noted?: { task: string | null; check?: boolean };
};

export type LessonInfo = {
  session: string;
  turns: number;
  opening: string;
  current: boolean;
  title: string | null;
  opened_ms: number;
  goal?: string | null;
};

export type Workspace = { folder: string; name: string; opened_ms: number | null; latest: LessonInfo | null };

export type MenuSpec = {
  keys: Record<string, string>;
  workspaces: { id: string; title: string }[];
  tabs: { id: string; title: string }[];
  disabled: string[];
  titles: Record<string, string>;
};

export type MenuChoice = { command: string; arg: string | null };

export type ModelOption = { value: string; resolved?: string; name: string; description: string; efforts?: string[]; current: boolean };

export type Pick = { model: string; name?: string; effort?: string };

export type ModelChoice = { models: ModelOption[]; failed: boolean; pick: Pick | null; not_offered: boolean; waiting?: string[]; on?: On | null };

export type On = { model: string; effort?: string | null; live: boolean };

export type ModelAt = { folder: string; session: string | null; live: boolean };

export type Opened = { resumed: boolean; turns: Turn[] };

export type Step = { step: string; status: "todo" | "doing" | "done" | string };

export type PlanItem = {
  id: string;
  title: string;
  status: "todo" | "doing" | "done";
  day: string | null;
  note: string | null;
};

export type Plan = {
  target: string | null;
  title: string | null;
  exam_date: string | null;
  goal: string | null;
  steps: Step[];
  items: PlanItem[];
  text: string | null;
  path: string | null;
};

export type PlanPart = "exam_date" | "items" | "goal" | "steps" | "text";

export type Choice = { label: string; description: string | null };

export type Question = { question: string; header: string | null; options: Choice[]; multi: boolean };

export type Decision = "allow_once" | "allow_always" | "refuse";

export type Answer = { question: string; chosen: string[] };

export type NoticeKind = "usage_limit" | "sign_in" | "retry" | "turn" | "other" | "record_unopened" | "record_unopened_at_effort" | "model_unavailable";

export type AgentEvent =
  | { type: "ready"; session_id: string; problems: string[]; plugin_missing: boolean; model?: string | null }
  | { type: "turn_started" }
  | { type: "text_delta"; text: string }
  | { type: "text_done"; text: string }
  | { type: "working"; doing: string | null }
  | { type: "permission"; id: string; title: string; detail: string; exact?: string | null; can_always: boolean; always?: string | null }
  | { type: "question"; id: string; questions: Question[] }
  | { type: "withdrawn"; id: string }
  | { type: "turn_ended"; ok: boolean; interrupted: boolean; error: string | null }
  | { type: "notice"; kind: NoticeKind; text: string }
  | { type: "exited"; expected: boolean; detail: string | null }
  | { type: "plan_changed"; what: PlanPart[] }
  | { type: "marked"; mark: Mark; quiet?: boolean }
  | { type: "open_task"; task: string | null; posed: boolean; fallback?: boolean; check?: boolean }
  | { type: "answers_only"; on: boolean }
  | { type: "closing"; lines: string[] }
  | ({ type: "step_begun" } & StepBegun)
  | { type: "settled" };

export type Words = { shown: string; sent: string };

export type Added = { saved: string[]; keys: number; lines: string[] };

export type Struck = { session: string | null; marks: Mark[] | null; task: { task: string | null; check?: boolean } | null };

export type Mark = {
  struck?: boolean;
  id: string;
  at: string;
  label: string;
  mark: "right" | "partly" | "wrong" | "declined" | string;
  help: "none" | "hint" | "step" | "solution" | string;
  cold: boolean;
  paper: string | null;
  pass?: number | null;
  next_day?: string | null;
  needed?: number | null;
  settled?: boolean;
  new_setting?: boolean;
  error?: "slip" | "gap" | string | null;
  source?: "closed" | "open" | "peeked" | string | null;
  receipt?: string | null;
  record?: boolean;
  corrected?: boolean;
};

export type Materials = { names: string[]; files: number; keys: number };

export type Source = {
  name: string;
  kind: "pdf" | "text" | "image";
  text: string | null;
  truncated: boolean;
  image: string | null;
};

export type Payment = "plan" | "api_key";

export type Account = {
  name: string;
  installed: boolean;
  signed_in: boolean;
  detail: string | null;
  problem: string | null;
  install_page: string | null;
};

export type RuntimeSetup = {
  state: "ready" | "missing" | "failed";
  version: string | null;
  message: string | null;
};

export type Permissions = "auto" | "ask";

export type Setup = { runtime: RuntimeSetup; account: Account; payment: Payment; permissions: Permissions };

export type About = { version: string; commit: string | null };

export type CameraDevice = { device: string; actions: string[] };
export type CameraPick = { device: string; action: string };
export type PhotosArrived = { paths: string[]; folder: string | null; group: string; tab: string | null; error: string | null };

export type GlassState = { can: boolean; liquid: boolean; reduce: boolean };
export type GlassMaterial = "frosted" | "liquid";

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
  struck: boolean;
};

export type NoticedBeside = { id: string; title: string | null; noticed: NoticedLine[] };

export type LineStruck = { line?: number; turn?: number; item?: string; struck: boolean };

export type StandingWish = { id: string; words: string; every_course: boolean; at_ms: number };

export type StandingChange = { add?: string; end?: string; move?: string; every_course?: boolean };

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

export type MapTarget = { target: string; label: string | null; at: string | null; days_left: number | null };

export type MapFile = { file?: string; group?: string; title?: string; items: number; never_asked: number; no_blank_page_pass: number; due: number; read_by_eye?: boolean };

export type NotTriedItem = {
  item: string;
  title: string;
  kind: string;
  idea: string | null;
  section: { id: string; title: string } | null;
  file: string | null;
  page: number | null;
  coming_up: { n: number; title: string } | null;
};

export type NotTried = { count: number; planned: boolean; items: NotTriedItem[] };

export type CourseMap = {
  map?: "none";
  target: string;
  label: string | null;
  at: string | null;
  days_left: number | null;
  items: MapItem[];
  cuts: { ref: string; title: string | null; reason: string | null; agreed: boolean }[];
  files: MapFile[];
  beside_scope?: { count: number; files: string[] };
  targets: MapTarget[];
  sureness?: Sureness[];
  sure_later?: SureLater | null;
  carrying?: Carrying[];
  not_tried?: NotTried | null;
  noticed_beside?: NoticedBeside[] | null;
  errors?: Errors | null;
};

export type SlipRow = { item: string; title: string | null; note: string | null; day: string };

export type Errors = { slips: number; gaps: number; unsaid: number; latest_slips: SlipRow[] };

export type SureLater = { asked: number; held: number };
export type Carrying = { task: string; title: string; carries: { item: string; title: string }[] };
export type Sureness = { said: "sure" | "unsure" | "guess"; parts: number; right: number; asked_later: number; held: number };
