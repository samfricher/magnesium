use std::path::Path;
use std::process::ExitCode;
use std::sync::OnceLock;

use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::message::{HostContext, Origin};
use crate::workspace::{Workspace, instructions};

pub(crate) mod helpers;
pub(crate) mod host;
pub(crate) mod native_capture;
pub(crate) mod search;
pub(crate) mod sources;
pub(crate) mod types;

pub(crate) use search::handle_search;
pub(crate) use sources::handle_sources;
pub(crate) use types::*;

pub(crate) const OFF: &str = "Magnesium is off in this session, so nothing here is kept. Tell the user: to study with Magnesium, type /magnesium:learn or /magnesium:papers.";
const CHANGED: &str = "conversation_changed: this Claude Code conversation was cleared or switched after Magnesium's tool connection started, so Magnesium will not read or record learner state for it. Start a new Claude Code session, or resume this conversation, to continue the lesson.";

#[derive(serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
pub(crate) struct InstructionRequest {
    pub stage: instructions::InstructionStage,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Say {
    pub reply: String,
}

const RECORD_IT: &str = "The learner has this, but their message is not in the record yet. Call turn for it now, which ends your message. If you have more to say, add a say with only the rest after that turn, in the same step.";

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    crate::workspace::hex(&Sha256::digest(bytes))
}

pub(crate) enum Refusal {
    Off,
    Failed(String),
}

impl From<String> for Refusal {
    fn from(error: String) -> Self {
        Self::Failed(error)
    }
}

pub(crate) fn gate(workspace: Option<&Workspace>, operation: &str) -> Result<HostContext, Refusal> {
    let host = host::process_host_identity().map(|host| host.context());
    if let Some(workspace) = workspace {
        let started_on = host::started_on();
        let session = host.as_ref().map(|host| host.host_thread_id.as_str());
        if (!started_on || matches!(operation, "turn" | "record"))
            && let Some(session) = session
            && host::marked(workspace, session, host::ENDED)?
        {
            return Err(Refusal::Failed(CHANGED.to_owned()));
        }
        if !started_on
            && session.is_none_or(|session| host::session_on(workspace, session) != Ok(true))
        {
            return Err(Refusal::Off);
        }
    }
    Ok(host.unwrap_or_else(without_a_conversation))
}

pub(crate) fn read<T: DeserializeOwned>(request: Value, shape: &str) -> Result<T, String> {
    serde_json::from_value(request).map_err(|error| format!("{error}{shape}"))
}

pub(crate) fn dispatch(
    cwd: &Path,
    operation: &str,
    request: Value,
    host: &HostContext,
) -> Result<Value, String> {
    match operation {
        "context" => {
            let request: InstructionRequest = read(
                request,
                r#". context loads instructions: {"stage":"lesson"|"window"|"planning"}"#,
            )?;
            Ok(match Workspace::discover(cwd).map_err(|e| e.to_string())? {
                Some(_) => instructions::load(request.stage),
                None => {
                    json!({"status":"unavailable","error":{"code":"inactive_workspace"}})
                }
            })
        }
        "search_sources" => handle_search(cwd, &read(request, "")?),
        "sources" => handle_sources(cwd, &read(request, "")?),
        "course_map" => crate::course_map::handle(cwd, request),
        "turn" => crate::record::handle_turn(
            cwd,
            host,
            read(
                request,
                r#". turn takes {"message": "answer" | "question" | "explain" | "talk", "answers": [{...}], "reply": {...}}"#,
            )?,
        ),
        "say" if crate::mcp::catalog::window_surface() => {
            let said: Say = read(request, r#". say takes {"reply": "..."}"#)?;
            if said.reply.trim().is_empty() {
                return Err("the reply is empty".to_owned());
            }
            let workspace = Workspace::discover(cwd).map_err(|e| e.to_string())?;
            let waits =
                workspace.is_some_and(|it| crate::record::unrecorded(&it, host) == Ok(true));
            Ok(match waits {
                true => json!({"shown": true, "next": RECORD_IT}),
                false => json!({"shown": true}),
            })
        }
        "record" => crate::record::handle_record(
            cwd,
            read(
                request,
                r#". record takes {"action": "search" | "read" | "query", ...}"#,
            )?,
        ),
        "compute" => crate::compute::handle(read(
            request,
            r#". compute takes {"code": "<python 3 snippet>"}"#,
        )?),
        _ => Err(format!("unknown tool: {operation}")),
    }
}

fn without_a_conversation() -> HostContext {
    static THREAD: OnceLock<String> = OnceLock::new();
    HostContext {
        host_kind: "tool_only".into(),
        host_thread_id: THREAD
            .get_or_init(|| crate::ids::new_id("tool").expect("host identity entropy"))
            .clone(),
    }
}

pub(crate) fn start_with_ticket(
    workspace: &Workspace,
    conn: &rusqlite::Connection,
    host: &HostContext,
    ticket: &str,
    text: &str,
    now_ms: i64,
) -> Result<String, String> {
    let message = native_capture::verify(workspace, host, ticket, text)?;
    let event =
        crate::record::log::capture_opening(conn, host, &message, Origin::HostObserved, now_ms)?;
    let _ = host::unmark(workspace, &host.host_thread_id, host::TICKET);
    Ok(event)
}

pub(crate) fn run_cli_call(operation: &str) -> ExitCode {
    match cli_call(operation) {
        Ok(value) => {
            println!("{value}");
            return ExitCode::SUCCESS;
        }
        Err(Refusal::Off) => eprintln!("{OFF}"),
        Err(Refusal::Failed(error)) => {
            eprintln!("adapter operation `{operation}` failed: {error}");
        }
    }
    ExitCode::FAILURE
}

fn cli_call(operation: &str) -> Result<Value, Refusal> {
    let request = std::io::read_to_string(std::io::stdin())
        .map_err(|error| error.to_string())
        .and_then(|text| serde_json::from_str(&text).map_err(|error| error.to_string()))?;
    let cwd = std::env::current_dir().map_err(|error| error.to_string())?;
    let host = gate(Workspace::discover(&cwd).ok().flatten().as_ref(), operation)?;
    Ok(dispatch(&cwd, operation, request, &host)?)
}
