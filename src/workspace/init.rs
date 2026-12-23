use std::error::Error;
use std::ffi::OsString;
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use super::config::{ConfigError, WorkspaceConfig};
use super::{
    CONTROL_DIR, GlobalPaths, create_private_dir_all, os_random_hex, restrict_private_path,
    write_private_atomic,
};

const CONTROL_DIRS: &[&str] = &["index", "cache", "scratch", "backups"];

pub(crate) fn run_init(requested_path: Option<&Path>, upgrade_instructions: bool) -> ExitCode {
    match initialize(requested_path, upgrade_instructions) {
        Ok(report) => {
            let root = report.root.clone();
            report.print();
            if crate::retrieval::start_background_index(&root) == "started" {
                println!("Search: indexing this folder's files in the background");
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("magnesium init failed: {error}");
            eprintln!("Fix the reported path and rerun `magnesium init` to resume.");
            ExitCode::from(1)
        }
    }
}

pub(crate) fn run_init_json(requested_path: Option<&Path>, upgrade_instructions: bool) -> ExitCode {
    match init_report_json(requested_path, upgrade_instructions) {
        Ok(mut value) => {
            value["ok"] = json!(true);
            if let Some(root) = value["root"].as_str().map(PathBuf::from) {
                value["indexing"] = json!(crate::retrieval::start_background_index(&root));
            }
            println!(
                "{}",
                serde_json::to_string(&value).expect("init report is JSON-serializable")
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            let value = json!({"ok": false, "error": error});
            println!("{value}");
            eprintln!("magnesium init failed: {error}");
            ExitCode::from(1)
        }
    }
}

pub(crate) fn init_report_json(
    requested_path: Option<&Path>,
    upgrade_instructions: bool,
) -> Result<Value, String> {
    initialize(requested_path, upgrade_instructions)
        .map(|report| report.to_json())
        .map_err(|error| error.to_string())
}

fn initialize(
    requested_path: Option<&Path>,
    upgrade_instructions: bool,
) -> Result<InitReport, InitError> {
    let supplied = requested_path.unwrap_or_else(|| Path::new("."));
    let root = fs::canonicalize(supplied).map_err(|source| InitError::Io {
        action: "resolve workspace path",
        path: supplied.to_path_buf(),
        source,
    })?;
    if !root.is_dir() {
        return Err(InitError::Invalid(format!(
            "workspace path {} is not a directory",
            root.display()
        )));
    }
    let control = root.join(CONTROL_DIR);
    let mut report = InitReport::new(root.clone());
    ensure_private_dir(&control, &mut report)?;
    for directory in CONTROL_DIRS {
        ensure_private_dir(&control.join(directory), &mut report)?;
    }
    reject_managed_file_symlinks(&control)?;

    let config_path = control.join("config.toml");
    let config_existed = config_path.try_exists().map_err(|source| InitError::Io {
        action: "inspect Magnesium config",
        path: config_path.clone(),
        source,
    })?;
    if config_existed {
        WorkspaceConfig::load(&config_path)?;
        report.verified(&config_path);
    } else {
        WorkspaceConfig::new(config_path.clone(), &generate_workspace_id()?)?.save()?;
        report.created(&config_path);
    }

    let global_paths = GlobalPaths::resolve().map_err(|source| InitError::Io {
        action: "resolve platform data directory",
        path: root.clone(),
        source,
    })?;
    let folder = super::Workspace {
        root: root.clone(),
        control: control.clone(),
    };
    let record_path = crate::record::path(&folder);
    let record_existed = record_path.try_exists().map_err(|source| InitError::Io {
        action: "inspect the record",
        path: record_path.clone(),
        source,
    })?;
    let begun = crate::record::set_up(&folder).map_err(InitError::Invalid)?;
    if record_existed {
        report.verified(&record_path);
    } else {
        report.created(&record_path);
        report_sqlite_sidecars(&record_path, &mut report)?;
    }
    report.learner_state = if record_existed || begun.any_lesson {
        LearnerState::Preserved
    } else {
        LearnerState::Empty
    };
    if let Some(why) = begun.earlier_waits {
        report.warnings.push(format!(
            "warning: the history an earlier version of Magnesium kept here is not in the record yet: {why}. Nothing is lost, and Magnesium tries again each time it opens this folder."
        ));
    }

    crate::adapter::native_capture::initialize(&folder).map_err(|message| {
        InitError::Invalid(format!("native capture initialization: {message}"))
    })?;

    let search_path = control.join("index/source-search.sqlite");
    ensure_empty_search_database(&search_path, &mut report)?;

    let magnesiumignore_path = control.join("magnesiumignore");
    if magnesiumignore_path
        .try_exists()
        .map_err(|source| InitError::Io {
            action: "inspect magnesiumignore",
            path: magnesiumignore_path.clone(),
            source,
        })?
    {
        report.verified(&magnesiumignore_path);
    } else {
        write_private_atomic(&magnesiumignore_path, b"").map_err(|source| InitError::Io {
            action: "create magnesiumignore",
            path: magnesiumignore_path.clone(),
            source,
        })?;
        report.created(&magnesiumignore_path);
    }

    let instruction_bundle_dir = control.join("instructions/v2");
    let bundle_existed = instruction_bundle_dir
        .try_exists()
        .map_err(|source| InitError::Io {
            action: "inspect stage-specific instruction bundle",
            path: instruction_bundle_dir.clone(),
            source,
        })?;
    let installed = if upgrade_instructions {
        crate::workspace::instruction_bundle::upgrade(&control)
    } else {
        crate::workspace::instruction_bundle::install(&control)
    }
    .map_err(|message| {
        InitError::Invalid(format!("stage-specific instruction bundle: {message}"))
    })?;
    if let crate::workspace::instruction_bundle::InstallDisposition::Upgraded { previous } =
        installed
    {
        report.instructions_upgraded_from = Some(previous);
    }
    if bundle_existed {
        report.verified(&instruction_bundle_dir);
    } else {
        report.created(&instruction_bundle_dir);
    }

    let instructions_path = control.join(crate::adapter::INSTRUCTIONS_FILENAME);
    let instructions_bytes = crate::adapter::HARNESS_INSTRUCTIONS.as_bytes();
    if instructions_path
        .try_exists()
        .map_err(|source| InitError::Io {
            action: "inspect instructions",
            path: instructions_path.clone(),
            source,
        })?
    {
        let existing = fs::read(&instructions_path).map_err(|source| InitError::Io {
            action: "read instructions",
            path: instructions_path.clone(),
            source,
        })?;
        if existing == instructions_bytes {
            report.verified(&instructions_path);
        } else {
            write_private_atomic(&instructions_path, instructions_bytes).map_err(|source| {
                InitError::Io {
                    action: "update instructions",
                    path: instructions_path.clone(),
                    source,
                }
            })?;
            report.modified(&instructions_path);
        }
    } else {
        write_private_atomic(&instructions_path, instructions_bytes).map_err(|source| {
            InitError::Io {
                action: "create instructions",
                path: instructions_path.clone(),
                source,
            }
        })?;
        report.created(&instructions_path);
    }

    if let Some(exclude_path) = add_git_exclusion(&root)? {
        match exclude_path.change {
            Change::Created => report.created(&exclude_path.path),
            Change::Modified => report.modified(&exclude_path.path),
            Change::Verified => report.verified(&exclude_path.path),
        }
    }

    let claude = setup_claude_plugin(&root, &global_paths.claude_plugin(), &mut report.warnings);
    if matches!(claude, ClaudePluginStatus::Enabled { .. }) {
        match add_git_exclusion_for_relative(&root, Path::new(".claude/settings.local.json")) {
            Ok(Some(exclude)) => match exclude.change {
                Change::Created => report.created(&exclude.path),
                Change::Modified => report.modified(&exclude.path),
                Change::Verified => report.verified(&exclude.path),
            },
            Ok(None) => {}
            Err(error) => report.warnings.push(format!(
                "warning: could not keep .claude/settings.local.json out of Git: {error}"
            )),
        }
    }
    report.claude = Some(claude);
    Ok(report)
}

fn ensure_private_dir(path: &Path, report: &mut InitReport) -> Result<(), InitError> {
    let existed = match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            return Err(InitError::Invalid(format!(
                "managed Magnesium directory {} is a symbolic link; replace it with a real directory and rerun initialization",
                path.display()
            )));
        }
        Ok(metadata) if !metadata.is_dir() => {
            return Err(InitError::Invalid(format!(
                "managed Magnesium directory {} is not a directory",
                path.display()
            )));
        }
        Ok(_) => true,
        Err(error) if error.kind() == io::ErrorKind::NotFound => false,
        Err(source) => {
            return Err(InitError::Io {
                action: "inspect private directory",
                path: path.to_path_buf(),
                source,
            });
        }
    };
    create_private_dir_all(path).map_err(|source| InitError::Io {
        action: "create private directory",
        path: path.to_path_buf(),
        source,
    })?;
    if existed {
        report.verified(path);
    } else {
        report.created(path);
    }
    Ok(())
}

