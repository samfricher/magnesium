use std::collections::VecDeque;
use std::env;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use chrono::Local;
use serde_json::{Value, json};

use crate::agent::{
    Account, AgentError, AgentEvent, AgentResult, Answer, Conversation, Decision, EventSink,
    Harness, Intent, NoticeKind, Payment, StartOptions,
};
use crate::claude::{self, ClaudeCode};
use crate::helpers::{self, Helpers};
use crate::host_client::{self, HostClient};
use crate::paths;

pub const PROMPT_ENV: &str = "MAGNESIUM_TUTOR_PROMPT";
pub const FENCE: &str = "```turn";
const STAGE: &str = "window_engine";

pub const REFUSED_TOOLS: [&str; 3] = [
    "mcp__magnesium__turn",
    "mcp__magnesium__learning_step",
    "mcp__magnesium__memory",
];
const LOOKUP_TOOLS: [&str; 6] = [
    "mcp__magnesium__search_sources",
    "mcp__magnesium__sources",
    "mcp__magnesium__course_map",
    "mcp__magnesium__record",
    "mcp__magnesium__context",
    "mcp__magnesium__compute",
];

pub fn study_root(folder: &Path) -> PathBuf {
    folder
        .ancestors()
        .find(|dir| dir.join(".magnesium").is_dir())
        .unwrap_or(folder)
        .to_path_buf()
}

#[derive(Clone, Copy, Debug)]
pub struct Named<'a> {
    pub session: &'a str,
    pub resume: bool,
    pub lesson: Option<&'a str>,
}

pub fn direct_args(
    folder: &Path,
    root: &Path,
    runtime: &Path,
    version: &str,
    prompt: &str,
    named: Named<'_>,
) -> Vec<String> {
    let mut env = json!({
        crate::runtime::SESSION_ON_ENV: crate::runtime::SESSION_ON,
        claude::SURFACE_ENV: claude::SURFACE,
    });
    if let Some(lesson) = named.lesson {
        env[claude::LESSON_ENV] = json!(lesson);
    }
    let server = json!({"mcpServers": {"magnesium": {
        "command": runtime,
        "args": ["_internal", "mcp-server", "--plugin-version", version,
                 "--adapter-protocol-version", "2", "--host-kind", "claude"],
        "env": env,
    }}});
    let mut args: Vec<String> = [
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--include-partial-messages",
        "--system-prompt",
        prompt,
        "--setting-sources",
        "",
        "--settings",
        r#"{"disableAllHooks":true}"#,
        "--disable-slash-commands",
        "--tools",
        "Read,Edit,Write",
        "--strict-mcp-config",
        "--mcp-config",
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    args.push(server.to_string());
    args.push("--disallowedTools".into());
    args.push(
        REFUSED_TOOLS
            .iter()
            .map(|tool| (*tool).to_owned())
            .chain(
                ["Edit", "Write"]
                    .iter()
                    .map(|tool| format!("{tool}(/{}/.magnesium/**)", root.display())),
            )
            .collect::<Vec<_>>()
            .join(","),
    );
    args.push("--allowedTools".into());
    args.push(
        std::iter::once(format!("Read(/{}/**)", root.display()))
            .chain(papers_rules(root))
            .chain(LOOKUP_TOOLS.iter().map(|tool| (*tool).to_owned()))
            .collect::<Vec<_>>()
            .join(","),
    );
    args.push("--permission-prompts".into());
    args.push("none".into());
    if root != folder {
        args.push("--add-dir".into());
        args.push(root.display().to_string());
    }
    args.push(if named.resume {
        format!("--resume={}", named.session)
    } else {
        format!("--session-id={}", named.session)
    });
    args
}

pub fn plan_rules(root: &Path) -> Vec<String> {
    ["Edit", "Write"]
        .iter()
        .map(|tool| format!("{tool}(/{}/Study/*/plan.md)", root.display()))
        .collect()
}

pub fn papers_rules(root: &Path) -> Vec<String> {
    ["Edit", "Write"]
        .iter()
        .map(|tool| format!("{tool}(/{}/Study/*/papers/**)", root.display()))
        .collect()
}

pub const ISOLATION: [(&str, &str); 3] = [
    ("CLAUDE_CODE_DISABLE_CLAUDE_MDS", "1"),
    ("CLAUDE_CODE_DISABLE_AUTO_MEMORY", "1"),
    (claude::CONNECTORS_ENV, "false"),
];

pub(crate) fn new_session_id() -> String {
    let mut bytes = [0u8; 16];
    let random = std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut bytes));
    if random.is_err() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        bytes = (nanos ^ (u128::from(std::process::id()) << 64)).to_le_bytes();
    }
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

pub(crate) fn runtime_version(program: &Path) -> Option<String> {
    let mut command = paths::light_command(program);
    command.arg("--version");
    let out = paths::run(command, Duration::from_secs(5)).ok()?;
    out.split_whitespace().last().map(str::to_owned)
}

pub(crate) fn instructions(host: &HostClient, stage: &str) -> Result<String, String> {
    let loaded = host.call(
        "context",
        json!({"action": "instructions", "host": "claude", "stage": stage}),
    )?;
    loaded["text"]
        .as_str()
        .filter(|text| !text.trim().is_empty())
        .map(str::to_owned)
        .ok_or_else(|| "they came back empty".to_owned())
}

fn system_prompt(host: &HostClient) -> AgentResult<String> {
    if let Some(text) = env::var_os(PROMPT_ENV)
        .filter(|path| !path.is_empty())
        .and_then(|path| std::fs::read_to_string(path).ok())
        .filter(|text| !text.trim().is_empty())
    {
        return Ok(text);
    }
    instructions(host, STAGE).map_err(|why| {
        AgentError(format!(
            "Magnesium could not give the tutor its instructions: {why}. In a terminal, run: magnesium info"
        ))
    })
}

pub struct DirectTutor {
    claude: ClaudeCode,
    runtime: Option<PathBuf>,
    save_budget: Duration,
}

impl Default for DirectTutor {
    fn default() -> Self {
        Self::new()
    }
}

impl DirectTutor {
    pub fn new() -> Self {
        Self {
            claude: ClaudeCode::new(),
            runtime: None,
            save_budget: SAVE_BUDGET,
        }
    }

    pub fn with_programs(claude: PathBuf, runtime: PathBuf) -> Self {
        Self {
            claude: ClaudeCode::with_program(claude),
            runtime: Some(runtime),
            save_budget: SAVE_BUDGET,
        }
    }

    pub fn saving_within(mut self, budget: Duration) -> Self {
        self.save_budget = budget;
        self
    }

    fn runtime(&self) -> AgentResult<PathBuf> {
        self.runtime
            .clone()
            .or_else(crate::runtime::program)
            .ok_or_else(|| AgentError("The magnesium program is not installed.".into()))
    }
}

