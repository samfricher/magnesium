use std::io::{Write, stdin, stdout};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::adapter::host::{self, HostIdentity};
use crate::adapter::native_capture::{event_key, from_claude_code, reply_cut_off};
use crate::diagnostics::record_hook_error;
use crate::message::HostContext;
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

const REPLIED: &str = "The learner has the reply.";
const SEND_AGAIN: &str = "The learner has read this reply. A turn call before it was refused and is not recorded: send that record again, corrected and without say, and write nothing else.";
const NOT_KEPT: &str = "Magnesium. This message could not be kept. If a lesson is active or it is about studying, call turn before you reply, with learner_text set to the learner's exact words.";

#[derive(Deserialize)]
#[serde(tag = "hook_event_name")]
enum Event {
    SessionStart,
    UserPromptSubmit {
        prompt: String,
        prompt_id: Option<String>,
    },
    PostToolUse {
        prompt_id: String,
        tool_input: TurnCall,
    },
    PostToolUseFailure {
        prompt_id: String,
        tool_input: TurnCall,
    },
    Stop {
        prompt_id: String,
        last_assistant_message: Option<String>,
    },
    SessionEnd,
}

#[derive(Deserialize)]
struct TurnCall {
    say: Option<String>,
}

impl Event {
    const fn name(&self) -> &'static str {
        match self {
            Self::SessionStart => "SessionStart",
            Self::UserPromptSubmit { .. } => "UserPromptSubmit",
            Self::PostToolUse { .. } => "PostToolUse",
            Self::PostToolUseFailure { .. } => "PostToolUseFailure",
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
        Event::PostToolUse {
            prompt_id,
            tool_input: TurnCall { say },
        } => {
            return turn_called(
                workspace,
                &host,
                transcript,
                prompt_id,
                say.as_deref(),
                true,
            );
        }
        Event::PostToolUseFailure {
            prompt_id,
            tool_input: TurnCall { say },
        } => {
            return turn_called(
                workspace,
                &host,
                transcript,
                prompt_id,
                say.as_deref(),
                false,
            );
        }
        Event::Stop {
            prompt_id,
            last_assistant_message: last,
        } => return stopped(workspace, &host, transcript, prompt_id, last.as_deref()).map(Some),
        Event::SessionEnd => return Ok(None),
    };
    Ok(Some(told(input.event.name(), &notice)))
}

fn told(event: &str, notice: &str) -> Value {
    json!({
        "hookSpecificOutput": {
            "hookEventName": event,
            "additionalContext": notice,
        }
    })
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

fn turn_called(
    workspace: &Workspace,
    host: &HostIdentity,
    transcript: Option<&Path>,
    prompt_id: &str,
    say: Option<&str>,
    recorded: bool,
) -> Result<Option<Value>, String> {
    if !crate::mcp::catalog::window_surface() {
        return Ok(None);
    }
    let context = host.context();
    let turn = host.stored_turn_id(prompt_id)?;
    let lesson = &context.host_thread_id;
    let say = say.filter(|say| !say.trim().is_empty());
    let first = say.is_some() && crate::record::link_reply(workspace, &context, &turn)?.is_none();
    if let Some(say) = say {
        crate::record::keep_reply(workspace, &context, &turn, say)?;
    }
    if !recorded {
        host::mark(workspace, lesson, host::REFUSED, &turn)?;
        return Ok(None);
    }
    if first && host::marked_as(workspace, lesson, host::REFUSED, &turn) {
        return Ok(Some(told("PostToolUse", SEND_AGAIN)));
    }
    host::unmark(workspace, lesson, host::REFUSED)?;
    let Some(reply) = crate::record::link_reply(workspace, &context, &turn)? else {
        return Ok(None);
    };
    keep_the_rest(workspace, &context, transcript, prompt_id, &turn, &[&reply])?;
    Ok(Some(json!({"continue": false, "stopReason": REPLIED})))
}

fn keep_the_rest(
    workspace: &Workspace,
    context: &HostContext,
    transcript: Option<&Path>,
    prompt_id: &str,
    turn: &str,
    kept: &[&str],
) -> Result<(), String> {
    let rest = transcript.and_then(|path| crate::asides::said_besides(path, prompt_id, kept));
    rest.map_or(Ok(()), |rest| {
        crate::record::keep_aside(workspace, context, turn, &rest)
    })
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
    if let Some(last) = last
        && !crate::record::keep_reply(workspace, &context, &turn, last)?
    {
        crate::record::keep_aside(workspace, &context, &turn, last)?;
    }
    let reply = crate::record::link_reply(workspace, &context, &turn)?;
    let kept: Vec<&str> = reply.as_deref().into_iter().chain(last).collect();
    keep_the_rest(workspace, &context, transcript, prompt_id, &turn, &kept)?;
    Ok(
        match crate::closing::stop_hook_lines(workspace, &context.host_thread_id) {
            Some(lines) => json!({"systemMessage": lines}),
            None => json!({}),
        },
    )
}
