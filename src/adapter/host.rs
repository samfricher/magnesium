use std::path::{Path, PathBuf};

use crate::workspace::Workspace;

pub(crate) const EXPLICIT_ROOT_ENV: &str = "MAGNESIUM_WORKSPACE_ROOT";
pub(crate) const MAX_NATIVE_ID_BYTES: usize = 512;

pub(crate) const HOST_SESSION_ENV: &str = "CLAUDE_CODE_SESSION_ID";
pub(crate) const LESSON_ENV: &str = "MAGNESIUM_LESSON";

pub(crate) const STORED_HOST_ID_PREFIX: &str = "magnesium-h1:";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum HostKind {
    Claude,
}

impl HostKind {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Claude => "claude",
        }
    }

    pub(crate) fn parse(value: &str) -> Result<Self, String> {
        match value {
            "claude" => Ok(Self::Claude),
            _ => Err(
                "unsupported host kind; Magnesium supports only Claude Code (claude)".to_owned(),
            ),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct HostIdentity {
    kind: HostKind,
    native_session_id: String,
    lesson: Option<String>,
}

impl HostIdentity {
    pub(crate) fn new(kind: HostKind, native_session_id: &str) -> Result<Self, String> {
        validate_native_id("native session ID", native_session_id)?;
        Ok(Self {
            kind,
            native_session_id: native_session_id.to_owned(),
            lesson: None,
        })
    }

    pub(crate) fn within(mut self, lesson: Option<&str>) -> Self {
        self.lesson = lesson
            .filter(|lesson| is_valid_native_id(lesson) && *lesson != self.native_session_id)
            .map(str::to_owned);
        self
    }

    pub(crate) fn in_this_process(self) -> Self {
        let lesson = std::env::var(LESSON_ENV)
            .ok()
            .filter(|_| crate::mcp::catalog::window_surface());
        self.within(lesson.as_deref())
    }

    pub(crate) fn claude(native_session_id: &str) -> Result<Self, String> {
        Self::new(HostKind::Claude, native_session_id)
    }

    pub(crate) fn kind(&self) -> HostKind {
        self.kind
    }

    pub(crate) fn stored_session_id(&self) -> String {
        framed_host_id(
            self.kind,
            self.lesson.as_deref().unwrap_or(&self.native_session_id),
        )
    }

    fn stored_conversation_id(&self) -> String {
        framed_host_id(self.kind, &self.native_session_id)
    }

    pub(crate) fn stored_turn_id(&self, native_turn_id: &str) -> Result<String, String> {
        validate_native_id("native turn ID", native_turn_id)?;
        Ok(framed_host_id(self.kind, native_turn_id))
    }

    pub(crate) fn stored_ordinal_turn_id(&self, ordinal: u64) -> String {
        let base = session_qualified_ordinal_turn_id(&self.stored_session_id(), ordinal);
        framed_host_id(self.kind, &base)
    }
}

fn framed_host_id(kind: HostKind, native: &str) -> String {
    format!("{STORED_HOST_ID_PREFIX}{}:{native}", kind.as_str())
}

static LAUNCH_HOST: std::sync::OnceLock<HostKind> = std::sync::OnceLock::new();

pub(crate) fn set_launch_host(kind: HostKind) {
    let _ = LAUNCH_HOST.set(kind);
}

pub(crate) fn launch_host() -> Option<HostKind> {
    LAUNCH_HOST.get().copied()
}

const ENDED_SESSIONS: &str = "cache/ended-sessions";

fn session_marker(
    workspace: &Workspace,
    directory: &str,
    stored_session_id: &str,
    extension: &str,
) -> Result<PathBuf, String> {
    let directory = workspace
        .private_dir(Path::new(directory))
        .map_err(|error| error.to_string())?;
    let path = directory.join(format!(
        "{}.{extension}",
        stored_session_hash(stored_session_id)
    ));
    crate::workspace::reject_symlink_components(&path, workspace.control())
        .map_err(|error| error.to_string())?;
    Ok(path)
}

fn directory_exists(workspace: &Workspace, directory: &str) -> Result<bool, String> {
    match std::fs::symlink_metadata(workspace.control().join(directory)) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.to_string()),
        Ok(_) => Ok(true),
    }
}

