use std::collections::{HashMap, HashSet};
use std::env;
use std::ffi::OsStr;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use uuid::Uuid;

use crate::account::payment_notice;
use crate::agent::{
    AgentEvent, Answer, Applied, Decision, EventSink, NoticeKind, Payment, Permissions, Question,
    StartOptions, clip, lock,
};
use crate::asks;
use crate::helpers::{Helpers, Picked, Planning};
use crate::models::{self, ModelOption};
use crate::paths;
use crate::runtime;
use crate::study::enclosing_root;

const PROGRAM_ENV: &str = "MAGNESIUM_APP_AGENT";
pub(crate) const SURFACE_ENV: &str = "MAGNESIUM_SURFACE";
pub(crate) const SURFACE: &str = "window";
pub(crate) const CONNECTORS_ENV: &str = "ENABLE_CLAUDEAI_MCP_SERVERS";
const LESSON_ENV: &str = "MAGNESIUM_LESSON";
const GUIDANCE_ENV: &str = "MAGNESIUM_GUIDANCE";
const IN_THE_SYSTEM_PROMPT: &str = "system";
const DRAWS: &str = include_str!("draws.txt");

const TOOLS: &str = "Read,Write,Edit,Glob,Grep,AskUserQuestion,WebSearch,WebFetch,Bash";
pub(crate) const OWN_TOOL: &str = "mcp__plugin_magnesium_magnesium__";
const OWN_SERVER: &str = "plugin:magnesium:magnesium";

pub(crate) const STREAMED: [&str; 6] = [
    "-p",
    "--input-format",
    "stream-json",
    "--output-format",
    "stream-json",
    "--verbose",
];

const TURN: &str = "turn";
const PAUSED: &str = "The study window shows the marks, then goes on.";
const RECORDED: &str = "Recorded.";
const TAKEN_UP: [&str; 5] = ["started", "completed", "cancelled", "discarded", "refused"];
const GO_ON: &str = "<study-window>Go on.</study-window>";
const TIME_TO_OBJECT: Duration = Duration::from_millis(250);

const ASK_LIMIT: Duration = Duration::from_secs(8);
const LIST_LIMIT: Duration = Duration::from_secs(20);

const SIGN_IN: &str = "Claude Code is signed out. Sign in, then send your message again.";
const BILLING: &str = "Claude Code reports a billing problem on your account. Fix it in a terminal or on the web, then send your message again.";

pub(crate) fn pick_args(model: Option<&str>, effort: Option<&str>) -> Vec<String> {
    [("--model", model), ("--effort", effort)]
        .into_iter()
        .filter_map(|(flag, value)| Some([flag.to_owned(), value?.to_owned()]))
        .flatten()
        .collect()
}

pub(crate) fn apply_payment(command: &mut Command, payment: Payment) {
    if payment == Payment::Plan {
        command.env_remove("ANTHROPIC_API_KEY");
        command.env_remove("ANTHROPIC_AUTH_TOKEN");
    }
}

pub(crate) fn user_message(text: &str) -> Value {
    json!({
        "type": "user",
        "message": {"role": "user", "content": text},
        "parent_tool_use_id": null,
        "session_id": "default",
    })
}

fn tutor_message(text: &str) -> Value {
    json!({
        "type": "assistant",
        "message": {"role": "assistant", "content": [{"type": "text", "text": text}]},
        "parent_tool_use_id": null,
        "session_id": "default",
    })
}

fn control_request(id: &str, request: Value) -> Value {
    json!({"type": "control_request", "request_id": id, "request": request})
}

fn initialize(hooks: Value) -> Value {
    json!({"subtype": "initialize", "hooks": hooks})
}

fn after_each_turn_call() -> Value {
    json!({"PostToolUse": [{"matcher": format!("{OWN_TOOL}{TURN}"), "hookCallbackIds": [TURN]}]})
}

