use std::path::PathBuf;

use crate::message::HostContext;
use crate::workspace::{Workspace, write_private_atomic};

const MAX_NATIVE_ID_BYTES: usize = 512;
const HOST_SESSION_ENV: &str = "CLAUDE_CODE_SESSION_ID";
const LESSON_ENV: &str = "MAGNESIUM_LESSON";
const SESSION_ON_ENV: &str = "MAGNESIUM_SESSION";
const TURN_ON_COMMANDS: [&str; 2] = ["/magnesium:learn", "/magnesium:papers"];
const TOLD_FOR_MS: i64 = 60 * 60 * 1000;

#[derive(Clone, Debug)]
pub(crate) struct HostIdentity {
    native_session_id: String,
    lesson: Option<String>,
}

impl HostIdentity {
    pub(crate) fn new(native_session_id: &str) -> Result<Self, String> {
        Ok(Self {
            native_session_id: valid(native_session_id)?.to_owned(),
            lesson: None,
        })
    }

    pub(crate) fn in_this_process(mut self) -> Self {
        self.lesson = std::env::var(LESSON_ENV)
            .ok()
            .filter(|_| crate::mcp::catalog::window_surface())
            .filter(|lesson| valid(lesson).is_ok() && *lesson != self.native_session_id);
        self
    }

    pub(crate) fn stored_session_id(&self) -> String {
        stored(self.lesson.as_deref().unwrap_or(&self.native_session_id))
    }

    pub(crate) fn stored_turn_id(&self, native_turn_id: &str) -> Result<String, String> {
        valid(native_turn_id).map(stored)
    }

    pub(crate) fn context(&self) -> HostContext {
        HostContext {
            host_kind: "claude".into(),
            host_thread_id: self.stored_session_id(),
        }
    }
}

fn valid(native_id: &str) -> Result<&str, String> {
    if native_id.is_empty()
        || native_id.len() > MAX_NATIVE_ID_BYTES
        || native_id.contains(|c: char| c == ':' || c.is_control())
    {
        return Err(format!(
            "a Claude Code id must contain 1-{MAX_NATIVE_ID_BYTES} bytes without control characters or ':'"
        ));
    }
    Ok(native_id)
}

fn stored(native_id: &str) -> String {
    format!("magnesium-h1:claude:{native_id}")
}

pub(crate) fn process_host_identity() -> Option<HostIdentity> {
    let id = std::env::var(HOST_SESSION_ENV).ok()?;
    HostIdentity::new(&id)
        .ok()
        .map(HostIdentity::in_this_process)
}

pub(crate) const ENDED: &str = "ended";
pub(crate) const ON: &str = "on";
pub(crate) const TICKET: &str = "ticket";
pub(crate) const HANDED: &str = "handed";
pub(crate) const TAUGHT: &str = "taught";
pub(crate) const REFUSED: &str = "refused";
const TOLD: &str = "told";

pub(crate) fn session_file(
    workspace: &Workspace,
    stored_session_id: &str,
    kind: &str,
) -> Result<PathBuf, String> {
    let session = super::sha256_hex(stored_session_id.as_bytes());
    workspace
        .private_file(&format!("sessions/{session}.{kind}"))
        .map_err(|error| error.to_string())
}

pub(crate) fn marked(
    workspace: &Workspace,
    stored_session_id: &str,
    kind: &str,
) -> Result<bool, String> {
    session_file(workspace, stored_session_id, kind).map(|path| path.exists())
}

pub(crate) fn mark(
    workspace: &Workspace,
    stored_session_id: &str,
    kind: &str,
    text: &str,
) -> Result<(), String> {
    let path = session_file(workspace, stored_session_id, kind)?;
    write_private_atomic(&path, text.as_bytes()).map_err(|error| error.to_string())
}

pub(crate) fn marked_as(
    workspace: &Workspace,
    stored_session_id: &str,
    kind: &str,
    text: &str,
) -> bool {
    session_file(workspace, stored_session_id, kind)
        .is_ok_and(|path| std::fs::read_to_string(path).is_ok_and(|kept| kept == text))
}

pub(crate) fn unmark(
    workspace: &Workspace,
    stored_session_id: &str,
    kind: &str,
) -> Result<(), String> {
    match std::fs::remove_file(session_file(workspace, stored_session_id, kind)?) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.to_string()),
        _ => Ok(()),
    }
}

pub(crate) fn started_on() -> bool {
    crate::mcp::catalog::window_surface()
        || std::env::var(SESSION_ON_ENV).is_ok_and(|value| value == "on")
}

pub(crate) fn session_on(workspace: &Workspace, stored_session_id: &str) -> Result<bool, String> {
    Ok(started_on() || marked(workspace, stored_session_id, ON)?)
}

pub(crate) fn turns_on(prompt: &str) -> bool {
    TURN_ON_COMMANDS.iter().any(|command| {
        prompt
            .trim_start()
            .strip_prefix(command)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(char::is_whitespace))
    })
}

pub(crate) fn still_to_be(
    workspace: &Workspace,
    host: &HostIdentity,
    step: &str,
) -> Result<bool, String> {
    Ok(host.lesson.is_some() && !marked(workspace, &stored(&host.native_session_id), step)?)
}

pub(crate) fn mark_carried(
    workspace: &Workspace,
    host: &HostIdentity,
    step: &str,
) -> Result<(), String> {
    mark(workspace, &stored(&host.native_session_id), step, "")
}

pub(crate) fn mark_told(
    workspace: &Workspace,
    host: &HostIdentity,
    target: Option<&str>,
    now_ms: i64,
) -> Result<(), String> {
    let told = format!("{now_ms} {}", target.unwrap_or_default());
    mark(workspace, &stored(&host.native_session_id), TOLD, &told)
}

pub(crate) fn still_told(
    workspace: &Workspace,
    host: &HostIdentity,
    target: Option<&str>,
    now_ms: i64,
) -> bool {
    let told = session_file(workspace, &stored(&host.native_session_id), TOLD)
        .ok()
        .and_then(|path| std::fs::read_to_string(path).ok());
    let told = told.as_deref().and_then(|text| text.split_once(' '));
    let Some((Ok(at), about)) = told.map(|(at, about)| (at.parse::<i64>(), about)) else {
        return false;
    };
    about == target.unwrap_or_default()
        && (0..TOLD_FOR_MS).contains(&(now_ms - at))
        && crate::study_day::local_day(at) == crate::study_day::local_day(now_ms)
}