fn reject_managed_file_symlinks(control: &Path) -> Result<(), InitError> {
    for relative in [
        "config.toml",
        "INSTRUCTIONS.md",
        "record.sqlite",
        "record.sqlite-wal",
        "record.sqlite-shm",
        "state.sqlite",
        "state.sqlite-wal",
        "state.sqlite-shm",
        "index/source-search.sqlite",
        "magnesiumignore",
    ] {
        let path = control.join(relative);
        match fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                return Err(InitError::Invalid(format!(
                    "managed Magnesium file {} is a symbolic link; replace it with a real file and rerun initialization",
                    path.display()
                )));
            }
            Ok(metadata) if !metadata.is_file() => {
                return Err(InitError::Invalid(format!(
                    "managed Magnesium file {} is not a regular file",
                    path.display()
                )));
            }
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(source) => {
                return Err(InitError::Io {
                    action: "inspect managed Magnesium file",
                    path,
                    source,
                });
            }
        }
    }
    Ok(())
}

fn ensure_empty_search_database(path: &Path, report: &mut InitReport) -> Result<(), InitError> {
    let existed = path.try_exists().map_err(|source| InitError::Io {
        action: "inspect source-search database",
        path: path.to_path_buf(),
        source,
    })?;
    use crate::retrieval::{
        INDEX_DIAGNOSTIC_BUDGET, INDEX_INITIALIZATION_BUDGET, initialize_index,
        validate_index_integrity,
    };
    let cancellation = crate::retrieval::OperationCancellation::none();
    drop(
        initialize_index(path, INDEX_INITIALIZATION_BUDGET, &cancellation)
            .map_err(|error| InitError::Invalid(error.to_string()))?,
    );
    if existed {
        validate_index_integrity(path, INDEX_DIAGNOSTIC_BUDGET, &cancellation)
            .map_err(|error| InitError::Invalid(error.to_string()))?;
        report.verified(path);
    } else {
        restrict_private_path(path).map_err(|source| InitError::Io {
            action: "restrict source-search database",
            path: path.to_path_buf(),
            source,
        })?;
        report.created(path);
        report_sqlite_sidecars(path, report)?;
    }
    Ok(())
}

