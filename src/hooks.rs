use std::io::{Write, stdin, stdout};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::adapter::host::{self, HostIdentity};
use crate::adapter::native_capture::{event_key, from_claude_code, reply_cut_off};
use crate::diagnostics::record_hook_error;
use crate::workspace::Workspace;

pub(crate) mod notices;

const FROM_CLAUDE_CODE: &str = "Magnesium: Claude Code sent this prompt, not the learner. It is not a learner message, and Magnesium recorded nothing for it.";

#[derive(Deserialize)]
struct Input {
    session_id: String,
    transcript_path: Option<PathBuf>,
    cwd: PathBuf,
    agent_id: Option<String>,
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
        #[serde(default)]
        said: Vec<String>,
    },
}

impl Event {
    const fn name(&self) -> &'static str {
        match self {
            Self::SessionStart => "SessionStart",
            Self::UserPromptSubmit { .. } => "UserPromptSubmit",
            Self::Stop { .. } => "Stop",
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
    if input.agent_id.is_some() {
        return ExitCode::SUCCESS;
    }
    crate::locks::wait_at_most(Duration::from_secs(5));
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
    let transcript = input.transcript_path.as_deref();
    let notice = match &input.event {
        Event::SessionStart => {
            host::begins(workspace, &host)?;
            notices::session_start(workspace, &host)?
        }
        Event::UserPromptSubmit { prompt, prompt_id } => {
            prompted(workspace, &host, transcript, prompt, prompt_id.as_deref())
        }
        Event::Stop {
            prompt_id,
            last_assistant_message: last,
            said,
        } => {
            stopped(
                workspace,
                &host,
                transcript,
                prompt_id,
                last.as_deref(),
                said,
            )?;
            return Ok(None);
        }
    };
    Ok(Some(json!({
        "hookSpecificOutput": {
            "hookEventName": input.event.name(),
            "additionalContext": notice,
        }
    })))
}

pub(crate) fn prompted(
    workspace: &Workspace,
    host: &HostIdentity,
    transcript: Option<&Path>,
    prompt: &str,
    prompt_id: Option<&str>,
) -> String {
    keep_prompt(workspace, host, transcript, prompt, prompt_id).unwrap_or_else(|_| {
        record_hook_error(workspace, "UserPromptSubmit", "PromptNotKept");
        NOT_KEPT.to_owned()
    })
}

fn keep_prompt(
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
    let turn = match prompt_id {
        Some(id) => host::stored_turn_id(id)?,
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
            let turn = host::stored_turn_id(&said.prompt)?;
            Ok(crate::record::CutShort {
                answers: event_key(&turn),
                turn,
                said,
            })
        })
        .collect::<Result<_, String>>()?;
    crate::record::keep_replies_cut_short(workspace, &host.context(), unkept)
}

pub(crate) fn stopped(
    workspace: &Workspace,
    host: &HostIdentity,
    transcript: Option<&Path>,
    prompt_id: &str,
    last: Option<&str>,
    said: &[String],
) -> Result<(), String> {
    let context = host.context();
    let turn = host::stored_turn_id(prompt_id)?;
    if let Some(last) = last {
        crate::record::keep_reply(workspace, &context, &turn, last)?;
    }
    if let Some(earlier) = crate::asides::said_before(transcript, prompt_id, last, said) {
        crate::record::keep_aside(workspace, &context, &turn, &earlier)?;
    }
    Ok(())
}