impl Harness for DirectTutor {
    fn locate(&self) -> AgentResult<PathBuf> {
        self.claude.locate()
    }

    fn models(&self, payment: Payment) -> AgentResult<Option<Vec<crate::models::ModelOption>>> {
        self.claude.models(payment)
    }

    fn start(&self, options: StartOptions, sink: EventSink) -> AgentResult<Box<dyn Conversation>> {
        let program = self.locate()?;
        let runtime = self.runtime()?;
        let version = runtime_version(&runtime).ok_or_else(|| {
            AgentError(
                "The magnesium program did not say its version. In a terminal, run: magnesium info"
                    .into(),
            )
        })?;
        let folder = options.folder.clone();
        let root = study_root(&folder);
        let resumed = options
            .resume
            .clone()
            .filter(|id| claude::is_session_id(id));
        let session = resumed.clone().unwrap_or_else(new_session_id);
        let version = version.split('+').next().unwrap_or_default().to_owned();
        let host = HostClient::new(
            runtime.clone(),
            folder.clone(),
            session.clone(),
            version.clone(),
        )
        .within(options.lesson.clone());
        let prompt = system_prompt(&host)?;
        let mut command = paths::command(&program);
        claude::apply_payment(&mut command, options.payment);
        let mut pick = Vec::new();
        claude::push_pick(
            &mut pick,
            options.model.as_deref(),
            options.effort.as_deref(),
        );
        command
            .current_dir(&folder)
            .env("PWD", &folder)
            .env_remove("CLAUDE_CODE_SESSION_ID")
            .env_remove(claude::LESSON_ENV)
            .env(crate::runtime::SESSION_ON_ENV, crate::runtime::SESSION_ON)
            .envs(ISOLATION)
            .args(pick)
            .args(direct_args(
                &folder,
                &root,
                &runtime,
                &version,
                &prompt,
                Named {
                    session: &session,
                    resume: resumed.is_some(),
                    lesson: options.lesson.as_deref(),
                },
            ))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command
            .spawn()
            .map_err(|e| AgentError(format!("The window could not start Claude Code: {e}.")))?;
        let stdin = child.stdin.take();
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| AgentError("Claude Code gave no output pipe.".into()))?;
        let stderr = child.stderr.take();
        let (events_in, events) = channel();
        let trace_file = env::var_os(claude::TRACE_ENV)
            .filter(|path| !path.is_empty())
            .and_then(|path| {
                std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(path)
                    .ok()
            })
            .map(Mutex::new)
            .map(Arc::new);
        let started = Instant::now();
        let helpers = Helpers {
            claude: program.clone(),
            runtime: runtime.clone(),
            version: version.clone(),
            folder: folder.clone(),
            root: root.clone(),
            payment: options.payment,
            pick: helpers::picked(options.model.clone(), options.effort.clone()),
            planning: Arc::default(),
            trace: {
                let file = trace_file.clone();
                Arc::new(move |text: &str| {
                    if let Some(file) = &file {
                        let ms = started.elapsed().as_millis();
                        let _ = writeln!(lock(file), "# {ms} {text}");
                    }
                })
            },
        };
        let shared = Arc::new(Shared {
            sink,
            stdin: Mutex::new(stdin),
            child: Mutex::new(Some(child)),
            host,
            helpers,
            folder,
            session: session.clone(),
            resumed: resumed.is_some(),
            payment: options.payment,
            queue: Mutex::new(VecDeque::new()),
            wake: Condvar::new(),
            events: Mutex::new(events),
            phase: AtomicU8::new(IDLE),
            gate: Mutex::new(()),
            interrupting: AtomicBool::new(false),
            interrupt_sent: AtomicBool::new(false),
            turn_seq: AtomicU64::new(0),
            working: AtomicBool::new(false),
            closing: AtomicBool::new(false),
            ready_sent: AtomicBool::new(false),
            interrupts: AtomicU64::new(0),
            counter: AtomicU64::new(0),
            stderr_tail: Mutex::new(String::new()),
            told: Mutex::new(None),
            turn_no: AtomicU64::new(0),
            trace: trace_file,
            started,
            initialize: Mutex::new(None),
            models: Mutex::new(Vec::new()),
            asked: crate::models::Asked::default(),
            save_budget: self.save_budget,
        });
        if let Some(mut stderr) = stderr {
            let shared = Arc::clone(&shared);
            thread::spawn(move || {
                let mut buffer = [0u8; 2048];
                while let Ok(read) = stderr.read(&mut buffer) {
                    if read == 0 {
                        break;
                    }
                    let mut tail = lock(&shared.stderr_tail);
                    tail.push_str(&String::from_utf8_lossy(&buffer[..read]));
                    if tail.len() > 4000 {
                        let cut = (tail.len() - 2000..tail.len())
                            .find(|i| tail.is_char_boundary(*i))
                            .unwrap_or(0);
                        *tail = tail[cut..].to_owned();
                    }
                }
            });
        }
        {
            let shared = Arc::clone(&shared);
            thread::spawn(move || read_loop(&shared, stdout, &events_in));
        }
        {
            let shared = Arc::clone(&shared);
            thread::spawn(move || work_loop(&shared));
        }
        let id = shared.next_id();
        *lock(&shared.initialize) = Some(id.clone());
        let _ = shared.write(&json!({
            "type": "control_request",
            "request_id": id,
            "request": {"subtype": "initialize", "hooks": null},
        }));
        let source = if shared.resumed { "resume" } else { "startup" };
        if let Err(why) =
            shared
                .host
                .hook("session-start", "SessionStart", json!({"source": source}))
        {
            shared.note(&format!("session-start hook failed: {why}"));
        }
        Ok(Box::new(DirectConversation { shared }))
    }

    fn new_lesson(&self, goal: &str) -> String {
        format!("/magnesium:learn {}", goal.trim())
    }

    fn papers(&self, request: &str) -> String {
        format!("/magnesium:papers {}", request.trim())
    }

    fn account(&self, payment: Payment) -> Account {
        self.claude.account(payment)
    }

    fn sign_in(&self, payment: Payment) -> AgentResult<()> {
        self.claude.sign_in(payment)
    }
}

#[derive(Debug, Default)]
pub struct Cutter {
    text: String,
    shown: usize,
    cut: Option<usize>,
}

fn held_back(text: &str) -> usize {
    let bytes = text.as_bytes();
    (1..FENCE.len())
        .rev()
        .find(|k| *k <= bytes.len() && FENCE.as_bytes().starts_with(&bytes[bytes.len() - k..]))
        .unwrap_or(0)
}