fn report_sqlite_sidecars(path: &Path, report: &mut InitReport) -> Result<(), InitError> {
    for suffix in ["-wal", "-shm"] {
        let mut sidecar = OsString::from(path.as_os_str());
        sidecar.push(suffix);
        let sidecar = PathBuf::from(sidecar);
        if sidecar.try_exists().map_err(|source| InitError::Io {
            action: "inspect SQLite sidecar",
            path: sidecar.clone(),
            source,
        })? {
            report.created(sidecar);
        }
    }
    Ok(())
}

fn generate_workspace_id() -> Result<String, InitError> {
    let random = os_random_hex(16).map_err(|source| InitError::Io {
        action: "generate workspace identity",
        path: PathBuf::from("operating-system random source"),
        source,
    })?;
    Ok(format!("ws_{:016x}{random}", now_unix_ms()?))
}

fn now_unix_ms() -> Result<i64, InitError> {
    let milliseconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|source| {
            InitError::Invalid(format!("system clock precedes Unix epoch: {source}"))
        })?
        .as_millis();
    i64::try_from(milliseconds)
        .map_err(|_| InitError::Invalid("system time exceeds the supported range".to_owned()))
}

struct ExcludePath {
    path: PathBuf,
    change: Change,
}

enum Change {
    Created,
    Modified,
    Verified,
}

fn add_git_exclusion(root: &Path) -> Result<Option<ExcludePath>, InitError> {
    add_git_exclusion_for_relative(root, Path::new(CONTROL_DIR))
}

fn resolve_git_exclusion(
    root: &Path,
    managed: &Path,
) -> Result<Option<(PathBuf, Vec<u8>)>, InitError> {
    let root = fs::canonicalize(root).map_err(|source| InitError::Io {
        action: "resolve workspace path for Git exclusion",
        path: root.to_path_buf(),
        source,
    })?;
    if !may_be_in_git_repository(&root) {
        return Ok(None);
    }
    let Some(repository) = git_path_output(&root, &["rev-parse", "--show-toplevel"])? else {
        return Ok(None);
    };
    let repository = fs::canonicalize(&repository).map_err(|source| InitError::Io {
        action: "resolve Git repository root",
        path: repository,
        source,
    })?;
    let relative = root.strip_prefix(&repository).map_err(|_| {
        InitError::Invalid(format!(
            "Git reported repository {} outside workspace {}",
            repository.display(),
            root.display()
        ))
    })?;
    let pattern = git_exclude_pattern(relative, managed)?;
    let exclude = git_path_output(&root, &["rev-parse", "--git-path", "info/exclude"])?
        .ok_or_else(|| InitError::Invalid("Git did not report an info/exclude path".to_owned()))?;
    Ok(Some((
        if exclude.is_absolute() {
            exclude
        } else {
            root.join(exclude)
        },
        pattern,
    )))
}

fn may_be_in_git_repository(root: &Path) -> bool {
    non_empty_env("GIT_DIR").is_some()
        || root
            .ancestors()
            .any(|folder| fs::symlink_metadata(folder.join(".git")).is_ok())
}

