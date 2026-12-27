use std::io::{Write, stdin, stdout};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::adapter::host::{self, HostIdentity};
use crate::adapter::native_capture::{event_key, from_claude_code, reply_cut_off};
use crate::diagnostics::record_hook_error;
use crate::mcp::catalog::{OWN, window_surface};
use crate::workspace::Workspace;

mod notices;

const FROM_CLAUDE_CODE: &str = "Magnesium: Claude Code sent this prompt, not the learner. It is not a learner message, and Magnesium recorded nothing for it.";

#[derive(Deserialize)]
struct Input {
    session_id: String,
    transcript_path: Option<PathBuf>,
    cwd: PathBuf,
    #[serde(flatten)]
    event: Event,
}

const REPLIED: &str = "The learner has your reply.";
const RECORD_IT: &str = "The learner has read this, but their message is not in the record yet: call turn for it. If this was your whole reply, write nothing after that.";
const NOT_KEPT: &str = "Magnesium. This message could not be kept. If a lesson is active or it is about studying, call turn before you reply, with learner_text set to the learner's exact words.";

#[derive(Deserialize)]
#[serde(tag = "hook_event_name")]
enum Event {
    SessionStart,
    UserPromptSubmit {
        prompt: String,
        prompt_id: Option<String>,
    },
    PostToolBatch {
        prompt_id: String,
        tool_calls: Vec<ToolCall>,
    },
    Stop {
        prompt_id: String,
        last_assistant_message: Option<String>,
    },
    SessionEnd,
}

#[derive(Deserialize)]
struct ToolCall {
    tool_name: String,
    #[serde(default)]
    tool_input: Value,
    #[serde(default)]
    tool_response: Value,
}

impl ToolCall {
    fn worked(&self, own: &[&str]) -> bool {
        let said = self.tool_response[0]["text"].as_str();
        let said = said.or(self.tool_response.as_str()).unwrap_or_default();
        self.tool_name
            .strip_prefix(OWN)
            .is_some_and(|tool| own.contains(&tool))
            && said.starts_with('{')
    }

    fn reply(&self) -> Option<&str> {
        let reply = self.tool_input["reply"].as_str();
        reply.filter(|_| self.worked(&["say"]))
    }
}

impl Event {
    const fn name(&self) -> &'static str {
        match self {
            Self::SessionStart => "SessionStart",
            Self::UserPromptSubmit { .. } => "UserPromptSubmit",
            Self::PostToolBatch { .. } => "PostToolBatch",
            Self::Stop { .. } => "Stop",
            Self::SessionEnd => "SessionEnd",
        }
    }

    const fn waits_for_locks(&self) -> Duration {
        match self {
            Self::SessionEnd => Duration::from_secs(1),
            _ => Duration::from_secs(5),
        }
    }
}

pub(crate) fn run() -> ExitCode {
    let Ok(input) = serde_json::from_reader::<_, Input>(stdin().lock()) else {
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

fn handle(input: &Input, workspace: &Workspace) -> Result<Option<Value>, String> {
    if let Event::PostToolBatch { tool_calls, .. } = &input.event
        && !tool_calls.iter().any(|call| call.reply().is_some())
    {
        return Ok(None);
    }
    let host = HostIdentity::new(&input.session_id)?.in_this_process();
    let session = host.stored_session_id();
    match &input.event {
        Event::SessionStart => host::unmark(workspace, &session, host::ENDED)?,
        Event::SessionEnd => {
            host::mark(workspace, &session, host::ENDED, "")?;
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
        Event::PostToolBatch {
            prompt_id,
            tool_calls,
        } => {
            let turn = host.stored_turn_id(prompt_id)?;
            if crate::record::unrecorded(workspace, &host.context(), &event_key(&turn))? {
                RECORD_IT.to_owned()
            } else if tool_calls.iter().all(|call| call.worked(&["say", "turn"])) {
                let reply = tool_calls.iter().rev().find_map(ToolCall::reply);
                keep_what_was_said(workspace, &host, transcript, prompt_id, reply)?;
                return Ok(Some(json!({"continue": false, "stopReason": REPLIED})));
            } else {
                return Ok(None);
            }
        }
        Event::Stop {
            prompt_id,
            last_assistant_message: last,
        } => return stopped(workspace, &host, transcript, prompt_id, last.as_deref()).map(Some),
        Event::SessionEnd => return Ok(None),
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
    if let Some(words) = reply_cut_off(prompt) {
        crate::record::keep_cut_reply(workspace, &host.context(), &words)?;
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
    let shown = transcript
        .filter(|_| window_surface())
        .and_then(|path| crate::asides::reply_to(path, prompt_id));
    keep_what_was_said(
        workspace,
        host,
        transcript,
        prompt_id,
        shown.as_deref().or(last),
    )?;
    let lesson = host.stored_session_id();
    Ok(match crate::closing::stop_hook_lines(workspace, &lesson) {
        Some(lines) => json!({"systemMessage": lines}),
        None => json!({}),
    })
}

fn keep_what_was_said(
    workspace: &Workspace,
    host: &HostIdentity,
    transcript: Option<&Path>,
    prompt_id: &str,
    reply: Option<&str>,
) -> Result<(), String> {
    let context = host.context();
    let turn = host.stored_turn_id(prompt_id)?;
    if let Some(reply) = reply {
        crate::record::keep_reply(workspace, &context, &turn, reply)?;
    }
    if let Some(rest) =
        transcript.and_then(|path| crate::asides::said_besides(path, prompt_id, reply))
    {
        crate::record::keep_aside(workspace, &context, &turn, &rest)?;
    }
    Ok(())
}
