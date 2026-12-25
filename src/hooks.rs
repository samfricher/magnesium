use std::io::{Read, Write, stdin, stdout};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::adapter::host::{self, HostIdentity};
use crate::adapter::native_capture::{event_key, from_claude_code};
use crate::diagnostics::record_hook_error;
use crate::workspace::Workspace;

mod notices;

const MAX_INPUT_BYTES: u64 = 4 * 1024 * 1024;
const FROM_CLAUDE_CODE: &str = "Magnesium: Claude Code sent this prompt, not the learner. It is not a learner message, and Magnesium recorded nothing for it.";

#[derive(Deserialize)]
struct Input {
    session_id: String,
    transcript_path: Option<PathBuf>,
    cwd: PathBuf,
    #[serde(flatten)]
    event: Event,
}

const NOT_KEPT: &str = "Magnesium. This message could not be kept. If a lesson is active or it is about studying, call turn before you reply, with learner_text set to the learner's exact words.";

#[derive(Deserialize)]
#[serde(tag = "hook_event_name")]
enum Event {
    SessionStart,
    UserPromptSubmit {
        prompt: String,
        prompt_id: Option<String>,
    },
    Stop {
        prompt_id: String,
        last_assistant_message: Option<String>,
    },
    SessionEnd {
        reason: String,
    },
}

impl Event {
    const fn name(&self) -> &'static str {
        match self {
            Self::SessionStart => "SessionStart",
            Self::UserPromptSubmit { .. } => "UserPromptSubmit",
            Self::Stop { .. } => "Stop",
            Self::SessionEnd { .. } => "SessionEnd",
        }
    }

    const fn waits_for_locks(&self) -> Duration {
        match self {
            Self::SessionEnd { .. } => Duration::from_secs(1),
            _ => Duration::from_secs(5),
        }
    }
}

pub(crate) fn run() -> ExitCode {
    let Some(input) = read_input() else {
        if let Ok(Some(workspace)) = Workspace::here() {
            record_hook_error(&workspace, "hook", "InputReadDecode");
        }
        return ExitCode::SUCCESS;
    };
    crate::locks::wait_at_most(input.event.waits_for_locks());
    match Workspace::discover(&input.cwd) {
        Ok(Some(workspace)) => match handle(&input, &workspace) {
            Ok(Some(output)) => {
                let _ = write!(stdout(), "{output}");
            }
            Ok(None) => {}
            Err(error) => record_hook_error(
                &workspace,
                input.event.name(),
                &format!("HookProcessing: {error}"),
            ),
        },
        Ok(None) => {}
        Err(error) => {
            if let Ok(Some(workspace)) = Workspace::here() {
                let failure = format!("WorkspaceDiscovery: {error}");
                record_hook_error(&workspace, input.event.name(), &failure);
            }
        }
    }
    ExitCode::SUCCESS
}

fn read_input() -> Option<Input> {
    let mut bytes = Vec::new();
    stdin()
        .take(MAX_INPUT_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX_INPUT_BYTES {
        return None;
    }
    serde_json::from_slice(&bytes).ok()
}

fn handle(input: &Input, workspace: &Workspace) -> Result<Option<Value>, String> {
    let _once = crate::record::OpenedOnce::begin();
    let host = HostIdentity::new(&input.session_id)?.in_this_process();
    let session = host.stored_session_id();
    match &input.event {
        Event::SessionStart => host::unmark(workspace, &session, host::ENDED)?,
        Event::SessionEnd { reason } => {
            if matches!(reason.as_str(), "clear" | "resume") {
                host::mark(workspace, &session, host::ENDED, "")?;
            }
            return Ok(None);
        }
        _ => {}
    }
    if !host::session_on(workspace, &session)? {
        match &input.event {
            Event::UserPromptSubmit { prompt, .. } if host::turns_on(prompt) => {
                host::mark(workspace, &session, host::ON, "")?;
            }
            _ => return Ok(None),
        }
    }
    let transcript = input.transcript_path.as_deref();
    let notice = match &input.event {
        Event::SessionStart => notices::session_start(workspace, &host)?,
        Event::UserPromptSubmit { prompt, prompt_id } => {
            let told = prompted(workspace, &host, transcript, prompt, prompt_id.as_deref());
            told.unwrap_or_else(|_| {
                record_hook_error(workspace, input.event.name(), "PromptNotKept");
                NOT_KEPT.to_owned()
            })
        }
        Event::Stop {
            prompt_id,
            last_assistant_message: last,
        } => return stopped(workspace, &host, transcript, prompt_id, last.as_deref()).map(Some),
        Event::SessionEnd { .. } => return Ok(None),
    };
    Ok(Some(json!({
        "hookSpecificOutput": {
            "hookEventName": input.event.name(),
            "additionalContext": notice,
        }
    })))
}

fn prompted(
    workspace: &Workspace,
    host: &HostIdentity,
    transcript: Option<&Path>,
    prompt: &str,
    prompt_id: Option<&str>,
) -> Result<String, String> {
    if let Some(transcript) = transcript {
        keep_replies_cut_short(workspace, host, transcript, prompt_id)?;
    }
    if from_claude_code(prompt) {
        return Ok(FROM_CLAUDE_CODE.to_owned());
    }
    if host::turns_on(prompt) {
        crate::record::open_lesson(workspace, &host.context())?;
    }
    let turn = match prompt_id {
        Some(id) => host.stored_turn_id(id)?,
        None => crate::ids::new_id("prompt")?,
    };
    notices::prompt(workspace, host, &turn, prompt)
}

fn keep_replies_cut_short(
    workspace: &Workspace,
    host: &HostIdentity,
    transcript: &Path,
    prompt_id: Option<&str>,
) -> Result<(), String> {
    let unkept = crate::asides::said_to_earlier_prompts(transcript, prompt_id)
        .into_iter()
        .map(|said| {
            let turn = host.stored_turn_id(&said.prompt)?;
            Ok(crate::record::CutShort {
                answers: event_key(&turn),
                turn,
                said,
            })
        })
        .collect::<Result<_, String>>()?;
    crate::record::keep_replies_cut_short(workspace, &host.context(), unkept)
}

fn stopped(
    workspace: &Workspace,
    host: &HostIdentity,
    transcript: Option<&Path>,
    prompt_id: &str,
    last: Option<&str>,
) -> Result<Value, String> {
    let context = host.context();
    let turn = host.stored_turn_id(prompt_id)?;
    if let Some(last) = last {
        crate::record::keep_reply(workspace, &context, &turn, last)?;
    }
    if let Some(earlier) =
        transcript.and_then(|path| crate::asides::said_before(path, prompt_id, last))
    {
        crate::record::keep_aside(workspace, &context, &turn, &earlier)?;
    }
    Ok(
        match crate::closing::stop_hook_lines(workspace, &context.host_thread_id) {
            Some(lines) => json!({"systemMessage": lines}),
            None => json!({}),
        },
    )
}