fn add_git_exclusion_for_relative(
    root: &Path,
    managed: &Path,
) -> Result<Option<ExcludePath>, InitError> {
    let Some((exclude, pattern)) = resolve_git_exclusion(root, managed)? else {
        return Ok(None);
    };
    let existed = match fs::symlink_metadata(&exclude) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            return Err(InitError::Invalid(format!(
                "Git private exclude {} is a symbolic link; replace it with a regular file before rerunning initialization",
                exclude.display()
            )));
        }
        Ok(metadata) if !metadata.is_file() => {
            return Err(InitError::Invalid(format!(
                "Git private exclude {} is not a regular file",
                exclude.display()
            )));
        }
        Ok(_) => true,
        Err(error) if error.kind() == io::ErrorKind::NotFound => false,
        Err(source) => {
            return Err(InitError::Io {
                action: "inspect Git private exclude",
                path: exclude.clone(),
                source,
            });
        }
    };
    let current = if existed {
        fs::read(&exclude).map_err(|source| InitError::Io {
            action: "read Git private exclude",
            path: exclude.clone(),
            source,
        })?
    } else {
        Vec::new()
    };
    if current
        .split(|byte| *byte == b'\n')
        .any(|line| line.strip_suffix(b"\r").unwrap_or(line) == pattern)
    {
        return Ok(Some(ExcludePath {
            path: exclude,
            change: Change::Verified,
        }));
    }
    if let Some(parent) = exclude.parent() {
        fs::create_dir_all(parent).map_err(|source| InitError::Io {
            action: "create Git info directory",
            path: parent.to_path_buf(),
            source,
        })?;
    }
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&exclude)
        .map_err(|source| InitError::Io {
            action: "open Git private exclude",
            path: exclude.clone(),
            source,
        })?;
    if !current.is_empty() && !current.ends_with(b"\n") {
        file.write_all(b"\n").map_err(|source| InitError::Io {
            action: "separate Git private exclusion",
            path: exclude.clone(),
            source,
        })?;
    }
    file.write_all(&pattern).map_err(|source| InitError::Io {
        action: "write Git private exclusion",
        path: exclude.clone(),
        source,
    })?;
    file.write_all(b"\n").map_err(|source| InitError::Io {
        action: "terminate Git private exclusion",
        path: exclude.clone(),
        source,
    })?;
    crate::workspace::sync_to_disk(&file).map_err(|source| InitError::Io {
        action: "persist Git private exclusion",
        path: exclude.clone(),
        source,
    })?;
    Ok(Some(ExcludePath {
        path: exclude,
        change: if existed {
            Change::Modified
        } else {
            Change::Created
        },
    }))
}

fn git_path_output(root: &Path, arguments: &[&str]) -> Result<Option<PathBuf>, InitError> {
    let output = match Command::new("git")
        .arg("-C")
        .arg(root)
        .args(arguments)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
    {
        Ok(output) => output,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(source) => {
            return Err(InitError::Io {
                action: "run Git",
                path: root.to_path_buf(),
                source,
            });
        }
    };
    if !output.status.success() {
        return Ok(None);
    }
    let bytes = output.stdout.strip_suffix(b"\n").unwrap_or(&output.stdout);
    let bytes = bytes.strip_suffix(b"\r").unwrap_or(bytes);
    decode_git_path(bytes).map(Some)
}

fn git_exclude_pattern(relative: &Path, managed: &Path) -> Result<Vec<u8>, InitError> {
    let mut parts = Vec::new();
    for component in relative.components() {
        match component {
            Component::Normal(value) => {
                let escaped = encode_git_pattern_component(value);
                parts.push(escaped);
            }
            Component::CurDir => {}
            _ => {
                return Err(InitError::Invalid(
                    "Git workspace path is not relative to its repository root".to_owned(),
                ));
            }
        }
    }
    let mut managed_parts = Vec::new();
    for component in managed.components() {
        match component {
            Component::Normal(value) => managed_parts.push(encode_git_pattern_component(value)),
            Component::CurDir => {}
            _ => {
                return Err(InitError::Invalid(
                    "Git exclusion path must be workspace-relative".to_owned(),
                ));
            }
        }
    }
    if managed_parts.is_empty() {
        return Err(InitError::Invalid("Git exclusion path is empty".to_owned()));
    }
    if parts.is_empty() {
        let mut pattern = Vec::new();
        for (index, part) in managed_parts.iter().enumerate() {
            if index > 0 {
                pattern.push(b'/');
            }
            pattern.extend_from_slice(part);
        }
        pattern.push(b'/');
        Ok(pattern)
    } else {
        let mut pattern = vec![b'/'];
        for (index, part) in parts.iter().enumerate() {
            if index > 0 {
                pattern.push(b'/');
            }
            pattern.extend_from_slice(part);
        }
        for part in managed_parts {
            pattern.push(b'/');
            pattern.extend_from_slice(&part);
        }
        pattern.push(b'/');
        Ok(pattern)
    }
}

#[cfg(unix)]
fn decode_git_path(bytes: &[u8]) -> Result<PathBuf, InitError> {
    use std::os::unix::ffi::OsStringExt;

    Ok(PathBuf::from(OsString::from_vec(bytes.to_vec())))
}

#[cfg(not(unix))]
fn decode_git_path(bytes: &[u8]) -> Result<PathBuf, InitError> {
    String::from_utf8(bytes.to_vec())
        .map(PathBuf::from)
        .map_err(|_| InitError::Invalid("Git returned a non-UTF-8 path".to_owned()))
}

#[cfg(unix)]
fn encode_git_pattern_component(value: &std::ffi::OsStr) -> Vec<u8> {
    use std::os::unix::ffi::OsStrExt;

    escape_git_pattern(value.as_bytes())
}

#[cfg(not(unix))]
fn encode_git_pattern_component(value: &std::ffi::OsStr) -> Vec<u8> {
    escape_git_pattern(value.to_string_lossy().as_bytes())
}

fn escape_git_pattern(value: &[u8]) -> Vec<u8> {
    let mut escaped = Vec::with_capacity(value.len());
    for byte in value {
        if matches!(byte, b'\\' | b'[' | b'*' | b'?') {
            escaped.push(b'\\');
        }
        escaped.push(*byte);
    }
    escaped
}

