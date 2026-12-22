export type Exam = {
  target: string;
  title: string;
  date: string | null;
  day: string | null;
  days_left: number | null;
};

export type Last = { days_ago: number | null; goal: string; stopped_at: string | null; next_action: string | null };

export type Paper = { target: string; name: string; path: string; minutes: number | null; sat: boolean };

export type PaperSitting = {
  target: string;
  name: string;
  path: string | null;
  minutes: number;
  started_ms: number;
};

export type HomeState = "ready" | "empty" | "not_set_up" | "no_runtime" | "needs_upgrade" | "unreadable";

export type Home = {
  folder: string;
  name: string;
  state: HomeState;
  message: string | null;
  exam: Exam | null;
  last: Last | null;
  checks_due: number | null;
  checks_alone?: number | null;
  unchecked?: { never_passed: number; fit: number; cannot: string[] } | null;
  opening: { checks: number } | null;
  next_up?: { name: string; why: string; day: string | null; block: string | null } | null;
  pace_minutes?: number | null;
  first_check?: string | null;
  first_check_id?: string | null;
  posed_check?: string | null;
  can_count_today?: number | null;
  papers: Paper[];
  can_resume: boolean;
  sitting: PaperSitting | null;
  block_minutes: number;
};

export type Card = {
  folder: string;
  name: string;
  state: HomeState;
  exam: Exam | null;
  goal: string | null;
  days_ago: number | null;
  due: number;
  sitting: PaperSitting | null;
};

export type Activity = { today: string; days: string[]; run: number; studied_today: boolean };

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
  first_ms: number;
  last_ms: number;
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

export type Where = { folder?: string; session?: string | null; title?: string | null };

export type Engine = "plugin" | "direct";

export type EngineChoice = { chosen: Engine; conversation: Engine | null };

export type ModelOption = { value: string; resolved?: string; name: string; description: string; efforts?: string[]; current: boolean };

export type Pick = { model: string; name?: string; effort?: string };

export type ModelChoice = { models: ModelOption[]; failed: boolean; pick: Pick | null; not_offered: boolean; waiting?: string[]; on?: On | null };

export type On = { model: string; effort?: string | null; live: boolean };

export type ModelAt = { folder: string; session: string | null; live: boolean };

export type Opened = { resumed: boolean; turns: Turn[]; engine: Engine };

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
  changed_ms: number | null;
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
  paid_with: Payment | null;
  detail: string | null;
  problem: string | null;
  install_page: string | null;
};

export type Program = { shown_path: string; version: string };

export type RuntimeState = "ready" | "missing" | "different" | "kept" | "too_old" | "failed";

export type RuntimeSetup = {
  state: RuntimeState;
  installed: Program | null;
  bundled: Program | null;
  installed_now: boolean;
  message: string | null;
};

export type Permissions = "auto" | "ask";

export type Setup = { runtime: RuntimeSetup; account: Account; payment: Payment; permissions: Permissions };

export type About = { version: string; commit: string | null };