fn ended_marker(workspace: &Workspace, stored_session_id: &str) -> Result<PathBuf, String> {
    session_marker(workspace, ENDED_SESSIONS, stored_session_id, "ended")
}

fn remove_if_present(path: &Path) -> Result<bool, String> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.to_string()),
    }
}

pub(crate) fn mark_session_ended(workspace: &Workspace, host: &HostIdentity) -> Result<(), String> {
    crate::workspace::write_private_atomic(
        &ended_marker(workspace, &host.stored_session_id())?,
        b"",
    )
    .map_err(|error| error.to_string())
}

pub(crate) fn clear_session_ended(
    workspace: &Workspace,
    host: &HostIdentity,
) -> Result<(), String> {
    if !directory_exists(workspace, ENDED_SESSIONS)? {
        return Ok(());
    }
    remove_if_present(&ended_marker(workspace, &host.stored_session_id())?).map(|_| ())
}

pub(crate) fn session_ended(
    workspace: &Workspace,
    stored_session_id: &str,
) -> Result<bool, String> {
    if !directory_exists(workspace, ENDED_SESSIONS)? {
        return Ok(false);
    }
    ended_marker(workspace, stored_session_id)?
        .try_exists()
        .map_err(|error| error.to_string())
}

const CARRIED_SESSIONS: &str = "cache/carried-sessions";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Carried {
    Told,
    Handed,
    Taught,
}

impl Carried {
    const fn extension(self) -> &'static str {
        match self {
            Self::Told => "told",
            Self::Handed => "handed",
            Self::Taught => "taught",
        }
    }
}

pub(crate) fn still_to_be(
    workspace: &Workspace,
    host: &HostIdentity,
    step: Carried,
) -> Result<bool, String> {
    if host.lesson.is_none() {
        return Ok(false);
    }
    if !directory_exists(workspace, CARRIED_SESSIONS)? {
        return Ok(true);
    }
    carried_marker(workspace, host, step)?
        .try_exists()
        .map(|done| !done)
        .map_err(|error| error.to_string())
}

pub(crate) fn mark_carried(
    workspace: &Workspace,
    host: &HostIdentity,
    step: Carried,
) -> Result<(), String> {
    crate::workspace::write_private_atomic(&carried_marker(workspace, host, step)?, b"")
        .map_err(|error| error.to_string())
}

const TOLD_FOR_MS: i64 = 60 * 60 * 1000;

pub(crate) fn mark_told(
    workspace: &Workspace,
    host: &HostIdentity,
    target: Option<&str>,
    now_ms: i64,
) -> Result<(), String> {
    crate::workspace::write_private_atomic(
        &carried_marker(workspace, host, Carried::Told)?,
        format!("{now_ms} {}", target.unwrap_or_default()).as_bytes(),
    )
    .map_err(|error| error.to_string())
}

pub(crate) fn still_told(
    workspace: &Workspace,
    host: &HostIdentity,
    target: Option<&str>,
    now_ms: i64,
) -> bool {
    carried_marker(workspace, host, Carried::Told)
        .ok()
        .and_then(|marker| std::fs::read_to_string(marker).ok())
        .and_then(|text| {
            let (at, about) = text.split_once(' ')?;
            let at = at.parse::<i64>().ok()?;
            Some(
                about == target.unwrap_or_default()
                    && (0..TOLD_FOR_MS).contains(&(now_ms - at))
                    && crate::sittings::local_day(at) == crate::sittings::local_day(now_ms),
            )
        })
        .unwrap_or(false)
}

fn carried_marker(
    workspace: &Workspace,
    host: &HostIdentity,
    step: Carried,
) -> Result<PathBuf, String> {
    session_marker(
        workspace,
        CARRIED_SESSIONS,
        &host.stored_conversation_id(),
        step.extension(),
    )
}

pub(crate) const SESSION_ON_ENV: &str = "MAGNESIUM_SESSION";
pub(crate) const TURN_ON_COMMANDS: [&str; 3] =
    ["/magnesium:learn", "/magnesium:papers", "/magnesium:checks"];