fn non_empty_env(name: &str) -> Option<OsString> {
    std::env::var_os(name).filter(|value| !value.is_empty())
}

const CLAUDE_PLUGIN_ID: &str = "magnesium@magnesium";
const CLAUDE_MCP_RULE: &str = "mcp__plugin_magnesium_magnesium__*";
const RETIRED_CLAUDE_PLUGIN_FILES: &[&str] = &[
    "agents/marker.md",
    "agents/second-marker.md",
    "skills/papers/templates/gap-log.md",
];

const CLAUDE_PLUGIN_FILES: &[(&str, &str)] = &[
    (
        ".claude-plugin/marketplace.json",
        include_str!("../../claude-plugin/.claude-plugin/marketplace.json"),
    ),
    (
        ".claude-plugin/plugin.json",
        include_str!("../../claude-plugin/.claude-plugin/plugin.json"),
    ),
    (".mcp.json", include_str!("../../claude-plugin/.mcp.json")),
    (
        "hooks/hooks.json",
        include_str!("../../claude-plugin/hooks/hooks.json"),
    ),
    (
        "skills/learn/SKILL.md",
        include_str!("../../claude-plugin/skills/learn/SKILL.md"),
    ),
    (
        "skills/papers/SKILL.md",
        include_str!("../../claude-plugin/skills/papers/SKILL.md"),
    ),
    (
        "skills/papers/templates/drills.md",
        include_str!("../../claude-plugin/skills/papers/templates/drills.md"),
    ),
    (
        "skills/papers/templates/past-papers-README.md",
        include_str!("../../claude-plugin/skills/papers/templates/past-papers-README.md"),
    ),
    (
        "skills/papers/templates/preamble.tex",
        include_str!("../../claude-plugin/skills/papers/templates/preamble.tex"),
    ),
    (
        "skills/papers/templates/build.sh",
        include_str!("../../claude-plugin/skills/papers/templates/build.sh"),
    ),
    (
        "skills/papers/templates/paper.md",
        include_str!("../../claude-plugin/skills/papers/templates/paper.md"),
    ),
    (
        "agents/planner.md",
        include_str!("../../claude-plugin/agents/planner.md"),
    ),
    (
        "agents/lookup.md",
        include_str!("../../claude-plugin/agents/lookup.md"),
    ),
    (
        "agents/examiner.md",
        include_str!("../../claude-plugin/agents/examiner.md"),
    ),
    (
        "skills/checks/SKILL.md",
        include_str!("../../claude-plugin/skills/checks/SKILL.md"),
    ),
    (
        "skills/help/SKILL.md",
        include_str!("../../claude-plugin/skills/help/SKILL.md"),
    ),
    (
        "skills/help/user-guide.md",
        include_str!("../../docs/user-guide.md"),
    ),
];

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum ClaudePluginStatus {
    Enabled {
        settings: PathBuf,
        local: PathBuf,
        enabled_everywhere: bool,
        added_rules: Vec<String>,
    },
    Disabled {
        local: PathBuf,
    },
    Rejected {
        reason: String,
    },
}

fn claude_settings_path() -> Option<PathBuf> {
    non_empty_env("CLAUDE_CONFIG_DIR")
        .map(PathBuf::from)
        .or_else(|| non_empty_env("HOME").map(|home| PathBuf::from(home).join(".claude")))
        .map(|dir| dir.join("settings.json"))
}

fn same_directory(left: &Path, right: &Path) -> bool {
    match (fs::canonicalize(left), fs::canonicalize(right)) {
        (Ok(left), Ok(right)) => left == right,
        _ => left == right,
    }
}

fn read_settings_object(path: &Path) -> Result<serde_json::Map<String, Value>, String> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() => Err(format!(
            "{} is a symbolic link; Magnesium does not edit it",
            path.display()
        )),
        Ok(metadata) if !metadata.is_file() => {
            Err(format!("{} is not a regular file", path.display()))
        }
        Ok(_) => {
            let bytes =
                fs::read(path).map_err(|e| format!("could not read {}: {e}", path.display()))?;
            match serde_json::from_slice::<Value>(&bytes) {
                Ok(Value::Object(object)) => Ok(object),
                _ => Err(format!(
                    "{} is not a JSON object; Magnesium did not change it",
                    path.display()
                )),
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(serde_json::Map::new()),
        Err(error) => Err(format!("could not inspect {}: {error}", path.display())),
    }
}

fn write_settings_object(
    path: &Path,
    object: serde_json::Map<String, Value>,
) -> Result<(), String> {
    let mut bytes = serde_json::to_vec_pretty(&Value::Object(object))
        .map_err(|e| format!("could not serialize {}: {e}", path.display()))?;
    bytes.push(b'\n');
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("could not create {}: {e}", parent.display()))?;
    }
    crate::workspace::write_user_owned_atomic(path, &bytes)
        .map_err(|e| format!("could not write {}: {e}", path.display()))
}