pub(crate) fn wait_or_kill(child: &mut Child, limit: Duration) -> Option<ExitStatus> {
    let started = Instant::now();
    while started.elapsed() < limit {
        match child.try_wait() {
            Ok(None) => thread::sleep(Duration::from_millis(10)),
            ended => return ended.ok().flatten(),
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    None
}

fn plugin_dir() -> Option<PathBuf> {
    let dir = paths::home().join("Library/Application Support/magnesium/claude-plugin");
    dir.join(".claude-plugin/plugin.json")
        .is_file()
        .then_some(dir)
}

fn lesson_settings(folder: &Path) -> Value {
    let closed: Vec<String> = asks::with_real([folder.to_path_buf(), enclosing_root(folder)])
        .iter()
        .flat_map(|folder| {
            ["Edit", "Write"].map(|tool| format!("{tool}(/{}/.magnesium/**)", folder.display()))
        })
        .collect();
    json!({
        "sandbox": {
            "enabled": true,
            "autoAllowBashIfSandboxed": false,
            "allowUnsandboxedCommands": false,
        },
        "permissions": {"deny": closed},
        "enableAllProjectMcpServers": false,
    })
}

fn lesson_args(options: &StartOptions, guidance: Option<&str>) -> Vec<String> {
    let told = match guidance {
        Some(guidance) => format!("{DRAWS}\n\n{}", guidance.trim()),
        None => DRAWS.to_owned(),
    };
    let mut args = STREAMED.map(str::to_owned).to_vec();
    args.push("--include-partial-messages".into());
    for (flag, value) in [
        ("--permission-prompt-tool", "stdio".into()),
        ("--setting-sources", "project,local".into()),
        ("--tools", TOOLS.into()),
        ("--append-system-prompt", told),
        ("--settings", lesson_settings(&options.folder).to_string()),
    ] {
        args.extend([flag.to_owned(), value]);
    }
    if options.permissions == Permissions::Auto {
        args.extend(["--permission-mode", "auto"].map(str::to_owned));
    }
    args.extend(pick_args(
        options.model.as_deref(),
        options.effort.as_deref(),
    ));
    if let Some(plugin) = plugin_dir() {
        args.extend(["--plugin-dir".to_owned(), plugin.display().to_string()]);
    }
    if let Some(id) = &options.resume {
        args.push(format!("--resume={id}"));
    }
    args
}

struct Launch {
    program: PathBuf,
    options: StartOptions,
    guidance: Option<String>,
}

impl Launch {
    fn start(&self, options: &StartOptions, up_to: Option<String>) -> Result<Child, String> {
        let mut command = paths::command(&self.program);
        apply_payment(&mut command, options.payment);
        command
            .current_dir(&options.folder)
            .env("PWD", &options.folder)
            .env(SURFACE_ENV, SURFACE)
            .env(runtime::SESSION_ON_ENV, runtime::SESSION_ON)
            .env(CONNECTORS_ENV, "false")
            .env_remove(LESSON_ENV)
            .envs(options.lesson.as_ref().map(|lesson| (LESSON_ENV, lesson)))
            .env_remove(GUIDANCE_ENV)
            .envs(
                self.guidance
                    .as_ref()
                    .map(|_| (GUIDANCE_ENV, IN_THE_SYSTEM_PROMPT)),
            )
            .args(lesson_args(options, self.guidance.as_deref()))
            .args(up_to.map(|message| format!("--resume-session-at={message}")))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
            .spawn()
            .map_err(|e| format!("The window could not start Claude Code: {e}."))
    }
}

#[derive(Default)]
pub struct ClaudeCode {
    program: Option<PathBuf>,
    planning: Mutex<HashMap<PathBuf, Arc<Planning>>>,
    no_pauses: Arc<AtomicBool>,
}

impl ClaudeCode {
    pub fn with_program(program: PathBuf) -> Self {
        Self {
            program: Some(program),
            ..Self::default()
        }
    }

    pub(crate) fn locate(&self) -> Result<PathBuf, String> {
        let named = || env::var_os(PROGRAM_ENV).filter(|name| !name.is_empty());
        match self.program.clone().or_else(|| named().map(PathBuf::from)) {
            Some(program) => Some(program).filter(|program| program.is_file()),
            None => paths::find_program("claude"),
        }
        .ok_or_else(|| {
            "Claude Code is not installed, or the window cannot find it. Install it, then check again from the start screen.".to_owned()
        })
    }

    pub fn start(&self, options: StartOptions, sink: EventSink) -> Result<Conversation, String> {
        let program = self.locate()?;
        let runtime = runtime::program();
        let guidance = runtime
            .as_ref()
            .and_then(|runtime| runtime::teaching(runtime, &options.folder));
        let launch = Launch {
            program: program.clone(),
            options: options.clone(),
            guidance,
        };
        let child = launch.start(&options, None)?;
        let root = enclosing_root(&options.folder);
        let helpers = runtime.map(|runtime| Helpers {
            claude: program,
            runtime,
            course: Arc::clone(lock(&self.planning).entry(root.clone()).or_default()),
            root,
            folder: options.folder.clone(),
            payment: options.payment,
            pick: Arc::new(Mutex::new(Picked {
                model: options.model,
                effort: options.effort.clone(),
            })),
        });
        let shared = Arc::new(Shared {
            sink,
            folder: options.folder,
            payment: options.payment,
            helpers,
            launch,
            no_pauses: Arc::clone(&self.no_pauses),
            stdin: Mutex::default(),
            child: Mutex::default(),
            complaints: Mutex::default(),
            asked: Mutex::default(),
            requests: AtomicU64::new(0),
            state: Mutex::new(State {
                carried: options.allowed,
                permissions: options.permissions,
                effort: options.effort,
                unopened: options.resume.is_none() && options.lesson.is_none(),
                ..State::default()
            }),
        });
        let stdout = shared
            .attend(child)
            .ok_or("Claude Code gave no output pipe.")?;
        let reader = Arc::clone(&shared);
        thread::spawn(move || reader.read(stdout));
        let listed = Arc::clone(&shared);
        shared.request(initialize(after_each_turn_call()), move |reply| {
            let models = reply.ok().and_then(|reply| models::parse(&reply));
            listed.state().models = models.clone().unwrap_or_default();
            listed.emit(AgentEvent::Models { models });
        })?;
        Ok(Conversation { shared })
    }

    pub fn models(&self, payment: Payment) -> Option<Vec<ModelOption>> {
        let mut command = paths::command(&self.locate().ok()?);
        apply_payment(&mut command, payment);
        let folder = env::temp_dir();
        command
            .current_dir(&folder)
            .env("PWD", &folder)
            .env(CONNECTORS_ENV, "false")
            .args(STREAMED)
            .args(["--setting-sources", "project,local"])
            .arg("--no-session-persistence");
        let asked = format!("{}\n", control_request("models", initialize(Value::Null)));
        paths::run_with(command, &asked, LIST_LIMIT)
            .ok()?
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .find(|value| value["type"] == "control_response")
            .and_then(|value| models::parse(&value["response"]["response"]))
    }
}

enum Pending {
    Permission { input: Value, rules: Vec<Value> },
    Question { input: Value },
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Turn {
    #[default]
    Idle,
    Awaited,
    Running,
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Said {
    #[default]
    Nothing,
    Half,
    Whole,
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Pause {
    #[default]
    No,
    Asked,
    Closed,
    ToldToGoOn(Instant),
    GoingOn,
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Background {
    #[default]
    Quiet,
    Running,
    NoticeWaits,
    NoticeJoins,
}

#[derive(Default)]
struct State {
    turn: Turn,
    said: Said,
    untaken: HashSet<String>,
    background: Background,
    pause: Pause,
    pause_works: bool,
    started_over: bool,
    conversation: Option<String>,
    before_the_line: Option<String>,
    waiting: Vec<String>,
    interrupting: bool,
    interrupts: u64,
    closing: bool,
    ready: bool,
    unopened: bool,
    calls: HashMap<String, bool>,
    writing: bool,
    pending: HashMap<String, Pending>,
    carried: HashSet<String>,
    granted: HashSet<String>,
    permissions: Permissions,
    models: Vec<ModelOption>,
    model: Option<String>,
    effort: Option<String>,
    failed_code: Option<String>,
}

impl State {
    fn pause_is_due(&self) -> bool {
        self.pause == Pause::Asked && !self.writing && self.calls.is_empty()
    }
}

type Reply = Box<dyn FnOnce(Result<Value, String>) + Send>;

struct Shared {
    sink: EventSink,
    folder: PathBuf,
    payment: Payment,
    helpers: Option<Helpers>,
    launch: Launch,
    no_pauses: Arc<AtomicBool>,
    stdin: Mutex<Option<ChildStdin>>,
    child: Mutex<Option<Child>>,
    complaints: Mutex<Vec<String>>,
    asked: Mutex<HashMap<String, Reply>>,
    requests: AtomicU64,
    state: Mutex<State>,
}

impl Shared {
    fn emit(&self, event: AgentEvent) {
        (self.sink)(event);
    }

    fn notice(&self, kind: NoticeKind, text: impl Into<String>) {
        let text = text.into();
        self.emit(AgentEvent::Notice { kind, text });
    }

    fn state(&self) -> MutexGuard<'_, State> {
        lock(&self.state)
    }

    fn signal(&self, name: &str) {
        if let Some(child) = lock(&self.child).as_ref() {
            let _ = Command::new("kill")
                .args([format!("-{name}"), child.id().to_string()])
                .status();
        }
    }

    fn write(&self, value: &Value) -> Result<(), String> {
        let mut stdin = lock(&self.stdin);
        let stdin = stdin
            .as_mut()
            .ok_or_else(|| "The tutor is not running.".to_owned())?;
        stdin
            .write_all(format!("{value}\n").as_bytes())
            .map_err(|e| format!("The tutor stopped listening: {e}."))
    }

    fn say(&self, text: &str) -> Result<(), String> {
        let id = Uuid::new_v4().to_string();
        let mut message = user_message(text);
        message["uuid"] = json!(id);
        {
            let mut state = self.state();
            if state.pause != Pause::No {
                state.waiting.push(text.to_owned());
                return Ok(());
            }
            state.untaken.insert(id);
        }
        self.write(&message)?;
        let mut state = self.state();
        if state.turn == Turn::Idle {
            state.turn = Turn::Awaited;
        }
        Ok(())
    }

    fn request(
        &self,
        request: Value,
        reply: impl FnOnce(Result<Value, String>) + Send + 'static,
    ) -> Result<(), String> {
        let id = format!("req_{}", self.requests.fetch_add(1, Ordering::SeqCst));
        lock(&self.asked).insert(id.clone(), Box::new(reply));
        self.write(&control_request(&id, request))
    }

    fn ask(&self, request: Value) -> Result<Value, String> {
        let (tell, answer) = channel();
        self.request(request, move |reply| {
            let _ = tell.send(reply);
        })?;
        answer.recv_timeout(ASK_LIMIT).unwrap_or_else(|why| {
            Err(match why {
                RecvTimeoutError::Timeout => "it did not answer in time".into(),
                RecvTimeoutError::Disconnected => "it stopped before it answered".into(),
            })
        })
    }

    fn applied(&self) -> Result<Applied, String> {
        let unsaid = |why: String| format!("Claude Code did not say which model it runs on{why}.");
        let settings = self
            .ask(json!({"subtype": "get_settings"}))
            .map_err(|why| unsaid(format!(": {why}")))?;
        let applied = &settings["applied"];
        Ok(Applied {
            model: applied["model"]
                .as_str()
                .ok_or_else(|| unsaid(String::new()))?
                .to_owned(),
            effort: applied["effort"].as_str().map(str::to_owned),
        })
    }

    fn respond(&self, id: &str, response: Value) -> Result<(), String> {
        self.write(&json!({
            "type": "control_response",
            "response": {"subtype": "success", "request_id": id, "response": response},
        }))
    }

    fn interrupt(&self) -> Result<(), String> {
        self.request(
            json!({"subtype": "interrupt", "cancel_queued": true}),
            |_| {},
        )
    }

    fn keep_complaints(&self, stderr: impl Read) {
        for line in BufReader::new(stderr).split(b'\n').map_while(Result::ok) {
            let line = String::from_utf8_lossy(&line).trim().to_owned();
            let mut complaints = lock(&self.complaints);
            if !line.is_empty() {
                complaints.push(line);
            }
            if complaints.len() > 20 {
                complaints.remove(0);
            }
        }
    }

    fn attend(self: &Arc<Self>, mut child: Child) -> Option<ChildStdout> {
        let stderr = child.stderr.take()?;
        let listener = Arc::clone(self);
        thread::spawn(move || listener.keep_complaints(stderr));
        let stdout = child.stdout.take();
        *lock(&self.stdin) = child.stdin.take();
        *lock(&self.child) = Some(child);
        stdout
    }

    fn start_over(self: &Arc<Self>) -> Option<ChildStdout> {
        let (options, up_to, interrupted) = {
            let mut state = self.state();
            let owed = state.pause != Pause::No && !state.closing && !state.started_over;
            let resume = state.conversation.clone().filter(|_| owed)?;
            let up_to = state
                .before_the_line
                .take()
                .filter(|_| state.pause == Pause::GoingOn);
            state.started_over = true;
            state.pause = Pause::ToldToGoOn(Instant::now());
            let options = StartOptions {
                resume: Some(resume),
                model: state.model.clone(),
                effort: state.effort.clone(),
                permissions: state.permissions,
                ..self.launch.options.clone()
            };
            (options, up_to, state.interrupting)
        };
        self.pause_no_more();
        lock(&self.complaints).clear();
        let stdout = self.attend(self.launch.start(&options, up_to).ok()?);
        let _ = self.request(initialize(Value::Null), |_| {});
        if interrupted {
            self.stopped_in_the_pause();
        } else {
            let _ = self.write(&user_message(GO_ON));
        }
        stdout
    }

    fn read(self: &Arc<Self>, mut stdout: ChildStdout) {
        let status = loop {
            for line in BufReader::new(stdout).split(b'\n').map_while(Result::ok) {
                if let Ok(value) = serde_json::from_slice(&line) {
                    self.handle(&value);
                }
            }
            let child = lock(&self.child).take();
            let status =
                child.and_then(|mut child| wait_or_kill(&mut child, Duration::from_secs(12)));
            *lock(&self.stdin) = None;
            lock(&self.asked).clear();
            match self.start_over() {
                Some(again) => stdout = again,
                None => break status,
            }
        };
        let (expected, interrupted, turn) = {
            let mut state = self.state();
            state.pending.clear();
            let interrupted = std::mem::take(&mut state.interrupting);
            (state.closing, interrupted, std::mem::take(&mut state.turn))
        };
        let complaints = std::mem::take(&mut *lock(&self.complaints));
        if !expected && looks_signed_out(&complaints.join("\n")) {
            self.notice(NoticeKind::SignIn, SIGN_IN);
        }
        if turn != Turn::Idle {
            let ok = expected || interrupted;
            self.emit(AgentEvent::TurnEnded {
                ok,
                interrupted,
                error: (!ok).then(|| "The tutor stopped before it finished.".into()),
            });
        }
        let detail = (!expected).then(|| match (complaints.last(), status) {
            (Some(line), _) => clip(line, 300),
            (None, Some(status)) if !status.success() => format!("It ended with {status}."),
            _ => "It ended without saying why.".to_owned(),
        });
        self.emit(AgentEvent::Exited { expected, detail });
    }

    fn handle(self: &Arc<Self>, value: &Value) {
        let own = value["parent_tool_use_id"].is_null();
        match value["type"].as_str().unwrap_or_default() {
            "system" => match value["subtype"].as_str().unwrap_or_default() {
                "init" => self.on_init(value),
                "api_retry" => self.on_retry(value),
                "hook_response" => self.on_hook(value),
                "background_tasks_changed" => {
                    self.state().background = match value["tasks"] == json!([]) {
                        true => Background::NoticeWaits,
                        false => Background::Running,
                    };
                }
                _ => {}
            },
            "stream_event" if own => self.on_stream(&value["event"]),
            "assistant" if own => self.on_assistant(value),
            "user" if own => self.on_tool_results(value),
            "result" => self.on_result(value),
            "command_lifecycle" if TAKEN_UP.iter().any(|name| value["state"] == *name) => {
                let id = value["command_uuid"].as_str().unwrap_or_default();
                self.state().untaken.remove(id);
            }
            "rate_limit_event" => self.on_rate_limit(&value["rate_limit_info"]),
            "control_request" => self.on_control_request(value),
            "control_response" => self.on_control_response(&value["response"]),
            "control_cancel_request" => {
                let id = value["request_id"].as_str().unwrap_or_default();
                if self.state().pending.remove(id).is_some() {
                    self.emit(AgentEvent::Withdrawn { id: id.to_owned() });
                }
            }
            _ => {}
        }
    }

    fn on_init(self: &Arc<Self>, init: &Value) {
        self.on_prompt_taken();
        let model = init["model"].as_str().map(str::to_owned);
        let permissions = {
            let mut state = self.state();
            if std::mem::replace(&mut state.ready, true) {
                return;
            }
            state.model.clone_from(&model);
            state.conversation = init["session_id"].as_str().map(str::to_owned);
            state.permissions
        };
        if let Some(text) = payment_notice(self.payment, init) {
            self.notice(NoticeKind::SignIn, text);
        }
        if permissions == Permissions::Auto && init["permissionMode"] != "auto" {
            self.notice(
                NoticeKind::Other,
                "Claude Code's auto mode is not available for this lesson, so you are asked before the tutor uses a tool.",
            );
        }
        let plugin_missing = named(&init["plugins"], "magnesium").is_none();
        self.emit(AgentEvent::Ready {
            session_id: init["session_id"].as_str().unwrap_or_default().to_owned(),
            problems: init_problems(init, plugin_missing),
            plugin_missing,
            model,
        });
    }

    fn on_hook(&self, hook: &Value) {
        let failed =
            hook["outcome"] == "error" || hook["exit_code"].as_i64().is_some_and(|code| code != 0);
        if hook["hook_event"] != "SessionStart" || !failed {
            return;
        }
        let said = hook["stderr"].as_str().unwrap_or_default();
        let why = said
            .lines()
            .find(|line| !line.trim().is_empty())
            .unwrap_or("it gave no reason");
        self.notice(
            NoticeKind::Other,
            format!(
                "A session-start hook failed ({}). If it is Magnesium's, the tutor has lost its rules. In a terminal, run: magnesium info",
                clip(why, 160)
            ),
        );
    }

    fn on_retry(&self, retry: &Value) {
        match retry["error"].as_str().unwrap_or_default() {
            "authentication_failed" | "oauth_org_not_allowed" => {
                self.notice(NoticeKind::SignIn, SIGN_IN);
            }
            "rate_limit" => self.notice(
                NoticeKind::UsageLimit,
                "Claude Code is at a usage limit and is waiting to try again.",
            ),
            "billing_error" | "account_on_hold" => self.notice(NoticeKind::SignIn, BILLING),
            _ => {
                let attempt = retry["attempt"].as_i64().unwrap_or(1);
                self.notice(
                    NoticeKind::Retry,
                    format!("The connection dropped. Trying again, attempt {attempt}."),
                );
            }
        }
    }

    fn on_rate_limit(&self, limit: &Value) {
        let overage = limit["overageStatus"].as_str().unwrap_or_default();
        if limit["status"] != "rejected" || overage.starts_with("allowed") {
            return;
        }
        let resets = limit["resetsAt"]
            .as_i64()
            .and_then(|seconds| chrono::DateTime::from_timestamp(seconds, 0))
            .map(|utc| {
                utc.with_timezone(&chrono::Local)
                    .format(" It resets at %H:%M on %a %-d %b.")
                    .to_string()
            })
            .unwrap_or_default();
        self.notice(
            NoticeKind::UsageLimit,
            format!("You reached your Claude usage limit.{resets}"),
        );
    }

    fn on_stream(self: &Arc<Self>, event: &Value) {
        match event["type"].as_str().unwrap_or_default() {
            "message_start" => {
                self.on_prompt_taken();
                let before = {
                    let mut state = self.state();
                    state.pause_works |= state.pause == Pause::GoingOn;
                    state.pause = Pause::No;
                    state.writing = true;
                    if state.background == Background::NoticeJoins {
                        state.background = Background::Quiet;
                    }
                    std::mem::replace(&mut state.turn, Turn::Running)
                };
                if before != Turn::Running {
                    self.emit(AgentEvent::TurnStarted);
                }
                self.send_what_waited();
            }
            "message_stop" => {
                self.state().writing = false;
                self.watch_the_pause();
            }
            "content_block_start" => {
                let block = &event["content_block"];
                match block["type"].as_str().unwrap_or_default() {
                    "tool_use" => self.working(doing(block, &self.folder)),
                    "thinking" | "redacted_thinking" => self.working(Some("thinking".into())),
                    "text" if self.state().said == Said::Half => self.emit(AgentEvent::TextDropped),
                    _ => {}
                }
            }
            "content_block_delta" => {
                let text = event["delta"]["text"].as_str().unwrap_or_default();
                if !text.is_empty() {
                    self.state().said = Said::Half;
                    let text = text.to_owned();
                    self.emit(AgentEvent::TextDelta { text });
                }
            }
            _ => {}
        }
    }

    fn working(&self, doing: Option<String>) {
        self.emit(AgentEvent::Working { doing });
    }

    fn on_assistant(&self, value: &Value) {
        let code = value["error"].as_str();
        if code.is_some() || value["is_api_error_message"] == true {
            self.state().failed_code = code.map(str::to_owned);
            return;
        }
        for block in value["message"]["content"].as_array().into_iter().flatten() {
            match block["type"].as_str().unwrap_or_default() {
                "text" => {
                    let text = block["text"].as_str().unwrap_or_default().to_owned();
                    if !matches!(text.trim(), "" | RECORDED) {
                        self.state().said = Said::Whole;
                        self.emit(AgentEvent::TextDone { text });
                    }
                }
                "tool_use" => {
                    let own = block["name"]
                        .as_str()
                        .and_then(|name| name.strip_prefix(OWN_TOOL));
                    {
                        let mut state = self.state();
                        state.unopened &= !matches!(own, Some(TURN | "context"));
                        if let Some(id) = block["id"].as_str() {
                            state.calls.insert(id.to_owned(), own == Some(TURN));
                        }
                    }
                    self.working(doing(block, &self.folder));
                }
                _ => {}
            }
        }
    }

    fn on_tool_results(self: &Arc<Self>, value: &Value) {
        let parts = value["message"]["content"].as_array().into_iter().flatten();
        let results: Vec<Value> = {
            let mut state = self.state();
            state.before_the_line = value["uuid"].as_str().map(str::to_owned);
            if state.background == Background::NoticeWaits {
                state.background = Background::NoticeJoins;
            }
            let calls = &mut state.calls;
            parts
                .filter(|part| part["type"] == "tool_result")
                .filter(|part| {
                    part["tool_use_id"]
                        .as_str()
                        .and_then(|id| calls.remove(id))
                        .unwrap_or_default()
                })
                .flat_map(|part| tool_values(&part["content"]))
                .collect()
        };
        self.watch_the_pause();
        if !results.is_empty() {
            let any = |said: fn(&Value) -> bool| results.iter().any(said);
            self.emit(AgentEvent::RecordWritten {
                marks: any(|it| it["recorded"].is_array() || it["corrected"].is_array()),
                sitting_ended: any(|it| it["sitting_ended"].is_string()),
            });
        }
        if let Some(helpers) = &self.helpers {
            for result in &results {
                let lesson = Arc::clone(self);
                helpers.after_turn(result, move |report| {
                    lesson.say(&report).map_err(|_| report)
                });
            }
        }
    }

    fn tell_what_was_unheard(&self) {
        if let Some(helpers) = &self.helpers {
            lock(&helpers.course.unheard).retain(|report| self.say(report).is_err());
        }
    }

    fn pause_no_more(&self) {
        self.no_pauses.store(true, Ordering::SeqCst);
    }

    fn pause_before_the_reply(&self) -> Value {
        let mut state = self.state();
        let nothing_waits = state.untaken.is_empty() && state.background == Background::Quiet;
        let fits = state.said == Said::Nothing && nothing_waits;
        if state.pause == Pause::No && fits && !self.no_pauses.load(Ordering::SeqCst) {
            state.pause = Pause::Asked;
        }
        if state.pause == Pause::Asked {
            json!({"continue": false, "stopReason": PAUSED})
        } else {
            json!({})
        }
    }

    fn later(self: &Arc<Self>, wait: Duration, then: impl FnOnce(&Arc<Self>) + Send + 'static) {
        let shared = Arc::clone(self);
        thread::spawn(move || {
            thread::sleep(wait);
            then(&shared);
        });
    }

    fn watch_the_pause(self: &Arc<Self>) {
        if self.state().pause_is_due() {
            self.later(ASK_LIMIT, |shared| {
                if shared.state().pause_is_due() {
                    shared.signal("KILL");
                }
            });
        }
    }

    fn goes_on_after(self: &Arc<Self>, result: &Value) -> bool {
        let mut state = self.state();
        match state.pause {
            Pause::Asked if !state.interrupting => {
                state.pause = Pause::Closed;
                state.said = Said::Whole;
                let works = state.pause_works;
                drop(state);
                let _ = self.write(&tutor_message(RECORDED));
                if works {
                    self.go_on();
                } else {
                    self.later(TIME_TO_OBJECT, |shared| shared.go_on());
                }
            }
            Pause::Closed | Pause::ToldToGoOn(_) if !state.started_over => {
                drop(state);
                self.pause_no_more();
                self.go_on();
            }
            Pause::GoingOn if result["api_error_status"] == 400 && !state.started_over => {
                drop(state);
                self.signal("KILL");
            }
            _ => return false,
        }
        true
    }

    fn go_on(self: &Arc<Self>) {
        let told = Pause::ToldToGoOn(Instant::now());
        let mut state = self.state();
        if state.pause != Pause::Closed {
            return;
        }
        if state.interrupting {
            drop(state);
            return self.stopped_in_the_pause();
        }
        state.pause = told;
        drop(state);
        let _ = self.write(&user_message(GO_ON));
        self.later(ASK_LIMIT, move |shared| {
            if shared.state().pause == told {
                shared.signal("KILL");
            }
        });
    }

    fn on_prompt_taken(&self) {
        let (paused, interrupting) = {
            let mut state = self.state();
            let paused = state.pause;
            state.pause = match paused {
                Pause::Closed => Pause::No,
                Pause::ToldToGoOn(_) => Pause::GoingOn,
                other => other,
            };
            (paused, state.interrupting)
        };
        if paused == Pause::Closed {
            self.pause_no_more();
        }
        if interrupting && matches!(paused, Pause::Closed | Pause::ToldToGoOn(_)) {
            let _ = self.interrupt();
        }
    }

    fn stopped_in_the_pause(self: &Arc<Self>) {
        self.state().pause = Pause::No;
        self.on_result(&json!({"subtype": "success"}));
    }

    fn send_what_waited(&self) {
        let waiting = std::mem::take(&mut self.state().waiting);
        for text in waiting {
            let _ = self.say(&text);
        }
    }

    fn on_result(self: &Arc<Self>, result: &Value) {
        if self.goes_on_after(result) {
            return;
        }
        let failed = result["is_error"] == true || result["subtype"] != "success";
        let (interrupted, trouble, unopened) = {
            let mut state = self.state();
            state.turn = Turn::Idle;
            state.said = Said::Nothing;
            state.pause = Pause::No;
            state.calls.clear();
            state.pending.clear();
            let code = state.failed_code.take().unwrap_or_default();
            let interrupted = std::mem::take(&mut state.interrupting);
            let unopened = !failed && !interrupted && std::mem::take(&mut state.unopened);
            (
                interrupted,
                failed.then(|| trouble(result, &code, &state.models)),
                unopened.then(|| unopened_notice(&state)),
            )
        };
        let ok = trouble.is_none() || interrupted;
        let error = match trouble.filter(|_| !interrupted) {
            Some(Trouble::Notice(kind, text)) => {
                self.notice(kind, text);
                None
            }
            Some(Trouble::Error(text)) => Some(text),
            None => None,
        };
        self.emit(AgentEvent::TurnEnded {
            ok,
            interrupted,
            error,
        });
        if let Some((kind, text)) = unopened {
            self.notice(kind, text);
        }
        self.send_what_waited();
        if ok && !interrupted {
            self.tell_what_was_unheard();
        }
    }

    fn on_control_request(&self, value: &Value) {
        let Some(id) = value["request_id"].as_str() else {
            return;
        };
        let request = &value["request"];
        if request["subtype"] == "hook_callback" {
            let _ = self.respond(id, self.pause_before_the_reply());
            return;
        }
        if request["subtype"] != "can_use_tool" {
            let _ = self.write(&json!({
                "type": "control_response",
                "response": {
                    "subtype": "error",
                    "request_id": id,
                    "error": "the Magnesium window does not handle this request",
                },
            }));
            return;
        }
        let tool = request["tool_name"].as_str().unwrap_or_default();
        let input = request["input"].clone();
        let id = id.to_owned();
        if tool == "AskUserQuestion" {
            let questions = questions_in(&input);
            if questions.is_empty() {
                let _ = self.respond(
                    &id,
                    json!({"behavior": "deny", "message": "The question had no text. Ask it in your reply."}),
                );
                return;
            }
            let waiting = Pending::Question { input };
            self.state().pending.insert(id.clone(), waiting);
            self.emit(AgentEvent::Question { id, questions });
            return;
        }
        let grant = asks::grant(request, &self.folder);
        let (always, rules) = grant.map(|grant| (grant.label, grant.rules)).unzip();
        let rules: Vec<Value> = rules.unwrap_or_default();
        let given = Value::from(rules.clone()).to_string();
        let carried = {
            let mut state = self.state();
            let carried = state.carried.remove(&given);
            if carried {
                state.granted.insert(given);
            }
            carried
        };
        if carried {
            let _ = self.respond(&id, allowed(&input, &rules));
            return;
        }
        let ask = asks::describe(tool, &input, request, &self.folder);
        let waiting = Pending::Permission { input, rules };
        self.state().pending.insert(id.clone(), waiting);
        self.emit(AgentEvent::Permission {
            id,
            title: ask.title,
            detail: ask.detail,
            exact: ask.exact,
            always,
        });
    }

    fn on_control_response(&self, response: &Value) {
        let id = response["request_id"].as_str().unwrap_or_default();
        let asked = lock(&self.asked).remove(id);
        if let Some(reply) = asked {
            reply(if response["subtype"] == "success" {
                Ok(response["response"].clone())
            } else {
                Err(clip(
                    response["error"].as_str().unwrap_or("it refused"),
                    300,
                ))
            });
        }
    }
}

fn allowed(input: &Value, rules: &[Value]) -> Value {
    if rules.is_empty() {
        json!({"behavior": "allow", "updatedInput": input})
    } else {
        json!({"behavior": "allow", "updatedInput": input, "updatedPermissions": rules})
    }
}

fn questions_in(input: &Value) -> Vec<Question> {
    input["questions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|question| serde_json::from_value::<Question>(question.clone()).ok())
        .filter(|question| !question.question.trim().is_empty())
        .collect()
}

fn tool_values(content: &Value) -> Vec<Value> {
    match content {
        Value::String(text) => serde_json::from_str(text).into_iter().collect(),
        Value::Array(parts) => parts
            .iter()
            .flat_map(|part| tool_values(&part["text"]))
            .collect(),
        _ => Vec::new(),
    }
}

fn named<'a>(list: &'a Value, name: &str) -> Option<&'a Value> {
    list.as_array()?.iter().find(|each| each["name"] == name)
}

fn init_problems(init: &Value, plugin_missing: bool) -> Vec<String> {
    let mut problems = Vec::new();
    if plugin_missing {
        problems.push(
            "The Magnesium plugin did not load, so this would be a plain chat with no teaching rules. In a terminal, in this folder, run: magnesium init"
                .to_owned(),
        );
        for error in init["plugin_errors"].as_array().into_iter().flatten() {
            if error.to_string().contains("magnesium") {
                let message = error["message"].as_str().unwrap_or("it failed to load");
                problems.push(format!(
                    "The Magnesium plugin reported: {}",
                    clip(message, 200)
                ));
            }
        }
    }
    let server = named(&init["mcp_servers"], OWN_SERVER);
    let trouble = match server.and_then(|server| server["status"].as_str()) {
        Some("connected" | "pending") => return problems,
        Some(status) => format!("is {status}"),
        None if plugin_missing => return problems,
        None => "did not start".to_owned(),
    };
    problems.push(format!(
        "Magnesium's tool server {trouble}, so the tutor cannot read or save your record. In a terminal, run: magnesium info"
    ));
    problems
}

fn unopened_notice(state: &State) -> (NoticeKind, String) {
    let unopened =
        "This lesson started without opening your record, so its answers may not be marked.";
    if let Some(effort) = &state.effort {
        let effort = match effort.as_str() {
            "xhigh" => "extra high",
            other => other,
        };
        return (
            NoticeKind::RecordUnopenedAtEffort,
            format!("{unopened} It ran at {effort} effort."),
        );
    }
    let id = state.model.as_deref().unwrap_or_default();
    let name = models::find(&state.models, id).map_or(id, |row| &row.name);
    (
        NoticeKind::RecordUnopened,
        format!("{unopened} It ran on {name} at Claude Code’s usual effort."),
    )
}

enum Trouble {
    Notice(NoticeKind, String),
    Error(String),
}

fn trouble(result: &Value, code: &str, models: &[ModelOption]) -> Trouble {
    let said = what_went_wrong(result);
    let (kind, text) = if result["api_error_status"] == 401 || looks_signed_out(&said) {
        (NoticeKind::SignIn, SIGN_IN.to_owned())
    } else if code == "rate_limit" || looks_like_a_limit(&said) {
        (NoticeKind::UsageLimit, limit_words(&said))
    } else {
        match code {
            "model_not_found" => (
                NoticeKind::ModelUnavailable,
                unavailable_words(&said, models),
            ),
            "overloaded" | "server_error" => (
                NoticeKind::Turn,
                "Claude couldn’t answer just now. Send your message again in a moment.".into(),
            ),
            "billing_error" | "account_on_hold" => (NoticeKind::SignIn, BILLING.into()),
            "authentication_failed" | "verification_required" | "oauth_org_not_allowed" => {
                (NoticeKind::SignIn, SIGN_IN.into())
            }
            _ if result["subtype"] == "error_max_turns" => {
                return Trouble::Error(
                    "The tutor ran out of steps for one reply. Send your message again.".into(),
                );
            }
            _ if said.is_empty() => {
                return Trouble::Error(
                    "The reply ended with an error. Send your message again.".into(),
                );
            }
            _ => return Trouble::Error(clip(&said, 300)),
        }
    };
    Trouble::Notice(kind, text)
}

fn unavailable_words(said: &str, models: &[ModelOption]) -> String {
    let name = said
        .split_once("model (")
        .and_then(|(_, rest)| rest.split_once(')'))
        .and_then(|(id, _)| models::find(models, id.trim()))
        .map_or("This session’s model", |row| &row.name);
    format!("{name} isn’t available to you. Pick another model, then send your message again.")
}

fn looks_signed_out(text: &str) -> bool {
    let text = text.to_ascii_lowercase();
    [
        "/login",
        "invalid api key",
        "not logged in",
        "authentication_error",
        "oauth token",
        "failed to authenticate",
        "oauth session",
    ]
    .iter()
    .any(|sign| text.contains(sign))
}

fn looks_like_a_limit(text: &str) -> bool {
    let text = text.to_ascii_lowercase();
    [
        "usage limit",
        "rate limit",
        "limit reached",
        "hit your limit",
        "credit balance",
    ]
    .iter()
    .any(|sign| text.contains(sign))
}

fn limit_words(said: &str) -> String {
    let lower = said.to_ascii_lowercase();
    let next = if lower.contains("credit balance") {
        "Fix it in a terminal, then send your message again."
    } else if lower.contains("reset") {
        "Send your message again once it resets."
    } else {
        "Send your message again later."
    };
    let said = match said {
        "" => "You reached your Claude usage limit.".to_owned(),
        said => clip(said, 200),
    };
    let stop = if said.ends_with(['.', '!', '?']) {
        ""
    } else {
        "."
    };
    format!("{said}{stop} {next}")
}

pub(crate) fn what_went_wrong(result: &Value) -> String {
    let said = result["result"].as_str().unwrap_or_default().trim();
    if !said.is_empty() {
        return said.to_owned();
    }
    result["errors"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|error| !error.starts_with("[ede_diagnostic]"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn doing(call: &Value, folder: &Path) -> Option<String> {
    let input = &call["input"];
    let with_file = |verb: &str, alone: &str| {
        let path = input["file_path"].as_str().unwrap_or_default();
        match file_words(Path::new(path), folder) {
            Some(name) => format!("{verb} {name}"),
            None => alone.to_owned(),
        }
    };
    let tool = call["name"].as_str()?;
    if let Some(words) = asks::own_tool(tool) {
        let (first, rest) = words.split_at(1);
        return Some(first.to_ascii_lowercase() + rest);
    }
    let command = input["command"].as_str().unwrap_or_default();
    Some(match tool {
        "Write" | "Edit" => with_file("writing", "writing a file"),
        "Read" => with_file("reading", "reading"),
        "Grep" | "Glob" => "looking through your files".into(),
        "WebSearch" => "searching the web".into(),
        "WebFetch" => "reading a web page".into(),
        "Bash" if command.contains("build.sh") => "building the papers".into(),
        _ => return None,
    })
}

fn file_words(path: &Path, folder: &Path) -> Option<String> {
    let relative = asks::inside(path, folder).filter(|_| path.file_name().is_some())?;
    let hidden = |part: &OsStr| part.to_string_lossy().starts_with('.');
    if relative.iter().any(hidden) {
        return None;
    }
    let stem = relative.file_stem()?.to_string_lossy();
    let words = stem
        .split(|c: char| "-_.".contains(c) || c.is_whitespace())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    (1..=60).contains(&words.len()).then_some(words)
}

pub struct Conversation {
    shared: Arc<Shared>,
}

impl Conversation {
    pub fn send(&self, text: &str) -> Result<(), String> {
        self.shared.say(text)
    }

    pub fn interrupt(&self) -> Result<(), String> {
        let (mine, pause) = {
            let mut state = self.shared.state();
            if state.turn == Turn::Idle {
                return Ok(());
            }
            state.interrupting = true;
            state.interrupts += 1;
            (state.interrupts, state.pause)
        };
        let between = matches!(pause, Pause::Closed | Pause::ToldToGoOn(_));
        if !between && let Err(why) = self.shared.interrupt() {
            self.shared.state().interrupting = false;
            return Err(why);
        }
        let shared = Arc::clone(&self.shared);
        thread::spawn(move || {
            for signal in ["INT", "TERM"] {
                thread::sleep(Duration::from_secs(8));
                let state = shared.state();
                let still_waiting =
                    state.interrupts == mine && state.interrupting && state.turn != Turn::Idle;
                drop(state);
                if !still_waiting {
                    return;
                }
                shared.signal(signal);
            }
        });
        Ok(())
    }

    pub fn decide(&self, id: &str, decision: Decision) -> Result<(), String> {
        let mut state = self.shared.state();
        let Some(Pending::Permission { input, rules }) = state.pending.remove(id) else {
            return Err("That request is no longer waiting.".to_owned());
        };
        let always = decision == Decision::AllowAlways && !rules.is_empty();
        if always && rules.iter().all(|rule| rule["destination"] == "session") {
            state.granted.insert(Value::from(rules.clone()).to_string());
        }
        drop(state);
        let response = match decision {
            Decision::Refuse => json!({
                "behavior": "deny",
                "message": "The learner refused this. Carry on without it, or say why it is needed.",
            }),
            Decision::AllowOnce => allowed(&input, &[]),
            Decision::AllowAlways => allowed(&input, &rules),
        };
        self.shared.respond(id, response)
    }

    pub fn answer(&self, id: &str, answers: &[Answer]) -> Result<(), String> {
        let waiting = self.shared.state().pending.remove(id);
        let Some(Pending::Question { mut input }) = waiting else {
            return Err("That question is no longer waiting.".to_owned());
        };
        input["answers"] = answers
            .iter()
            .map(|answer| (answer.question.clone(), answer.chosen.join(", ").into()))
            .collect::<serde_json::Map<_, _>>()
            .into();
        self.shared.respond(id, allowed(&input, &[]))
    }

    pub fn change_model(&self, model: &str, effort: Option<&str>) -> Result<Applied, String> {
        let shared = &self.shared;
        let ask = |what: &str, request: Value| {
            shared
                .ask(request)
                .map_err(|why| format!("Claude Code did not change the {what}: {why}."))
        };
        ask("model", json!({"subtype": "set_model", "model": model}))?;
        ask(
            "effort",
            json!({"subtype": "apply_flag_settings", "settings": {"effortLevel": effort}}),
        )?;
        let now = shared.applied()?;
        if let Some(wanted) = effort.filter(|wanted| now.effort.as_deref() != Some(*wanted)) {
            return Err(format!(
                "Claude Code runs this session at {}, not {wanted}.",
                now.effort.as_deref().unwrap_or("no effort level")
            ));
        }
        let mut state = shared.state();
        state.model = Some(now.model.clone());
        state.effort = effort.map(str::to_owned);
        drop(state);
        if let Some(helpers) = &shared.helpers {
            *lock(&helpers.pick) = Picked {
                model: Some(model.to_owned()),
                effort: effort.map(str::to_owned),
            };
        }
        Ok(now)
    }

    pub fn applied(&self) -> Result<Applied, String> {
        self.shared.applied()
    }

    pub fn set_permissions(&self, permissions: Permissions) -> Result<(), String> {
        let mode = match permissions {
            Permissions::Auto => "auto",
            Permissions::Ask => "default",
        };
        self.shared
            .ask(json!({"subtype": "set_permission_mode", "mode": mode}))
            .map_err(|why| format!("Claude Code did not change who decides: {why}."))?;
        self.shared.state().permissions = permissions;
        Ok(())
    }

    pub fn at_work(&self) -> bool {
        let state = self.shared.state();
        let working = state.turn != Turn::Idle || !state.pending.is_empty();
        working || self.shared.helpers.as_ref().is_some_and(Helpers::planning)
    }

    pub fn allowed(&self) -> HashSet<String> {
        let state = self.shared.state();
        state.carried.union(&state.granted).cloned().collect()
    }

    pub fn close(&self) {
        let working = {
            let mut state = self.shared.state();
            if std::mem::replace(&mut state.closing, true) {
                return;
            }
            state.interrupting |= state.turn != Turn::Idle;
            state.turn != Turn::Idle
        };
        if working {
            let _ = self.shared.interrupt();
        }
        *lock(&self.shared.stdin) = None;
        let shared = Arc::clone(&self.shared);
        thread::spawn(move || {
            thread::sleep(Duration::from_secs(6));
            shared.signal("TERM");
            thread::sleep(Duration::from_secs(5));
            shared.signal("KILL");
        });
    }
}

impl Drop for Conversation {
    fn drop(&mut self) {
        self.close();
    }
}