export interface Core {
  initialFolder(): Promise<string | null>;
  recent(): Promise<string[]>;
  library(): Promise<Card[]>;
  workspaces(): Promise<Workspace[]>;
  forgetFolder(path: string): Promise<void>;
  findFolders(): Promise<number>;
  activity(): Promise<Activity>;
  pickFolder(): Promise<string | null>;
  pickFiles(): Promise<string[]>;
  pickMaterial(): Promise<string[]>;
  pickNewFolder(): Promise<string | null>;
  openFolder(path: string): Promise<Home>;
  visitFolder(path: string): Promise<Home>;
  newFolder(path: string): Promise<Home>;
  home(folder?: string): Promise<Home>;
  setUp(folder?: string): Promise<Home>;
  upgradeFolder(folder?: string): Promise<Home>;
  setup(): Promise<Setup>;
  replaceRuntime(): Promise<RuntimeSetup>;
  keepRuntime(): Promise<RuntimeSetup>;
  account(): Promise<Account>;
  setPayment(payment: Payment): Promise<Account>;
  setPermissions(permissions: Permissions): Promise<void>;
  engine(): Promise<EngineChoice>;
  setEngine(engine: Engine): Promise<EngineChoice>;
  models(): Promise<ModelChoice>;
  askModels(): Promise<ModelChoice>;
  setPick(model: string, effort: string | null): Promise<ModelChoice>;
  sessionModels(at: ModelAt): Promise<ModelChoice>;
  setSessionModel(at: ModelAt, model: string, effort: string | null): Promise<ModelChoice>;
  signIn(): Promise<void>;
  about(): Promise<About>;
  showWindow(): Promise<void>;
  firstFrame(): Promise<void>;
  closeWindow(): Promise<void>;
  visualMemory(): Promise<number | null>;
  turns(): Promise<Turn[]>;
  lessons(folder: string): Promise<LessonInfo[]>;
  lessonPage(folder: string, session: string, before: number | null, limit: number): Promise<LessonPage>;
  touchSession(folder: string, session: string): Promise<void>;
  renameSession(folder: string, session: string, title: string): Promise<void>;
  shareFile(path: string, folder: string, at: { x: number; y: number; width: number; height: number }): Promise<void>;
  openSession(resume: boolean, where?: Where): Promise<Opened>;
  send(text: string, signals?: Signals): Promise<void>;
  sendNewLesson(goal: string): Promise<void>;
  sendShown(shown: string, sent: string): Promise<void>;
  interrupt(): Promise<void>;
  decide(id: string, decision: Decision): Promise<void>;
  answer(id: string, answers: Answer[]): Promise<void>;
  stop(stoppedAt: string | null): Promise<void>;
  plan(folder?: string): Promise<Plan>;
  setBlockMinutes(minutes: number): Promise<void>;
  attach(path: string, group: string, folder?: string): Promise<string>;
  attachBytes(name: string, bytes: Uint8Array, group: string, folder?: string): Promise<string>;
  cameraDevices(): Promise<CameraDevice[]>;
  takePhoto(at: { x: number; y: number }, group: "working" | "attached", folder?: string | null, pick?: CameraPick, tab?: string | null): Promise<string[]>;
  onPhotos(handler: (arrived: PhotosArrived) => void): Promise<() => void>;
  addMaterial(paths: string[], folder?: string): Promise<Added>;
  addPastedText(text: string, folder?: string): Promise<Added>;
  materialList(folder?: string): Promise<Materials>;
  marks(folder?: string): Promise<Mark[] | null>;
  strike(folder: string, session: string | null, answer: string, struck: boolean): Promise<Struck>;
  courseMap(folder?: string, target?: string | null): Promise<CourseMap | null>;
  strikeLine(folder: string, asked: LineStruck): Promise<void>;
  standing(folder: string, change?: StandingChange): Promise<StandingWish[]>;
  loggedMessage(folder: string, event: string): Promise<LoggedMessage>;
  answersOnly(folder?: string): Promise<boolean>;
  onDrop(handler: (paths: string[]) => void, hover: (over: boolean) => void): Promise<() => void>;
  source(path: string, folder?: string): Promise<Source>;
  sourcePdf(path: string, folder?: string): Promise<ArrayBuffer>;
  openFile(path: string, folder?: string): Promise<void>;
  openUrl(url: string): Promise<void>;
  image(path: string, folder?: string): Promise<string>;
  paperStart(paper: Paper, minutes: number, folder?: string): Promise<PaperSitting>;
  paperEnd(files: string[], folder?: string): Promise<Words | null>;
  windowState(): Promise<unknown>;
  setWindowState(value: unknown): Promise<void>;
  setMenu(spec: MenuSpec): Promise<void>;
  onMenu(handler: (choice: MenuChoice) => void): Promise<() => void>;
  onEvent(handler: (event: AgentEvent) => void): Promise<() => void>;
  selftest(): Promise<boolean>;
  selftestReport(report: unknown): Promise<void>;
  glassState(): Promise<GlassState>;
  setGlass(material: GlassMaterial | null, dark: boolean | null): Promise<void>;
}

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
  first_day?: string | null;
  last_day?: string | null;
  last_shown_day?: string | null;
  choice?: string | null;
  note?: string | null;
  noticed?: NoticedLine[] | null;
  due: boolean;
  earlier?: MapEarlier | null;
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

export type MapEarlier = { answers: number; right_unaided_cold: number; last_day: string; last_mark: string; by_model: number; worked_on_earlier: boolean };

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
  asked_by_plan: boolean;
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
  earlier?: Earlier | null;
};

export type SlipRow = { item: string; title: string | null; note: string | null; day: string };

export type Errors = { slips: number; gaps: number; unsaid: number; latest_slips: SlipRow[] };

export type EarlierRow = { question: string; label: string; mark: string; at: string; paper: string | null; paper_question: string | null };

export type Earlier = { total: number; placed: number; by_model?: number; by_name?: number; unsorted: EarlierRow[] };

export type SureLater = { asked: number; held: number };
export type Carrying = { task: string; title: string; carries: { item: string; title: string }[] };
export type Sureness = { said: "sure" | "unsure" | "guess"; parts: number; right: number; asked_later: number; held: number };