fn declare_claude_marketplace(settings: &Path, plugin_dir: &Path) -> Result<bool, String> {
    let mut object = read_settings_object(settings)?;
    let enabled_everywhere = object
        .get("enabledPlugins")
        .and_then(|plugins| plugins.get(CLAUDE_PLUGIN_ID))
        == Some(&Value::Bool(true));
    let marketplaces = object
        .entry("extraKnownMarketplaces")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or_else(|| {
            format!(
                "{}: extraKnownMarketplaces is not an object",
                settings.display()
            )
        })?;
    match marketplaces.get("magnesium") {
        Some(existing) => {
            let declared = existing
                .pointer("/source/path")
                .and_then(Value::as_str)
                .filter(|_| existing.pointer("/source/source") == Some(&json!("directory")));
            match declared {
                Some(path) if same_directory(Path::new(path), plugin_dir) => Ok(enabled_everywhere),
                _ => Err(format!(
                    "{} already declares a different `magnesium` plugin source ({existing}); it was kept, so point it at {} to use this Magnesium",
                    settings.display(),
                    plugin_dir.display()
                )),
            }
        }
        None => {
            marketplaces.insert(
                "magnesium".to_owned(),
                json!({"source": {"source": "directory", "path": plugin_dir}}),
            );
            write_settings_object(settings, object)?;
            Ok(enabled_everywhere)
        }
    }
}

fn claude_permission_rules(plugin_dir: &Path) -> Vec<String> {
    let mut rules = vec![
        CLAUDE_MCP_RULE.to_owned(),
        format!("Read({}/**)", claude_absolute_path(plugin_dir)),
    ];
    rules.extend(
        CLAUDE_PLUGIN_FILES
            .iter()
            .filter_map(|(path, _)| path.strip_prefix("skills/")?.strip_suffix("/SKILL.md"))
            .map(|skill| format!("Skill(magnesium:{skill})")),
    );
    rules.push("Bash(magnesium digest)".to_owned());
    rules
}

fn claude_absolute_path(path: &Path) -> String {
    let mut rule = String::from("/");
    for component in path.components() {
        match component {
            Component::Prefix(prefix) => match prefix.kind() {
                std::path::Prefix::Disk(drive) | std::path::Prefix::VerbatimDisk(drive) => {
                    rule.push('/');
                    rule.push(char::from(drive).to_ascii_lowercase());
                }
                _ => rule.push_str(&prefix.as_os_str().to_string_lossy().replace('\\', "/")),
            },
            Component::RootDir | Component::CurDir => {}
            part => {
                rule.push('/');
                rule.push_str(&part.as_os_str().to_string_lossy());
            }
        }
    }
    rule
}

fn enable_claude_plugin_here(
    root: &Path,
    rules: &[String],
    warnings: &mut Vec<String>,
) -> Result<Option<Vec<String>>, String> {
    let local = root.join(".claude/settings.local.json");
    crate::workspace::reject_symlink_components(&local, root)
        .map_err(|e| format!("{}: {e}", local.display()))?;
    let mut object = read_settings_object(&local)?;
    let plugins = object
        .entry("enabledPlugins")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or_else(|| format!("{}: enabledPlugins is not an object", local.display()))?;
    let enabled_now = match plugins.get(CLAUDE_PLUGIN_ID) {
        Some(Value::Bool(true)) => false,
        Some(Value::Bool(false)) => return Ok(None),
        _ => {
            plugins.insert(CLAUDE_PLUGIN_ID.to_owned(), Value::Bool(true));
            true
        }
    };
    let allow = object
        .entry("permissions")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .map(|permissions| permissions.entry("allow").or_insert_with(|| json!([])))
        .and_then(Value::as_array_mut);
    let mut added = Vec::new();
    match allow {
        Some(allow) => {
            for rule in rules {
                if !allow.contains(&json!(rule)) {
                    allow.push(json!(rule));
                    added.push(rule.clone());
                }
            }
        }
        None => warnings.push(format!(
            "warning: {}: permissions is not an object with an allow list, so Magnesium added no permission rules there; Claude Code will ask before Magnesium's tools run",
            local.display()
        )),
    }
    if enabled_now || !added.is_empty() {
        write_settings_object(&local, object)?;
    }
    Ok(Some(added))
}

fn setup_claude_plugin(
    root: &Path,
    plugin_dir: &Path,
    warnings: &mut Vec<String>,
) -> ClaudePluginStatus {
    if let Err(reason) = write_claude_plugin_files(plugin_dir) {
        return ClaudePluginStatus::Rejected { reason };
    }
    let Some(settings) = claude_settings_path() else {
        return ClaudePluginStatus::Rejected {
            reason: "no Claude Code settings directory (set HOME or CLAUDE_CONFIG_DIR)".to_owned(),
        };
    };
    let enabled_everywhere = match declare_claude_marketplace(&settings, plugin_dir) {
        Ok(enabled) => enabled,
        Err(reason) => return ClaudePluginStatus::Rejected { reason },
    };
    let local = root.join(".claude/settings.local.json");
    match enable_claude_plugin_here(root, &claude_permission_rules(plugin_dir), warnings) {
        Ok(Some(added_rules)) => ClaudePluginStatus::Enabled {
            settings,
            local,
            enabled_everywhere,
            added_rules,
        },
        Ok(None) => ClaudePluginStatus::Disabled { local },
        Err(reason) => ClaudePluginStatus::Rejected { reason },
    }
}