const ON_SESSIONS: &str = "on-sessions";

pub(crate) fn started_on() -> bool {
    crate::mcp::catalog::window_surface()
        || std::env::var(SESSION_ON_ENV).is_ok_and(|value| value == "on")
}

pub(crate) fn turns_on(prompt: &str) -> bool {
    let prompt = prompt.trim_start();
    TURN_ON_COMMANDS.iter().any(|command| {
        prompt
            .strip_prefix(command)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(char::is_whitespace))
    })
}

fn on_marker(workspace: &Workspace, stored_session_id: &str) -> Result<PathBuf, String> {
    session_marker(workspace, ON_SESSIONS, stored_session_id, "on")
}

pub(crate) fn session_on(workspace: &Workspace, stored_session_id: &str) -> Result<bool, String> {
    if started_on() {
        return Ok(true);
    }
    if !directory_exists(workspace, ON_SESSIONS)? {
        return Ok(false);
    }
    on_marker(workspace, stored_session_id)?
        .try_exists()
        .map_err(|error| error.to_string())
}

pub(crate) fn turn_on(workspace: &Workspace, stored_session_id: &str) -> Result<(), String> {
    crate::workspace::write_private_atomic(&on_marker(workspace, stored_session_id)?, b"")
        .map_err(|error| error.to_string())
}

pub(crate) fn process_host_identity() -> Option<HostIdentity> {
    std::env::var(HOST_SESSION_ENV)
        .ok()
        .and_then(|id| HostIdentity::claude(&id).ok())
        .map(HostIdentity::in_this_process)
}

pub(crate) fn explicit_root() -> Option<PathBuf> {
    std::env::var_os(EXPLICIT_ROOT_ENV)
        .map(PathBuf::from)
        .filter(|path| !path.as_os_str().is_empty())
}

pub(crate) fn check_workspace_binding(workspace: &Workspace) -> Result<(), String> {
    let bound = explicit_root();
    check_workspace_binding_against(workspace, bound.as_deref())
}

pub(crate) fn check_workspace_binding_against(
    workspace: &Workspace,
    bound: Option<&Path>,
) -> Result<(), String> {
    let Some(bound) = bound else {
        return Ok(());
    };
    if !binding_matches(bound, workspace.root()) {
        return Err(
            "workspace binding mismatch: hook/MCP cwd resolved to a different workspace than the bound root"
                .to_owned(),
        );
    }
    Ok(())
}

pub(crate) fn binding_matches(bound_root: &Path, workspace_root: &Path) -> bool {
    let (Ok(bound), Ok(root)) = (
        std::fs::canonicalize(bound_root),
        std::fs::canonicalize(workspace_root),
    ) else {
        return false;
    };
    bound == root
}

pub(crate) fn session_qualified_ordinal_turn_id(stored_session_id: &str, ordinal: u64) -> String {
    let hash = stored_session_hash(stored_session_id);
    format!("ordinal-{hash}-{ordinal:020}")
}

fn stored_session_hash(stored_session_id: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut hex = String::with_capacity(64);
    for byte in Sha256::digest(stored_session_id.as_bytes()) {
        hex.push_str(&format!("{byte:02x}"));
    }
    hex
}

pub(crate) fn allocate_native_ordinal(
    workspace: &Workspace,
    stored_session_id: &str,
) -> Result<u64, String> {
    if stored_session_id.is_empty() {
        return Err("unavailable_capture: session identity is missing".to_owned());
    }
    let hash = stored_session_hash(stored_session_id);
    let directory = workspace
        .private_dir(Path::new("cache/host-ordinals"))
        .map_err(|error| error.to_string())?;
    let counter_path = directory.join(format!("{hash}.counter"));
    let lock_path = directory.join(format!("{hash}.lock"));
    for path in [&counter_path, &lock_path] {
        crate::workspace::reject_symlink_components(path, workspace.control())
            .map_err(|error| error.to_string())?;
    }
    let lock =
        crate::workspace::open_private_lock(&lock_path).map_err(|error| error.to_string())?;
    acquire_native_ordinal_lock(&lock)?;
    let current = match std::fs::read_to_string(&counter_path) {
        Ok(text) => text
            .trim()
            .parse::<u64>()
            .map_err(|_| "unavailable_capture: host ordinal counter is corrupt".to_owned())?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => 0,
        Err(error) => {
            return Err(format!(
                "unavailable_capture: host ordinal counter is unavailable: {error}"
            ));
        }
    };
    let next = current
        .checked_add(1)
        .ok_or_else(|| "unavailable_capture: host ordinal counter overflow".to_owned())?;
    crate::workspace::write_private_atomic(&counter_path, next.to_string().as_bytes())
        .map_err(|error| error.to_string())?;
    Ok(next)
}