fn trim_end(text: &str, floor: usize, end: usize) -> usize {
    let trimmed = text[..end].trim_end_matches([' ', '\n', '\t', '\r']).len();
    trimmed.max(floor).min(end.max(floor))
}

impl Cutter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, more: &str) -> String {
        self.text.push_str(more);
        if self.cut.is_some() {
            return String::new();
        }
        let mut from = self.shown.saturating_sub(FENCE.len());
        while !self.text.is_char_boundary(from) {
            from -= 1;
        }
        if let Some(at) = self.text[from..].find(FENCE).map(|at| from + at) {
            self.cut = Some(at);
            let end = trim_end(&self.text, self.shown, at);
            let fresh = self.text[self.shown..end].to_owned();
            self.shown = end.max(self.shown);
            return fresh;
        }
        let end = trim_end(
            &self.text,
            self.shown,
            self.text.len() - held_back(&self.text),
        );
        let fresh = self.text[self.shown..end].to_owned();
        self.shown = end.max(self.shown);
        fresh
    }

    pub fn reply(&self) -> String {
        let reply = match self.cut {
            Some(at) => &self.text[..at],
            None => &self.text[..self.text.len() - held_back(&self.text)],
        };
        reply.trim().to_owned()
    }

    pub fn block(&self) -> Option<&str> {
        let rest = &self.text[self.cut? + FENCE.len()..];
        Some(match rest.rfind("```") {
            Some(end) => rest[..end].trim(),
            None => rest.trim(),
        })
    }

    pub fn is_empty(&self) -> bool {
        self.text.trim().is_empty()
    }
}