fn write_claude_plugin_files(plugin_dir: &Path) -> Result<(), String> {
    validate_claude_plugin_paths(plugin_dir)?;
    let mut writes = crate::workspace::AtomicWrites::default();
    for (relative, content) in CLAUDE_PLUGIN_FILES {
        let dest = plugin_dir.join(relative);
        dest.parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| match fs::read_to_string(&dest) {
                Ok(existing) if existing == *content => Ok(()),
                _ => writes.write_private(&dest, content.as_bytes()),
            })
            .map_err(|e| format!("could not write {}: {e}", dest.display()))?;
    }
    writes
        .finish()
        .map_err(|e| format!("could not flush {}: {e}", plugin_dir.display()))?;
    for relative in RETIRED_CLAUDE_PLUGIN_FILES {
        let gone = plugin_dir.join(relative);
        crate::workspace::reject_symlink_components(&gone, plugin_dir)
            .map_err(|e| format!("could not remove {}: {e}", gone.display()))?;
        if fs::symlink_metadata(&gone).is_ok_and(|m| m.file_type().is_file()) {
            fs::remove_file(&gone)
                .map_err(|e| format!("could not remove {}: {e}", gone.display()))?;
        }
    }
    Ok(())
}

pub(crate) fn refresh_claude_plugin(plugin_dir: &Path) -> Result<bool, String> {
    if !plugin_dir.exists() {
        return Ok(false);
    }
    write_claude_plugin_files(plugin_dir).map(|()| true)
}

fn validate_claude_plugin_paths(plugin_dir: &Path) -> Result<(), String> {
    let refuse = |path: &Path, problem: &str| {
        format!(
            "the managed Claude plugin path {} {problem}; replace it with a real directory or file, then rerun magnesium init",
            path.display()
        )
    };
    for (relative, _) in CLAUDE_PLUGIN_FILES {
        let destination = plugin_dir.join(relative);
        crate::workspace::reject_symlink_components(&destination, plugin_dir)
            .map_err(|error| refuse(&destination, &format!("is unsafe ({error})")))?;
        let mut current = destination.as_path();
        loop {
            match fs::symlink_metadata(current) {
                Ok(metadata) => {
                    #[cfg(windows)]
                    {
                        use std::os::windows::fs::MetadataExt;
                        if metadata.file_attributes() & 0x0000_0400 != 0 {
                            return Err(refuse(current, "is a reparse point"));
                        }
                    }
                    let expect_file = current == destination;
                    if expect_file && !metadata.is_file() {
                        return Err(refuse(current, "is not a regular file"));
                    }
                    if !expect_file && !metadata.is_dir() {
                        return Err(refuse(current, "is not a directory"));
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => {
                    return Err(refuse(current, &format!("cannot be inspected ({error})")));
                }
            }
            if current == plugin_dir {
                break;
            }
            current = current
                .parent()
                .ok_or_else(|| refuse(&destination, "has no managed root"))?;
        }
    }
    Ok(())
}

impl ClaudePluginStatus {
    fn print(&self) {
        match self {
            Self::Enabled {
                local,
                enabled_everywhere,
                added_rules,
                ..
            } => {
                println!(
                    "Claude Code plugin: enabled for this folder ({}); start a new Claude Code session here",
                    local.display()
                );
                if !added_rules.is_empty() {
                    println!(
                        "Claude Code plugin: allowed Magnesium's tools, plugin files and skills in .claude/settings.local.json"
                    );
                }
                if *enabled_everywhere {
                    println!(
                        "Claude Code plugin: your user settings also enable Magnesium in every folder; remove enabledPlugins.\"{CLAUDE_PLUGIN_ID}\" there to limit it to Magnesium folders"
                    );
                }
            }
            Self::Disabled { local } => println!(
                "Claude Code plugin: disabled for this folder by {}; that choice was kept",
                local.display()
            ),
            Self::Rejected { reason } => println!("Claude Code plugin: not enabled; {reason}"),
        }
    }

    fn to_json(&self) -> Value {
        match self {
            Self::Enabled {
                settings,
                local,
                enabled_everywhere,
                added_rules,
            } => json!({
                "status": "enabled",
                "plugin": CLAUDE_PLUGIN_ID,
                "user_settings": settings,
                "folder_settings": local,
                "enabled_everywhere": enabled_everywhere,
                "added_rules": added_rules,
            }),
            Self::Disabled { local } => {
                json!({"status": "disabled", "plugin": CLAUDE_PLUGIN_ID, "folder_settings": local})
            }
            Self::Rejected { reason } => json!({"status": "rejected", "reason": reason}),
        }
    }
}

#[derive(Debug)]
enum InitError {
    Io {
        action: &'static str,
        path: PathBuf,
        source: io::Error,
    },
    Config(ConfigError),
    Invalid(String),
}

impl fmt::Display for InitError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io {
                action,
                path,
                source,
            } => write!(formatter, "cannot {action} {}: {source}", path.display()),
            Self::Config(error) => error.fmt(formatter),
            Self::Invalid(message) => formatter.write_str(message),
        }
    }
}