fn acquire_native_ordinal_lock(lock: &std::fs::File) -> Result<(), String> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    loop {
        match lock.try_lock() {
            Ok(()) => return Ok(()),
            Err(error) => {
                let source: std::io::Error = error.into();
                if source.kind() != std::io::ErrorKind::WouldBlock {
                    return Err(source.to_string());
                }
                if std::time::Instant::now() >= deadline {
                    return Err("unavailable_capture: host ordinal counter lock is busy".to_owned());
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        }
    }
}

fn validate_native_id(field: &str, value: &str) -> Result<(), String> {
    if !is_valid_native_id(value) {
        return Err(format!(
            "{field} must contain 1-{MAX_NATIVE_ID_BYTES} bytes without control characters or ':'"
        ));
    }
    Ok(())
}

fn is_valid_native_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_NATIVE_ID_BYTES
        && !value.contains(':')
        && !value.chars().any(char::is_control)
}

#[cfg(all(test, unix))]
mod boundary_tests {
    use super::*;
    #[test]
    fn ordinal_files_cannot_follow_foreign_symlinks() {
        use std::os::unix::fs::symlink;
        let root =
            std::env::temp_dir().join(crate::learner::store::new_id("ordinal-boundary").unwrap());
        std::fs::create_dir_all(
            root.join(crate::workspace::CONTROL_DIR)
                .join("cache/host-ordinals"),
        )
        .unwrap();
        let workspace = Workspace::discover(&root).unwrap().unwrap();
        let foreign = root.join("foreign");
        std::fs::write(&foreign, b"PRIVATE").unwrap();
        let hash = stored_session_hash("thread");
        for extension in ["lock", "counter"] {
            let path = root
                .join(crate::workspace::CONTROL_DIR)
                .join(format!("cache/host-ordinals/{hash}.{extension}"));
            symlink(&foreign, &path).unwrap();
            assert!(allocate_native_ordinal(&workspace, "thread").is_err());
            assert_eq!(std::fs::read(&foreign).unwrap(), b"PRIVATE");
            std::fs::remove_file(path).unwrap();
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn an_ended_marker_that_is_a_link_is_refused() {
        use std::os::unix::fs::symlink;
        let root =
            std::env::temp_dir().join(crate::learner::store::new_id("ended-boundary").unwrap());
        let ended = root
            .join(crate::workspace::CONTROL_DIR)
            .join(ENDED_SESSIONS);
        std::fs::create_dir_all(&ended).unwrap();
        let workspace = Workspace::discover(&root).unwrap().unwrap();
        let foreign = root.join("foreign");
        std::fs::write(&foreign, b"PRIVATE").unwrap();
        let hash = stored_session_hash("thread");
        symlink(&foreign, ended.join(format!("{hash}.ended"))).unwrap();
        assert!(session_ended(&workspace, "thread").is_err());
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[cfg(test)]
mod switch_tests {
    #[test]
    fn only_a_typed_study_command_at_the_start_turns_a_session_on() {
        for typed in [
            "/magnesium:learn",
            "/magnesium:learn teach me week 3",
            "  /magnesium:papers I have a midterm Monday",
            "/magnesium:checks\nplease",
        ] {
            assert!(super::turns_on(typed), "{typed:?}");
        }
        for typed in [
            "/magnesium:help",
            "/magnesium:learning",
            "please run /magnesium:learn",
            "/learn teach me",
            "teach me week 3",
        ] {
            assert!(!super::turns_on(typed), "{typed:?}");
        }
    }
}
