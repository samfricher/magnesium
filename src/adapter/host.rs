use std::path::{Path, PathBuf};

use rustix::io::Errno;
use rustix::process::{Pid, test_kill_process};

use crate::message::HostContext;
use crate::workspace::{Workspace, write_private_atomic};

const MAX_NATIVE_ID_BYTES: usize = 512;
const HOST_SESSION_ENV: &str = "CLAUDE_CODE_SESSION_ID";
const LESSON_ENV: &str = "MAGNESIUM_LESSON";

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

pub(crate) fn stored_turn_id(native_turn_id: &str) -> Result<String, String> {
    valid(native_turn_id).map(stored)
}

fn stored(native_id: &str) -> String {
    format!("magnesium-h1:claude:{native_id}")
}

const HOST: &str = "host-";

fn conversation_of_the_host(workspace: &Workspace) -> Result<PathBuf, String> {
    let name = format!("sessions/{HOST}{}", std::os::unix::process::parent_id());
    let path = workspace.private_file(&name);
    path.map_err(|error| error.to_string())
}

pub(crate) fn begins(workspace: &Workspace, host: &HostIdentity) -> Result<(), String> {
    let path = conversation_of_the_host(workspace)?;
    write_private_atomic(&path, host.native_session_id.as_bytes())
        .map_err(|error| error.to_string())?;
    forget_closed_hosts(&path);
    Ok(())
}

fn forget_closed_hosts(beside: &Path) {
    let files = beside.parent().and_then(|folder| folder.read_dir().ok());
    for file in files.into_iter().flatten().flatten() {
        let name = file.file_name();
        let host = name.to_str().and_then(|name| name.strip_prefix(HOST));
        let host = host.and_then(|id| Pid::from_raw(id.parse().ok()?));
        if host.is_some_and(|host| test_kill_process(host) == Err(Errno::SRCH)) {
            let _ = std::fs::remove_file(file.path());
        }
    }
}

pub(crate) fn process_host_identity(workspace: Option<&Workspace>) -> Option<HostIdentity> {
    let now = workspace.and_then(|it| conversation_of_the_host(it).ok());
    let now = now.and_then(|path| std::fs::read_to_string(path).ok());
    let id = now.or_else(|| std::env::var(HOST_SESSION_ENV).ok())?;
    HostIdentity::new(&id)
        .ok()
        .map(HostIdentity::in_this_process)
}

pub(crate) const HANDED: &str = "handed";
pub(crate) const TAUGHT: &str = "taught";

fn session_file(workspace: &Workspace, session: &str, step: &str) -> Result<PathBuf, String> {
    let session = super::sha256_hex(session.as_bytes());
    let path = workspace.private_file(&format!("sessions/{session}.{step}"));
    path.map_err(|error| error.to_string())
}

fn marked(workspace: &Workspace, session: &str, step: &str) -> Result<bool, String> {
    session_file(workspace, session, step).map(|path| path.exists())
}

fn mark(workspace: &Workspace, session: &str, step: &str) -> Result<(), String> {
    write_private_atomic(&session_file(workspace, session, step)?, b"")
        .map_err(|error| error.to_string())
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
    mark(workspace, &stored(&host.native_session_id), step)
}