impl Error for InitError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            Self::Config(error) => Some(error),
            Self::Invalid(_) => None,
        }
    }
}

impl From<ConfigError> for InitError {
    fn from(error: ConfigError) -> Self {
        Self::Config(error)
    }
}

enum LearnerState {
    Empty,
    Preserved,
}

struct InitReport {
    warnings: Vec<String>,
    root: PathBuf,
    created: Vec<PathBuf>,
    modified: Vec<PathBuf>,
    verified: Vec<PathBuf>,
    claude: Option<ClaudePluginStatus>,
    instructions_upgraded_from: Option<String>,
    learner_state: LearnerState,
}

impl InitReport {
    fn new(root: PathBuf) -> Self {
        Self {
            warnings: Vec::new(),
            root,
            created: Vec::new(),
            modified: Vec::new(),
            verified: Vec::new(),
            claude: None,
            instructions_upgraded_from: None,
            learner_state: LearnerState::Empty,
        }
    }

    fn created(&mut self, path: impl AsRef<Path>) {
        push_unique(&mut self.created, path.as_ref());
    }
    fn modified(&mut self, path: impl AsRef<Path>) {
        push_unique(&mut self.modified, path.as_ref());
    }
    fn verified(&mut self, path: impl AsRef<Path>) {
        push_unique(&mut self.verified, path.as_ref());
    }

    fn print(self) {
        for warning in &self.warnings {
            eprintln!("{warning}");
        }
        println!("Magnesium initialized at {}", self.root.display());
        for path in self.created {
            println!("created: {}", path.display());
        }
        for path in self.modified {
            println!("modified: {}", path.display());
        }
        for path in self.verified {
            println!("verified: {}", path.display());
        }
        if let Some(claude) = &self.claude {
            claude.print();
        }
        if let Some(previous) = &self.instructions_upgraded_from {
            println!(
                "instructions: upgraded to this version's teaching instructions (earlier bundle {previous} kept unchanged)"
            );
        }
        println!(
            "sessions: off until you type /magnesium:learn, /magnesium:papers or /magnesium:checks"
        );
        match self.learner_state {
            LearnerState::Empty => println!("learner state: empty"),
            LearnerState::Preserved => println!("learner state: preserved"),
        }
    }

    fn to_json(&self) -> Value {
        let strings = |paths: &[PathBuf]| {
            paths
                .iter()
                .map(|path| Value::String(path.display().to_string()))
                .collect::<Vec<_>>()
        };
        let mut value = json!({
            "root": self.root.display().to_string(),
            "warnings": self.warnings,
            "created": strings(&self.created),
            "modified": strings(&self.modified),
            "verified": strings(&self.verified),
            "sessions": "off_until_a_study_command",
            "learner_state": match self.learner_state {
                LearnerState::Empty => "empty",
                LearnerState::Preserved => "preserved",
            },
        });
        if let Some(claude) = &self.claude {
            value["claude"] = claude.to_json();
        }
        if let Some(previous) = &self.instructions_upgraded_from {
            value["instructions"] = json!({"status": "upgraded", "previous_bundle_hash": previous});
        }
        value
    }
}

fn push_unique(paths: &mut Vec<PathBuf>, path: &Path) {
    if !paths.iter().any(|existing| existing == path) {
        paths.push(path.to_path_buf());
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    #[test]
    fn claude_mcp_rule_names_the_bundled_plugin_and_its_server() {
        let bundled = |name: &str| -> serde_json::Value {
            let (_, content) = super::CLAUDE_PLUGIN_FILES
                .iter()
                .find(|(path, _)| *path == name)
                .expect("bundled Claude plugin file");
            serde_json::from_str(content).expect("bundled Claude plugin JSON")
        };
        let plugin = bundled(".claude-plugin/plugin.json");
        let mcp = bundled(".mcp.json");
        let servers = mcp["mcpServers"].as_object().expect("MCP servers");
        assert_eq!(servers.len(), 1, "{mcp}");
        let server = servers.keys().next().unwrap();
        let plugin = plugin["name"].as_str().expect("plugin name");
        assert_eq!(
            super::CLAUDE_MCP_RULE,
            format!("mcp__plugin_{plugin}_{server}__*")
        );
    }

    #[test]
    fn claude_read_rule_names_the_plugin_directory_from_the_filesystem_root() {
        #[cfg(unix)]
        let (directory, rule) = (
            "/Users/a b/Library/Application Support/magnesium/claude-plugin",
            "Read(//Users/a b/Library/Application Support/magnesium/claude-plugin/**)",
        );
        #[cfg(windows)]
        let (directory, rule) = (
            r"C:\Users\a b\AppData\Roaming\magnesium\claude-plugin",
            "Read(//c/Users/a b/AppData/Roaming/magnesium/claude-plugin/**)",
        );
        let rules = super::claude_permission_rules(Path::new(directory));
        assert!(rules.contains(&rule.to_owned()), "{rules:?}");
    }
}