pub fn request_of(block: Option<&str>) -> Result<Value, String> {
    let block = block
        .map(str::trim)
        .filter(|block| !block.is_empty())
        .ok_or("the reply has no turn block after it")?;
    let block = block
        .strip_prefix("```json")
        .or_else(|| block.strip_prefix("```"))
        .map(|rest| rest.trim_end().trim_end_matches("```").trim())
        .unwrap_or(block);
    match serde_json::from_str::<Value>(block) {
        Ok(value) if value.is_object() => Ok(value),
        Ok(_) => Err("the turn block is not one JSON object".into()),
        Err(e) => Err(format!("the turn block is not one JSON object: {e}")),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Capture<'a> {
    Hooked,
    Ticket(&'a str),
    Missed,
}

pub fn with_capture(mut request: Value, capture: Capture<'_>, words: &str) -> Value {
    if let Some(fields) = request.as_object_mut() {
        fields.remove("learner_text");
        fields.remove("ticket");
        match capture {
            Capture::Hooked => {}
            Capture::Ticket(ticket) => {
                fields.insert("ticket".into(), json!(ticket));
                fields.insert("learner_text".into(), json!(words));
            }
            Capture::Missed => {
                fields.insert("learner_text".into(), json!(words));
            }
        }
    }
    request
}

pub fn told_of(result: &Value, facts_given: bool) -> String {
    let mut result = result.clone();
    if let Some(fields) = result.as_object_mut() {
        fields.remove("guidance");
        if facts_given {
            fields.remove("state");
        }
    }
    result.to_string()
}

const IDLE: u8 = 0;
const PREPARING: u8 = 1;
const WRITING: u8 = 2;
const SAVING: u8 = 3;

enum Item {
    Words(String),
    Ended,
}

const NOT_KEPT: &str =
    "Your last message's record could not be kept, so it is not marked. The lesson goes on.";
const NOT_KNOWN: &str = "Your record did not answer in time, so your last message may not be marked. The lesson goes on.";
const FROM_PLANNER: &str = "This message is from the planning run, not from the learner, and nothing of it is recorded as theirs. Tell the learner in your reply what it means for them, and ask the questions it lists. Write no turn block after this reply.";

const SAVE_BUDGET: Duration = Duration::from_secs(20);
const RESUME_WAIT: Duration = Duration::from_secs(20);

struct Shared {
    sink: EventSink,
    stdin: Mutex<Option<ChildStdin>>,
    child: Mutex<Option<Child>>,
    host: HostClient,
    helpers: Helpers,
    folder: PathBuf,
    session: String,
    resumed: bool,
    payment: Payment,
    queue: Mutex<VecDeque<Item>>,
    wake: Condvar,
    events: Mutex<Receiver<Option<Value>>>,
    phase: AtomicU8,
    gate: Mutex<()>,
    interrupting: AtomicBool,
    interrupt_sent: AtomicBool,
    turn_seq: AtomicU64,
    working: AtomicBool,
    closing: AtomicBool,
    ready_sent: AtomicBool,
    interrupts: AtomicU64,
    counter: AtomicU64,
    stderr_tail: Mutex<String>,
    told: Mutex<Option<String>>,
    turn_no: AtomicU64,
    trace: Option<Arc<Mutex<std::fs::File>>>,
    started: Instant,
    initialize: Mutex<Option<String>>,
    models: Mutex<Vec<crate::models::ModelOption>>,
    asked: crate::models::Asked,
    save_budget: Duration,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|p| p.into_inner())
}

impl Shared {
    fn emit(&self, event: AgentEvent) {
        (self.sink)(event);
    }

    fn ready(&self, model: Option<String>) {
        if !self.ready_sent.swap(true, Ordering::SeqCst) {
            self.emit(AgentEvent::Ready {
                session_id: self.session.clone(),
                problems: Vec::new(),
                plugin_missing: false,
                model,
            });
        }
    }

    fn trace(&self, direction: &str, line: &str) {
        if let Some(file) = &self.trace {
            let ms = self.started.elapsed().as_millis();
            let _ = writeln!(lock(file), "{direction} {ms} {}", line.trim_end());
        }
    }

    fn note(&self, text: &str) {
        self.trace("#", text);
    }

    fn write(&self, value: &Value) -> AgentResult<()> {
        let mut guard = lock(&self.stdin);
        let stdin = guard
            .as_mut()
            .ok_or_else(|| AgentError("The tutor is not running.".into()))?;
        let mut line = value.to_string();
        self.trace(">", &line);
        line.push('\n');
        stdin
            .write_all(line.as_bytes())
            .and_then(|()| stdin.flush())
            .map_err(|e| AgentError(format!("The tutor stopped listening: {e}.")))
    }

    fn ask(&self, request: Value) -> Result<Value, String> {
        self.asked
            .ask(self.next_id(), request, |line| self.write(line))
    }

    fn send_user(&self, text: &str) -> AgentResult<()> {
        self.write(&json!({
            "type": "user",
            "message": {"role": "user", "content": text},
            "parent_tool_use_id": null,
            "session_id": "default",
        }))
    }

    fn next_id(&self) -> String {
        let n = self.counter.fetch_add(1, Ordering::Relaxed) + 1;
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.subsec_nanos())
            .unwrap_or(0);
        format!("req_{n}_{nanos:08x}")
    }

    fn signal(&self, name: &str) {
        if let Some(child) = lock(&self.child).as_ref() {
            let _ = std::process::Command::new("kill")
                .arg(format!("-{name}"))
                .arg(child.id().to_string())
                .status();
        }
    }

    fn busy(&self) -> bool {
        self.phase.load(Ordering::SeqCst) != IDLE || !lock(&self.queue).is_empty()
    }

    fn done(&self) {
        let _queue = lock(&self.queue);
        self.working.store(false, Ordering::SeqCst);
        self.wake.notify_all();
    }

    fn wait_idle(&self, limit: Duration) -> bool {
        let deadline = Instant::now() + limit;
        let mut queue = lock(&self.queue);
        loop {
            let waiting = queue.iter().any(|item| matches!(item, Item::Words(_)));
            if !self.working.load(Ordering::SeqCst) && !waiting {
                return true;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            queue = self
                .wake
                .wait_timeout(queue, left)
                .map(|(guard, _)| guard)
                .unwrap_or_else(|p| p.into_inner().0);
        }
    }

    fn push(&self, item: Item) {
        lock(&self.queue).push_back(item);
        self.wake.notify_all();
    }

    fn answered(&self) {
        let _queue = lock(&self.queue);
        *lock(&self.initialize) = None;
        self.wake.notify_all();
    }

    fn still_there(&self, limit: Duration) -> bool {
        let deadline = Instant::now() + limit;
        let mut queue = lock(&self.queue);
        loop {
            if queue.iter().any(|item| matches!(item, Item::Ended)) {
                return false;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() || lock(&self.initialize).is_none() {
                return true;
            }
            queue = self
                .wake
                .wait_timeout(queue, left)
                .map(|(guard, _)| guard)
                .unwrap_or_else(|p| p.into_inner().0);
        }
    }

    fn stopped(&self, interrupted: bool) {
        let expected = self.closing.load(Ordering::SeqCst);
        self.emit(AgentEvent::TurnEnded {
            ok: expected || interrupted,
            interrupted,
            error: (!expected && !interrupted)
                .then(|| "The tutor stopped before it finished.".into()),
        });
    }
}

fn read_loop(shared: &Arc<Shared>, stdout: impl Read, events: &Sender<Option<Value>>) {
    let mut reader = BufReader::new(stdout);
    let mut bytes = Vec::new();
    loop {
        bytes.clear();
        match reader.read_until(b'\n', &mut bytes) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let line = String::from_utf8_lossy(&bytes);
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        shared.trace("<", line);
        let Ok(value) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        match (value["type"].as_str(), value["subtype"].as_str()) {
            (Some("system"), Some("init")) => on_init(shared, &value),
            (Some("system"), Some("api_retry")) => on_retry(shared, &value),
            (Some("rate_limit_event"), _) => on_rate_limit(shared, &value),
            (Some("control_response"), _) => on_control_response(shared, &value),
            (Some("control_request"), _) => {
                if let Some(id) = value["request_id"].as_str() {
                    let _ = shared.write(&json!({
                        "type": "control_response",
                        "response": {"subtype": "error", "request_id": id, "error": "the Magnesium window does not handle this request"},
                    }));
                }
            }
            (Some("stream_event" | "assistant" | "result"), _) => {
                let _ = events.send(Some(value));
            }
            _ => {}
        }
    }
    shared.asked.drop_all();
    let _ = events.send(None);
    shared.push(Item::Ended);
}

fn on_control_response(shared: &Arc<Shared>, value: &Value) {
    if shared.asked.deliver(value) {
        return;
    }
    let response = &value["response"];
    let asked = lock(&shared.initialize).clone();
    if asked.is_none() || response["request_id"].as_str() != asked.as_deref() {
        return;
    }
    shared.answered();
    let models = (response["subtype"] == "success")
        .then(|| crate::models::parse(&response["response"]))
        .flatten();
    if let Some(list) = &models {
        lock(&shared.models).clone_from(list);
    }
    shared.emit(AgentEvent::Models { models });
}

fn on_init(shared: &Arc<Shared>, value: &Value) {
    if let Some(text) = claude::payment_notice(shared.payment, value) {
        shared.emit(AgentEvent::Notice {
            kind: NoticeKind::SignIn,
            text,
        });
    }
    let searching = value["mcp_servers"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|server| {
            server["name"] == "magnesium"
                && matches!(server["status"].as_str(), Some("connected" | "pending"))
        });
    if value.get("mcp_servers").is_some() && !searching {
        shared.emit(AgentEvent::Notice {
            kind: NoticeKind::Other,
            text: "Magnesium's search did not start, so the tutor cannot search your material. In a terminal, run: magnesium info".into(),
        });
    }
    shared.ready(claude::runs_on(value));
}

fn on_retry(shared: &Arc<Shared>, value: &Value) {
    let (kind, text) = match value["error"].as_str().unwrap_or_default() {
        "authentication_failed" | "oauth_org_not_allowed" => {
            (NoticeKind::SignIn, claude::SIGN_IN.to_owned())
        }
        "rate_limit" => (
            NoticeKind::UsageLimit,
            "Claude Code is at a usage limit and is waiting to try again.".to_owned(),
        ),
        "billing_error" | "account_on_hold" => (
            NoticeKind::SignIn,
            "Claude Code reports a billing problem on your account. Fix it in a terminal or on the web, then send your message again.".to_owned(),
        ),
        _ => (
            NoticeKind::Retry,
            format!(
                "The connection dropped. Trying again, attempt {}.",
                value["attempt"].as_i64().unwrap_or(1)
            ),
        ),
    };
    shared.emit(AgentEvent::Notice { kind, text });
}

fn on_rate_limit(shared: &Arc<Shared>, value: &Value) {
    let info = &value["rate_limit_info"];
    if info["status"].as_str() != Some("rejected")
        || info["overageStatus"]
            .as_str()
            .is_some_and(|status| status.starts_with("allowed"))
    {
        return;
    }
    let resets = info["resetsAt"]
        .as_i64()
        .or_else(|| info["resets_at"].as_i64())
        .map(|stamp| {
            if stamp > 100_000_000_000 {
                stamp / 1000
            } else {
                stamp
            }
        })
        .and_then(|seconds| chrono::DateTime::from_timestamp(seconds, 0))
        .map(|utc| {
            utc.with_timezone(&Local)
                .format("%H:%M on %a %-d %b")
                .to_string()
        });
    shared.emit(AgentEvent::Notice {
        kind: NoticeKind::UsageLimit,
        text: match resets {
            Some(when) => format!("You reached your Claude usage limit. It resets at {when}."),
            None => "You reached your Claude usage limit.".to_owned(),
        },
    });
}

fn work_loop(shared: &Arc<Shared>) {
    loop {
        let item = {
            let mut queue = lock(&shared.queue);
            loop {
                if let Some(item) = queue.pop_front() {
                    shared.working.store(true, Ordering::SeqCst);
                    break item;
                }
                queue = shared.wake.wait(queue).unwrap_or_else(|p| p.into_inner());
            }
        };
        match item {
            Item::Words(words) => {
                {
                    let _gate = lock(&shared.gate);
                    shared.turn_seq.fetch_add(1, Ordering::SeqCst);
                    shared.interrupt_sent.store(false, Ordering::SeqCst);
                    shared.phase.store(PREPARING, Ordering::SeqCst);
                }
                let ended = turn(shared, &words);
                shared.phase.store(IDLE, Ordering::SeqCst);
                shared.done();
                if ended {
                    exited(shared);
                    return;
                }
            }
            Item::Ended => {
                shared.done();
                exited(shared);
                return;
            }
        }
    }
}

fn exited(shared: &Arc<Shared>) {
    let status = {
        let mut guard = lock(&shared.child);
        guard.take().and_then(|mut child| {
            let waited = Instant::now();
            loop {
                match child.try_wait() {
                    Ok(Some(status)) => break Some(status),
                    Ok(None) if waited.elapsed() > Duration::from_secs(12) => {
                        let _ = child.kill();
                        break child.wait().ok();
                    }
                    Ok(None) => thread::sleep(Duration::from_millis(20)),
                    Err(_) => break None,
                }
            }
        })
    };
    *lock(&shared.stdin) = None;
    shared.host.close();
    let expected = shared.closing.load(Ordering::SeqCst);
    let tail = lock(&shared.stderr_tail).trim().to_owned();
    if !expected && claude::looks_signed_out(&tail) {
        shared.emit(AgentEvent::Notice {
            kind: NoticeKind::SignIn,
            text: claude::SIGN_IN.into(),
        });
    }
    let detail =
        (!expected).then(
            || match (tail.lines().rev().find(|l| !l.trim().is_empty()), status) {
                (Some(line), _) => claude::clip(line, 300),
                (None, Some(status)) if !status.success() => format!("It ended with {status}."),
                _ => "It ended without saying why.".to_owned(),
            },
        );
    shared.emit(AgentEvent::Exited { expected, detail });
}

struct Said {
    cutter: Cutter,
    result: Option<Value>,
    code: Option<String>,
    ended: bool,
}

fn listen(shared: &Arc<Shared>, show: bool) -> Said {
    let events = lock(&shared.events);
    let mut said = Said {
        cutter: Cutter::new(),
        result: None,
        code: None,
        ended: false,
    };
    let mut started = false;
    let mut whole: Vec<String> = Vec::new();
    let mut whole_seen: Vec<(String, String)> = Vec::new();
    loop {
        let Ok(Some(value)) = events.recv() else {
            said.ended = true;
            break;
        };
        let main = value["parent_tool_use_id"].is_null();
        match value["type"].as_str() {
            Some("stream_event") if main => {
                let event = &value["event"];
                if show && !started {
                    started = true;
                    shared.emit(AgentEvent::TurnStarted);
                }
                match event["type"].as_str() {
                    Some("content_block_start") => match event["content_block"]["type"].as_str() {
                        Some("text") if !said.cutter.is_empty() => {
                            let fresh = said.cutter.push("\n\n");
                            if show && !fresh.is_empty() {
                                shared.emit(AgentEvent::TextDelta { text: fresh });
                            }
                        }
                        Some("thinking" | "redacted_thinking") if show => {
                            shared.emit(AgentEvent::Working {
                                doing: Some("thinking".into()),
                            })
                        }
                        Some("tool_use" | "server_tool_use") if show => {
                            shared.emit(AgentEvent::Working {
                                doing: event["content_block"]["name"].as_str().and_then(|tool| {
                                    claude::doing(tool, &Value::Null, &shared.folder)
                                }),
                            })
                        }
                        _ => {}
                    },
                    Some("content_block_delta") if event["delta"]["type"] == "text_delta" => {
                        let text = event["delta"]["text"].as_str().unwrap_or_default();
                        let fresh = said.cutter.push(text);
                        if show && !fresh.is_empty() {
                            shared.emit(AgentEvent::TextDelta { text: fresh });
                        }
                    }
                    _ => {}
                }
            }
            Some("assistant") if main && claude::is_own_error(&value) => {
                said.code = value["error"].as_str().map(str::to_owned);
            }
            Some("assistant") if main => {
                let id = value["message"]["id"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned();
                for block in value["message"]["content"].as_array().into_iter().flatten() {
                    match block["type"].as_str() {
                        Some("text") => {
                            let text = block["text"].as_str().unwrap_or_default().to_owned();
                            if !whole_seen.contains(&(id.clone(), text.clone())) {
                                whole_seen.push((id.clone(), text.clone()));
                                whole.push(text);
                            }
                        }
                        Some("tool_use") if show => shared.emit(AgentEvent::Working {
                            doing: block["name"].as_str().and_then(|tool| {
                                claude::doing(tool, &block["input"], &shared.folder)
                            }),
                        }),
                        _ => {}
                    }
                }
            }
            Some("result") => {
                said.result = Some(value);
                break;
            }
            _ => {}
        }
    }
    if !whole.is_empty() {
        let mut finished = Cutter::new();
        let fresh = finished.push(&whole.join("\n\n"));
        if finished.reply() != said.cutter.reply() || finished.block() != said.cutter.block() {
            if said.cutter.is_empty() && show && !fresh.is_empty() {
                shared.emit(AgentEvent::TextDelta { text: fresh });
            }
            shared.note(
                "the finished text differs from the pieces streamed: the finished text is kept",
            );
            said.cutter = finished;
        }
    }
    said
}

fn local_now() -> String {
    Local::now().format("%a %-d %b %Y, %H:%M").to_string()
}

pub struct LessonState(String);

impl std::ops::Deref for LessonState {
    type Target = str;

    fn deref(&self) -> &str {
        &self.0
    }
}

pub fn lesson_state(
    now: &str,
    notice: Option<&str>,
    told: Option<&str>,
    sender: Option<&str>,
) -> LessonState {
    let mut lines = vec![format!("Now: {now}.")];
    if sender.is_some() {
        lines.push(FROM_PLANNER.to_owned());
    }
    if let Some(notice) = notice.map(str::trim).filter(|n| !n.is_empty()) {
        lines.push(notice.to_owned());
    }
    if let Some(told) = told {
        lines.push(format!("<turn-result>\n{told}\n</turn-result>"));
    }
    LessonState(lines.join("\n\n"))
}

pub fn message(state: &LessonState, words: &str, planner: bool) -> String {
    let state: &str = state;
    if planner {
        format!("<lesson-state>\n{state}\n</lesson-state>\n\n{words}")
    } else {
        format!("<lesson-state>\n{state}\n</lesson-state>\n\n<learner>\n{words}\n</learner>")
    }
}

fn turn(shared: &Arc<Shared>, words: &str) -> bool {
    let sender = helpers::sender(words);
    let planner = sender.is_some();
    let turn_no = shared.turn_no.fetch_add(1, Ordering::SeqCst) + 1;
    if turn_no == 1 && shared.resumed && !shared.still_there(RESUME_WAIT) {
        shared.note("the conversation ended before its first message: nothing was kept of it");
        shared.stopped(false);
        return true;
    }
    let prompt_id = format!("{}-{turn_no}-{}", shared.session, shared.next_id());
    let (notice, missed) = if planner {
        (None, false)
    } else {
        match shared.host.hook(
            "user-prompt-submit",
            "UserPromptSubmit",
            json!({"prompt_id": prompt_id, "prompt": words}),
        ) {
            Ok(Some(notice)) => (Some(notice), false),
            Ok(None) => {
                shared.note("user-prompt-submit hook gave no notice");
                (None, true)
            }
            Err(why) => {
                shared.note(&format!("user-prompt-submit hook failed: {why}"));
                (None, true)
            }
        }
    };
    shared.trace(
        "@",
        &format!("user-prompt-submit: {}", notice.as_deref().unwrap_or("")),
    );
    let ticket = notice.as_deref().and_then(host_client::ticket);
    let told = lock(&shared.told).take();
    let state = lesson_state(&local_now(), notice.as_deref(), told.as_deref(), sender);
    {
        let _gate = lock(&shared.gate);
        if shared.interrupting.swap(false, Ordering::SeqCst) {
            drop(_gate);
            shared.note("interrupted before the message was sent: no record for this turn");
            shared.emit(AgentEvent::TurnEnded {
                ok: true,
                interrupted: true,
                error: None,
            });
            return false;
        }
        shared.phase.store(WRITING, Ordering::SeqCst);
        if let Err(error) = shared.send_user(&message(&state, words, planner)) {
            drop(_gate);
            shared.emit(AgentEvent::TurnEnded {
                ok: false,
                interrupted: false,
                error: Some(error.0),
            });
            return false;
        }
    }
    let said = listen(shared, true);
    let reply = said.cutter.reply();
    if !reply.is_empty() {
        shared.emit(AgentEvent::TextDone {
            text: reply.clone(),
        });
    }
    let sent = {
        let _gate = lock(&shared.gate);
        shared.phase.store(SAVING, Ordering::SeqCst);
        shared.interrupting.store(false, Ordering::SeqCst);
        shared.interrupt_sent.swap(false, Ordering::SeqCst)
    };
    let finished = said
        .result
        .as_ref()
        .is_some_and(|result| result["subtype"].as_str() == Some("success"));
    if said.ended {
        shared.stopped(sent);
        return true;
    }
    if sent && !finished {
        shared.note("interrupted: no record for this turn");
        if !planner {
            *lock(&shared.told) = Some(
                "Your last reply was stopped part-way by the learner, and no turn was recorded for it. The learner's message before this one is kept and still waits: this message's turn records both."
                    .into(),
            );
        }
        shared.emit(AgentEvent::TurnEnded {
            ok: true,
            interrupted: true,
            error: None,
        });
        return false;
    }
    let result = said.result.unwrap_or_default();
    let failed = result["is_error"].as_bool().unwrap_or(false)
        || result["subtype"].as_str().is_some_and(|s| s != "success");
    if failed {
        let why = claude::what_went_wrong(&result);
        let error = if claude::ended_signed_out(&result, &why) {
            shared.emit(AgentEvent::Notice {
                kind: NoticeKind::SignIn,
                text: claude::SIGN_IN.into(),
            });
            None
        } else if claude::looks_like_a_limit(&why) {
            shared.emit(AgentEvent::Notice {
                kind: NoticeKind::UsageLimit,
                text: claude::limit_words(&why),
            });
            None
        } else if let Some((kind, text)) =
            claude::failure_notice(said.code.as_deref(), &why, &lock(&shared.models))
        {
            shared.emit(AgentEvent::Notice { kind, text });
            None
        } else if why.trim().is_empty() {
            Some("The reply ended with an error. Send your message again.".to_owned())
        } else {
            Some(claude::clip(&why, 300))
        };
        shared.emit(AgentEvent::TurnEnded {
            ok: false,
            interrupted: false,
            error,
        });
        return false;
    }
    shared.emit(AgentEvent::TurnEnded {
        ok: true,
        interrupted: false,
        error: None,
    });
    if planner {
        return false;
    }
    let capture = match (ticket.as_deref(), missed) {
        (Some(ticket), _) => Capture::Ticket(ticket),
        (None, true) => Capture::Missed,
        (None, false) => Capture::Hooked,
    };
    let (recorded, ended) = record(shared, &said.cutter, capture, words);
    if let Some(result) = &recorded {
        if result.get("sitting_ended").is_some() {
            shared.emit(AgentEvent::SittingEnded);
        }
        let deliverer = Arc::clone(shared);
        shared.helpers.after_turn(
            result,
            Arc::new(move |report: String| deliverer.push(Item::Words(report))),
        );
    }
    if let Err(why) = shared.host.hook(
        "stop",
        "Stop",
        json!({"prompt_id": prompt_id, "stop_hook_active": false, "last_assistant_message": reply}),
    ) {
        shared.note(&format!("stop hook failed: {why}"));
    }
    ended
}

fn record(
    shared: &Arc<Shared>,
    cutter: &Cutter,
    capture: Capture<'_>,
    words: &str,
) -> (Option<Value>, bool) {
    let facts_given = !matches!(capture, Capture::Missed);
    let mut request = request_of(cutter.block());
    let mut ended = false;
    for attempt in 0..2 {
        let why = match request {
            Ok(found) => {
                match shared.host.call_by(
                    "turn",
                    with_capture(found, capture, words),
                    Instant::now() + shared.save_budget,
                ) {
                    Ok(result) => {
                        *lock(&shared.told) = Some(told_of(&result, facts_given));
                        return (Some(result), ended);
                    }
                    Err(why) if host_client::unknown(&why) => {
                        shared.note(&format!("the turn's outcome is unknown: {why}"));
                        *lock(&shared.told) = Some(format!(
                            "The window could not tell whether your last turn block was recorded ({why}). Do not send it again; the facts above say what the record holds."
                        ));
                        shared.emit(AgentEvent::Notice {
                            kind: NoticeKind::Turn,
                            text: NOT_KNOWN.into(),
                        });
                        return (None, ended);
                    }
                    Err(why) => why,
                }
            }
            Err(why) => why,
        };
        shared.note(&format!("turn block not recorded ({why})"));
        if attempt == 1 || ended {
            *lock(&shared.told) = Some(format!(
                "Your last turn block was not recorded, so nothing of that reply was kept: {why}. Pose its task again before you mark an answer to it."
            ));
            shared.emit(AgentEvent::Notice {
                kind: NoticeKind::Turn,
                text: NOT_KEPT.into(),
            });
            return (None, ended);
        }
        let (again, closed) = ask_again(shared, &why);
        request = again;
        ended = closed;
    }
    (None, ended)
}

fn ask_again(shared: &Arc<Shared>, why: &str) -> (Result<Value, String>, bool) {
    let request = format!(
        "<lesson-state>\nYour last reply's turn block was not recorded: {why}. Write only the corrected turn block for that reply now, with nothing before or after it. The learner does not see this message.\n</lesson-state>"
    );
    if let Err(error) = shared.send_user(&request) {
        return (Err(error.0), false);
    }
    let said = listen(shared, false);
    let text = match said.cutter.block() {
        Some(block) => block.to_owned(),
        None => said.cutter.reply(),
    };
    (request_of(Some(&text)), said.ended)
}

struct DirectConversation {
    shared: Arc<Shared>,
}

impl Conversation for DirectConversation {
    fn send_with(&mut self, text: &str, intent: Option<Intent>) -> AgentResult<()> {
        match intent {
            Some(Intent::Talk) => self.send(&format!("{}\n\n{text}", claude::TALK_LEAD)),
            Some(Intent::Answer) | None => self.send(text),
        }
    }

    fn send(&mut self, text: &str) -> AgentResult<()> {
        if lock(&self.shared.stdin).is_none() {
            return Err(AgentError("The tutor is not running.".into()));
        }
        if !self.shared.busy() {
            self.shared.interrupting.store(false, Ordering::SeqCst);
        }
        self.shared.push(Item::Words(text.to_owned()));
        Ok(())
    }

    fn interrupt(&mut self) -> AgentResult<()> {
        let dropped = {
            let mut queue = lock(&self.shared.queue);
            let before = queue.len();
            queue.retain(|item| matches!(item, Item::Ended));
            (before - queue.len()) as u64
        };
        if dropped > 0 {
            self.shared
                .emit(AgentEvent::QueuedDropped { count: dropped });
        }
        let _gate = lock(&self.shared.gate);
        match self.shared.phase.load(Ordering::SeqCst) {
            PREPARING => {
                self.shared.interrupting.store(true, Ordering::SeqCst);
                Ok(())
            }
            WRITING => {
                let id = self.shared.next_id();
                self.shared.write(&json!({
                    "type": "control_request",
                    "request_id": id,
                    "request": {"subtype": "interrupt", "cancel_queued": true},
                }))?;
                self.shared.interrupt_sent.store(true, Ordering::SeqCst);
                let mine = self.shared.interrupts.fetch_add(1, Ordering::SeqCst) + 1;
                let turn = self.shared.turn_seq.load(Ordering::SeqCst);
                let shared = Arc::clone(&self.shared);
                thread::spawn(move || {
                    for signal in ["INT", "TERM"] {
                        thread::sleep(Duration::from_secs(8));
                        let still = {
                            let _gate = lock(&shared.gate);
                            shared.interrupts.load(Ordering::SeqCst) == mine
                                && shared.turn_seq.load(Ordering::SeqCst) == turn
                                && shared.phase.load(Ordering::SeqCst) == WRITING
                        };
                        if !still {
                            return;
                        }
                        shared.signal(signal);
                    }
                });
                Ok(())
            }
            _ => Ok(()),
        }
    }

    fn decide(&mut self, _id: &str, _decision: Decision) -> AgentResult<()> {
        Err(AgentError("That request is no longer waiting.".into()))
    }

    fn answer(&mut self, _id: &str, _answers: &[Answer]) -> AgentResult<()> {
        Err(AgentError("That question is no longer waiting.".into()))
    }

    fn at_work(&self) -> bool {
        self.shared.busy() || self.shared.helpers.planning.going()
    }

    fn wait_saved(&self, limit: Duration) -> bool {
        self.shared.wait_idle(limit)
    }

    fn saved_waiter(&self) -> Option<crate::agent::SavedWaiter> {
        let shared = Arc::clone(&self.shared);
        Some(Arc::new(move |limit| shared.wait_idle(limit)))
    }

    fn change_model(
        &mut self,
        model: &str,
        effort: Option<&str>,
    ) -> AgentResult<crate::agent::Applied> {
        let shared = &self.shared;
        let changed = crate::models::change(|request| shared.ask(request), model, effort)?;
        shared.helpers.follow(model, effort);
        Ok(changed)
    }

    fn applied(&mut self) -> AgentResult<crate::agent::Applied> {
        let shared = &self.shared;
        crate::models::applied(|request| shared.ask(request))
    }

    fn close(&mut self) {
        if self.shared.closing.swap(true, Ordering::SeqCst) {
            return;
        }
        if self.shared.phase.load(Ordering::SeqCst) == WRITING {
            let _ = self.interrupt();
        }
        lock(&self.shared.queue).retain(|item| matches!(item, Item::Ended));
        if self.shared.phase.load(Ordering::SeqCst) == SAVING
            && !self
                .shared
                .wait_idle(self.shared.save_budget * 2 + Duration::from_secs(2))
        {
            self.shared
                .note("the lesson ended before its last record was kept");
        }
        *lock(&self.shared.stdin) = None;
        let shared = Arc::clone(&self.shared);
        thread::spawn(move || {
            thread::sleep(Duration::from_secs(6));
            shared.signal("TERM");
            thread::sleep(Duration::from_secs(5));
            if let Some(child) = lock(&shared.child).as_mut() {
                let _ = child.kill();
            }
        });
    }
}

impl Drop for DirectConversation {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_direct_lesson_loads_the_lookups_the_record_reads_and_the_papers_folder_only() {
        let folder = Path::new("/study/stats");
        let args = direct_args(
            folder,
            Path::new("/study"),
            Path::new("/bin/magnesium"),
            "0.2.0",
            "You are the tutor.",
            Named {
                session: "0b0e7c3a-1111-4222-8333-444455556666",
                resume: false,
                lesson: None,
            },
        );
        let after = |flag: &str| {
            args.iter()
                .position(|arg| arg == flag)
                .map(|at| args[at + 1].clone())
                .unwrap_or_else(|| panic!("{flag} is missing: {args:?}"))
        };
        assert_eq!(after("--system-prompt"), "You are the tutor.");
        assert_eq!(after("--setting-sources"), "");
        assert_eq!(after("--tools"), "Read,Edit,Write");
        assert_eq!(after("--permission-prompts"), "none");
        assert_eq!(after("--add-dir"), "/study");
        assert_eq!(
            after("--disallowedTools"),
            "mcp__magnesium__turn,mcp__magnesium__learning_step,mcp__magnesium__memory,\
             Edit(//study/.magnesium/**),Write(//study/.magnesium/**)",
            "the window sends turn itself: the model never records"
        );
        assert_eq!(
            after("--allowedTools"),
            "Read(//study/**),\
             Edit(//study/Study/*/papers/**),Write(//study/Study/*/papers/**),\
             mcp__magnesium__search_sources,mcp__magnesium__sources,mcp__magnesium__course_map,\
             mcp__magnesium__record,mcp__magnesium__context,mcp__magnesium__compute",
            "Read reaches the study root, Edit and Write its papers folders, and nothing else"
        );
        assert!(args.contains(&"--strict-mcp-config".to_owned()));
        assert!(args.contains(&"--disable-slash-commands".to_owned()));
        assert!(
            !args
                .iter()
                .any(|arg| arg == "--plugin-dir" || arg == "--model" || arg == "--effort")
        );
        let server: Value = serde_json::from_str(&after("--mcp-config")).unwrap();
        assert_eq!(
            server["mcpServers"]["magnesium"]["command"],
            "/bin/magnesium"
        );
        assert_eq!(
            server["mcpServers"]["magnesium"]["env"]["MAGNESIUM_SESSION"],
            "on"
        );
        assert_eq!(
            server["mcpServers"]["magnesium"]["env"]["MAGNESIUM_SURFACE"],
            "window"
        );
        assert!(
            server["mcpServers"]["magnesium"]["env"]
                .get("MAGNESIUM_LESSON")
                .is_none()
        );
        assert_eq!(
            args.last().unwrap(),
            "--session-id=0b0e7c3a-1111-4222-8333-444455556666"
        );
        let resumed = direct_args(
            folder,
            folder,
            Path::new("/bin/magnesium"),
            "0.2.0",
            "p",
            Named {
                session: "abc",
                resume: true,
                lesson: Some("first"),
            },
        );
        assert!(!resumed.contains(&"--add-dir".to_owned()));
        assert_eq!(resumed.last().unwrap(), "--resume=abc");
        assert!(
            resumed
                .iter()
                .any(|arg| arg.contains(r#""MAGNESIUM_LESSON":"first""#)),
            "the lookups know the lesson the conversation goes on with: {resumed:?}"
        );
    }

    #[test]
    fn a_new_session_id_is_a_uuid() {
        let id = new_session_id();
        assert_eq!(id.len(), 36);
        assert!(claude::is_session_id(&id));
        assert_ne!(id, new_session_id());
    }

    #[test]
    fn the_reply_streams_up_to_its_turn_block_and_the_block_is_kept_apart() {
        let mut cutter = Cutter::new();
        let mut shown = String::new();
        for piece in [
            "Right: b is −5. ",
            "Next: ```python\nx = 1\n```\n\n",
            "Solve it.\n\n``",
            "`tu",
            "rn\n{\"message\": \"answer\"}\n```\n",
        ] {
            shown.push_str(&cutter.push(piece));
        }
        assert_eq!(
            shown,
            "Right: b is −5. Next: ```python\nx = 1\n```\n\nSolve it."
        );
        assert_eq!(cutter.reply(), shown);
        assert_eq!(cutter.block(), Some("{\"message\": \"answer\"}"));
        assert_eq!(
            request_of(cutter.block()).unwrap(),
            json!({"message": "answer"})
        );
    }

    #[test]
    fn a_block_that_is_missing_or_not_one_object_is_refused_with_its_reason() {
        assert_eq!(
            request_of(None).unwrap_err(),
            "the reply has no turn block after it"
        );
        assert!(
            request_of(Some("[1, 2]"))
                .unwrap_err()
                .contains("not one JSON object")
        );
        assert!(
            request_of(Some("{\"message\": "))
                .unwrap_err()
                .contains("not one JSON object")
        );
        assert_eq!(
            request_of(Some("```json\n{\"message\": \"talk\"}\n```")).unwrap(),
            json!({"message": "talk"})
        );
    }

    #[test]
    fn the_window_fills_in_the_capture_and_the_model_cannot() {
        let request = json!({"message": "answer", "learner_text": "forged", "ticket": "t0"});
        assert_eq!(
            with_capture(request.clone(), Capture::Hooked, "x = 2"),
            json!({"message": "answer"})
        );
        assert_eq!(
            with_capture(
                request.clone(),
                Capture::Ticket("abc123"),
                "/magnesium:learn Bayes"
            ),
            json!({"message": "answer", "ticket": "abc123", "learner_text": "/magnesium:learn Bayes"})
        );
        assert_eq!(
            with_capture(request, Capture::Missed, "x = 2"),
            json!({"message": "answer", "learner_text": "x = 2"})
        );
    }

    #[test]
    fn the_next_message_carries_the_last_turn_result_without_its_guidance() {
        let result = json!({"guidance": "# Lesson ...", "turn": "t-1", "open_task": {"ref": "q1"}, "state": ["Ask-again list: 1 item."]});
        assert_eq!(
            told_of(&result, false),
            r#"{"open_task":{"ref":"q1"},"state":["Ask-again list: 1 item."],"turn":"t-1"}"#,
            "with no notice for that message, the facts still arrive with the result"
        );
        let told = told_of(&result, true);
        assert_eq!(told, r#"{"open_task":{"ref":"q1"},"turn":"t-1"}"#);
        let state = lesson_state(
            "Fri 4 Dec 2026, 10:00",
            Some("Facts: one task open."),
            Some(&told),
            None,
        );
        assert_eq!(
            message(&state, "x = 2", false),
            format!(
                "<lesson-state>\nNow: Fri 4 Dec 2026, 10:00.\n\nFacts: one task open.\n\n<turn-result>\n{told}\n</turn-result>\n</lesson-state>\n\n<learner>\nx = 2\n</learner>"
            )
        );
        let report = helpers::from_planner("Plan built.");
        let state = lesson_state("now", None, None, helpers::sender(&report));
        assert!(state.contains(FROM_PLANNER));
        assert_eq!(
            message(&state, &report, true),
            format!("<lesson-state>\n{}\n</lesson-state>\n\n{report}", &*state)
        );
    }

    #[test]
    fn both_engines_open_a_lesson_with_the_same_words() {
        let direct = DirectTutor::new();
        let plugin = ClaudeCode::new();
        assert_eq!(direct.new_lesson(" Bayes "), plugin.new_lesson("Bayes"));
        assert_eq!(
            direct.papers(" mark my MockA "),
            plugin.papers("mark my MockA")
        );
    }
}
