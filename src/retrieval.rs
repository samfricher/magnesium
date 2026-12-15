use std::error::Error;
use std::ffi::OsStr;
use std::fmt;
use std::fs;
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};

mod boundary;
pub(crate) mod catch_up;
mod chunking;
mod coordinator;
#[cfg(test)]
mod evaluation;
mod manifest;
mod readable;
mod search;
mod text;
mod watch;
pub(crate) use boundary::{RetrievalRequest, retrieve_workspace_sources};
pub(crate) use coordinator::CoordinatorBudget;
pub(crate) use coordinator::OperationCancellation;
pub(crate) use manifest::ManifestError;
pub(crate) use manifest::convert::worker_status as conversion_worker_status;
pub(crate) use manifest::extract::{real_key_in_note, sensitive_content, text_sensitivity};
pub(crate) use manifest::run_pdf_extractor;
pub(crate) use manifest::schema::{
    INDEX_DIAGNOSTIC_BUDGET, INDEX_INITIALIZATION_BUDGET, initialize_index,
    validate_index_integrity,
};
pub(crate) use manifest::source::{OpenSource, open_workspace_source};
pub(crate) use readable::run as run_searchable;
pub(crate) use text::decode_text;

pub(crate) const BACKGROUND_INDEX_OFF: &str = "MAGNESIUM_NO_BACKGROUND_INDEX";
const BACKGROUND_INDEX_LIMIT: std::time::Duration = std::time::Duration::from_secs(60 * 60);

pub(crate) fn run_index() -> std::process::ExitCode {
    let started = std::time::Instant::now();
    let result = std::env::current_dir()
        .map_err(|error| error.to_string())
        .and_then(|cwd| {
            crate::workspace::Workspace::discover(&cwd)
                .map_err(|error| error.to_string())?
                .ok_or_else(|| "this folder has no Magnesium workspace".to_owned())
        })
        .and_then(|workspace| {
            catch_up::index_folder(workspace.root(), BACKGROUND_INDEX_LIMIT)
                .map_err(|error| error.to_string())
        });
    match result {
        Ok(outcome) => {
            println!(
                "{}",
                serde_json::json!({
                    "outcome": outcome.as_str(),
                    "seconds": started.elapsed().as_secs_f64(),
                })
            );
            std::process::ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("magnesium: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}

pub(crate) fn background_indexing_on() -> bool {
    std::env::var_os(BACKGROUND_INDEX_OFF).is_none_or(|value| value != "1")
}

pub(crate) fn start_background_index(root: &Path) -> &'static str {
    if !background_indexing_on() {
        return "off";
    }
    let Ok(executable) = std::env::current_exe() else {
        return "not_started";
    };
    let mut command = std::process::Command::new(executable);
    command
        .args(["_internal", "index"])
        .current_dir(root)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    match command.spawn() {
        Ok(_) => "started",
        Err(_) => "not_started",
    }
}
pub(crate) use manifest::ranking::plain_letters;
pub(crate) use search::{MAX_RESULTS as MAX_SEARCH_RESULTS, SourceSearchRequest, query_words};

#[cfg(test)]
pub(crate) use manifest::status::SpanFact;
pub(crate) use manifest::status::{
    CandidateFacts, FactsInterest, FolderFiles, IndexedFile, Interval, ManifestRow,
    PreparationDisposition, SOURCES_EXCERPT_CHAR_CAP, SectionFact, folder_files, indexed_files,
    read_sections, sections_at,
};
#[cfg(test)]
pub(crate) mod manifest_test_facts {
    pub(crate) use super::manifest::status::{
        load_current_candidates, read_manifest_row, read_manifest_row_from,
    };
}

pub(crate) fn prepare_explicit_source(
    root: &Path,
    relative: &Path,
    interest: FactsInterest,
    cancellation: &OperationCancellation,
) -> Result<manifest::status::SelectedSourceSnapshot, ManifestError> {
    prepare_explicit_source_within(
        root,
        relative,
        interest,
        CoordinatorBudget::default(),
        cancellation,
    )
}

pub(crate) fn prepare_explicit_source_within(
    root: &Path,
    relative: &Path,
    interest: FactsInterest,
    budget: CoordinatorBudget,
    cancellation: &OperationCancellation,
) -> Result<manifest::status::SelectedSourceSnapshot, ManifestError> {
    cancellation.check()?;
    #[cfg(test)]
    crate::request::test_checkpoint("explicit_source_before_prepare");
    cancellation.check()?;
    let index = crate::workspace::source_index_path(root);
    let (preparation, published) = match coordinator::prepare_explicit_source_query(
        root,
        &index,
        relative,
        budget,
        cancellation,
    ) {
        Ok(prepared) => (
            match prepared.reconciliation {
                coordinator::ReconciliationOutcome::Reconciled => PreparationDisposition::Complete,
                coordinator::ReconciliationOutcome::DeferredBudget => {
                    PreparationDisposition::DeferredBudget
                }
                coordinator::ReconciliationOutcome::DeferredConcurrentUpdate => {
                    PreparationDisposition::DeferredConcurrentUpdate
                }
            },
            None,
        ),
        Err(ManifestError::PdfContentPublished(failure)) => {
            (PreparationDisposition::PdfContentFailure, Some(failure))
        }
        Err(ManifestError::SourceFailurePublished(error)) => return Err(*error),
        Err(error) => return Err(error),
    };
    cancellation.check()?;
    manifest::status::read_selected_facts(
        &index,
        relative,
        interest,
        preparation,
        published.as_ref(),
        cancellation,
    )
}

const MAX_MAGNESIUMIGNORE_BYTES: usize = 1024 * 1024;
const MAX_MAGNESIUMIGNORE_RULES: usize = 4096;
const MAX_PATTERN_BYTES: usize = 4096;
pub(crate) const MAX_SOURCE_BYTES: usize = 16 * 1024 * 1024;
pub(crate) const MAX_PDF_SOURCE_BYTES: usize = 64 * 1024 * 1024;
pub(crate) const EXPORT_BOUNDARY_MARKER: &str = ".magnesium-export";

const EXCLUDED_DIRECTORIES: &[&str] = &[
    ".git",
    crate::workspace::CONTROL_DIR,
    ".learn",
    "node_modules",
    "vendor",
    "target",
    "build",
    "dist",
    "out",
    ".cache",
    "__pycache__",
    ".venv",
    "venv",
    ".tox",
    ".mypy_cache",
    ".pytest_cache",
    ".next",
    ".nuxt",
    ".gradle",
    "coverage",
    "dist-newstyle",
    ".stack-work",
    ".cabal-sandbox",
    "_build",
    "_opam",
    "elm-stuff",
    ".lake",
    ".build",
    "DerivedData",
    "CMakeFiles",
    ".dart_tool",
    ".terraform",
    ".eggs",
    ".ruff_cache",
    ".ipynb_checkpoints",
    ".Rproj.user",
    ".hg",
    ".svn",
    "__MACOSX",
];

const GENERATED_FILES: &[&str] = &[
    ".DS_Store",
    "Thumbs.db",
    "ehthumbs.db",
    "desktop.ini",
    "Icon\r",
    "package-lock.json",
    "npm-shrinkwrap.json",
    "pnpm-lock.yaml",
    "go.sum",
];

const SUPPORTED_EXTENSIONS: &[&str] = &[
    "adoc", "bash", "c", "cc", "cpp", "css", "csv", "fish", "go", "h", "hpp", "htm", "html",
    "ipynb", "java", "js", "json", "jsx", "kt", "kts", "less", "md", "mdx", "mjs", "mts", "php",
    "ps1", "py", "qmd", "rb", "rmd", "rs", "rst", "scss", "sh", "sql", "swift", "tex", "toml",
    "ts", "tsx", "txt", "xml", "yaml", "yml", "zsh", "cjs", "cts",
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SourceKind {
    Text,
    Pdf,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SensitivityClass {
    Environment,
    Credential,
    PrivateKey,
}

impl SensitivityClass {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Environment => "environment",
            Self::Credential => "credential",
            Self::PrivateKey => "private_key",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum ExclusionReason {
    BuiltIn,
    Magnesiumignore,
    NestedRepository,
    PrivateExport,
    Sensitive(SensitivityClass),
    Symlink,
    TooLarge { size: u64, maximum: u64 },
    Unsupported,
    Unreadable(io::ErrorKind),
    EscapesWorkspace,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum DiscoveryDisposition {
    Source(SourceKind),
    Excluded(ExclusionReason),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct DiscoveryEntry {
    pub(crate) relative_path: PathBuf,
    pub(crate) size: Option<u64>,
    pub(crate) disposition: DiscoveryDisposition,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct DiscoveryReport {
    pub(crate) workspace_root: PathBuf,
    pub(crate) entries: Vec<DiscoveryEntry>,
}

#[derive(Debug)]
pub(crate) enum DiscoveryError {
    Io {
        action: &'static str,
        path: PathBuf,
        source: io::Error,
    },
    InvalidMagnesiumignore {
        path: PathBuf,
        line: Option<usize>,
        message: String,
    },
    InvalidWorkspace {
        path: PathBuf,
        message: String,
    },
}

impl fmt::Display for DiscoveryError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io {
                action,
                path,
                source,
            } => write!(formatter, "cannot {action} {}: {source}", path.display()),
            Self::InvalidMagnesiumignore {
                path,
                line: Some(line),
                message,
            } => write!(
                formatter,
                "invalid magnesiumignore {} at line {line}: {message}",
                path.display()
            ),
            Self::InvalidMagnesiumignore {
                path,
                line: None,
                message,
            } => write!(
                formatter,
                "invalid magnesiumignore {}: {message}",
                path.display()
            ),
            Self::InvalidWorkspace { path, message } => {
                write!(
                    formatter,
                    "invalid discovery workspace {}: {message}",
                    path.display()
                )
            }
        }
    }
}

impl Error for DiscoveryError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            Self::InvalidMagnesiumignore { .. } | Self::InvalidWorkspace { .. } => None,
        }
    }
}

#[cfg(test)]
pub(crate) fn discover_root(root: &Path) -> Result<DiscoveryReport, DiscoveryError> {
    let workspace_root = fs::canonicalize(root).map_err(|source| DiscoveryError::Io {
        action: "resolve discovery workspace",
        path: root.to_path_buf(),
        source,
    })?;
    if !workspace_root.is_dir() {
        return Err(DiscoveryError::InvalidWorkspace {
            path: workspace_root,
            message: "workspace root is not a directory".to_owned(),
        });
    }
    reject_symlinked_control(&workspace_root)?;
    if export_boundary_exists(&workspace_root).map_err(|source| DiscoveryError::Io {
        action: "inspect workspace export boundary",
        path: workspace_root.clone(),
        source,
    })? {
        return Ok(DiscoveryReport {
            workspace_root,
            entries: vec![excluded(
                PathBuf::from("."),
                None,
                ExclusionReason::PrivateExport,
            )],
        });
    }
    let rules = read_magnesiumignore(&workspace_root)?;
    let mut report = DiscoveryReport {
        workspace_root: workspace_root.clone(),
        entries: Vec::new(),
    };
    walk_directory(
        &workspace_root,
        Path::new(""),
        &workspace_root,
        &rules,
        &mut report.entries,
    );
    Ok(report)
}

fn reject_symlinked_control(root: &Path) -> Result<(), DiscoveryError> {
    let control = root.join(crate::workspace::CONTROL_DIR);
    match fs::symlink_metadata(&control) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            Err(DiscoveryError::InvalidWorkspace {
                path: control,
                message: format!("{} is a symbolic link", crate::workspace::CONTROL_DIR),
            })
        }
        Ok(metadata) if !metadata.is_dir() => Err(DiscoveryError::InvalidWorkspace {
            path: control,
            message: format!("{} is not a directory", crate::workspace::CONTROL_DIR),
        }),
        Ok(_) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(source) => Err(DiscoveryError::Io {
            action: "inspect workspace control directory",
            path: control,
            source,
        }),
    }
}

pub(crate) fn source_relative_path_is_excluded(
    workspace_root: &Path,
    relative: &Path,
) -> Result<bool, DiscoveryError> {
    source_exclusion(workspace_root, relative).map(|reason| reason.is_some())
}

pub(crate) fn source_exclusion(
    workspace_root: &Path,
    relative: &Path,
) -> Result<Option<ExclusionReason>, DiscoveryError> {
    let workspace_root = fs::canonicalize(workspace_root).map_err(|source| DiscoveryError::Io {
        action: "resolve discovery workspace",
        path: workspace_root.to_path_buf(),
        source,
    })?;
    reject_symlinked_control(&workspace_root)?;
    if export_boundary_exists(&workspace_root).map_err(|source| DiscoveryError::Io {
        action: "inspect workspace export boundary",
        path: workspace_root.clone(),
        source,
    })? {
        return Ok(Some(ExclusionReason::PrivateExport));
    }
    let rules = read_magnesiumignore(&workspace_root)?;
    let components: Vec<Component> = relative.components().collect();
    let mut prefix = PathBuf::new();
    for (index, component) in components.iter().enumerate() {
        let Component::Normal(name) = component else {
            return Ok(Some(ExclusionReason::EscapesWorkspace));
        };
        prefix.push(name);
        let component_path = workspace_root.join(&prefix);
        match fs::symlink_metadata(&component_path) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                return Ok(Some(ExclusionReason::Symlink));
            }
            Ok(metadata) if index + 1 < components.len() && !metadata.is_dir() => {
                return Ok(Some(ExclusionReason::Unsupported));
            }
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(source) => {
                return Err(DiscoveryError::Io {
                    action: "inspect source component",
                    path: component_path,
                    source,
                });
            }
        }
        if index + 1 < components.len() {
            if let Some(sensitivity) = classify_sensitive_directory(name) {
                return Ok(Some(ExclusionReason::Sensitive(sensitivity)));
            }
            if is_excluded_directory(name) {
                return Ok(Some(ExclusionReason::BuiltIn));
            }
            if rules_exclude(&rules, &prefix, true) {
                return Ok(Some(ExclusionReason::Magnesiumignore));
            }
            match excluded_source_boundary(&component_path) {
                Ok(Some(reason)) => return Ok(Some(reason)),
                Ok(None) => {}
                Err(source) => {
                    return Err(DiscoveryError::Io {
                        action: "inspect excluded source boundary",
                        path: component_path,
                        source,
                    });
                }
            }
        } else if let Some(sensitivity) = classify_sensitivity(&prefix) {
            return Ok(Some(ExclusionReason::Sensitive(sensitivity)));
        } else if rules_exclude(&rules, &prefix, false) {
            return Ok(Some(ExclusionReason::Magnesiumignore));
        }
    }
    Ok(None)
}

#[cfg(test)]
fn walk_directory(
    root: &Path,
    relative_directory: &Path,
    directory: &Path,
    rules: &[IgnoreRule],
    entries: &mut Vec<DiscoveryEntry>,
) {
    let iterator = match fs::read_dir(directory) {
        Ok(iterator) => iterator,
        Err(error) => {
            entries.push(excluded(
                display_relative(relative_directory),
                None,
                ExclusionReason::Unreadable(error.kind()),
            ));
            return;
        }
    };
    let mut children = Vec::new();
    for child in iterator {
        match child {
            Ok(child) => children.push(child),
            Err(error) => entries.push(excluded(
                display_relative(relative_directory),
                None,
                ExclusionReason::Unreadable(error.kind()),
            )),
        }
    }
    children.sort_by_key(fs::DirEntry::file_name);

    for child in children {
        let path = child.path();
        let relative = relative_directory.join(child.file_name());
        let metadata = match fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            Err(error) => {
                entries.push(excluded(
                    relative,
                    None,
                    ExclusionReason::Unreadable(error.kind()),
                ));
                continue;
            }
        };
        let file_type = metadata.file_type();
        if file_type.is_symlink() {
            entries.push(excluded(relative, None, ExclusionReason::Symlink));
        } else if file_type.is_dir() {
            walk_child_directory(root, &relative, &path, rules, entries);
        } else if file_type.is_file() {
            classify_file(root, &relative, metadata.len(), rules, entries);
        } else {
            entries.push(excluded(
                relative,
                Some(metadata.len()),
                ExclusionReason::Unsupported,
            ));
        }
    }
}

#[cfg(test)]
fn walk_child_directory(
    root: &Path,
    relative: &Path,
    path: &Path,
    rules: &[IgnoreRule],
    entries: &mut Vec<DiscoveryEntry>,
) {
    let Some(name) = relative.file_name() else {
        entries.push(excluded(
            relative.to_path_buf(),
            None,
            ExclusionReason::Unsupported,
        ));
        return;
    };
    if let Some(sensitivity) = classify_sensitive_directory(name) {
        entries.push(excluded(
            relative.to_path_buf(),
            None,
            ExclusionReason::Sensitive(sensitivity),
        ));
        return;
    }
    if is_excluded_directory(name) {
        entries.push(excluded(
            relative.to_path_buf(),
            None,
            ExclusionReason::BuiltIn,
        ));
        return;
    }
    match excluded_source_boundary(path) {
        Ok(Some(reason)) => {
            entries.push(excluded(relative.to_path_buf(), None, reason));
            return;
        }
        Ok(None) => {}
        Err(error) => {
            entries.push(excluded(
                relative.to_path_buf(),
                None,
                ExclusionReason::Unreadable(error.kind()),
            ));
            return;
        }
    }
    if rules_exclude(rules, relative, true) {
        entries.push(excluded(
            relative.to_path_buf(),
            None,
            ExclusionReason::Magnesiumignore,
        ));
        return;
    }
    match fs::canonicalize(path) {
        Ok(canonical) if canonical.starts_with(root) => {
            walk_directory(root, relative, path, rules, entries);
        }
        Ok(_) => entries.push(excluded(
            relative.to_path_buf(),
            None,
            ExclusionReason::EscapesWorkspace,
        )),
        Err(error) => entries.push(excluded(
            relative.to_path_buf(),
            None,
            ExclusionReason::Unreadable(error.kind()),
        )),
    }
}

fn classify_file(
    root: &Path,
    relative: &Path,
    size: u64,
    rules: &[IgnoreRule],
    entries: &mut Vec<DiscoveryEntry>,
) {
    if let Some(sensitivity) = classify_sensitivity(relative) {
        entries.push(excluded(
            relative.to_path_buf(),
            Some(size),
            ExclusionReason::Sensitive(sensitivity),
        ));
        return;
    }
    if rules_exclude(rules, relative, false) {
        entries.push(excluded(
            relative.to_path_buf(),
            Some(size),
            ExclusionReason::Magnesiumignore,
        ));
        return;
    }
    entries.push(match kind_to_read(&root.join(relative), size) {
        Ok(kind) => DiscoveryEntry {
            relative_path: relative.to_path_buf(),
            size: Some(size),
            disposition: DiscoveryDisposition::Source(kind),
        },
        Err(reason) => excluded(relative.to_path_buf(), Some(size), reason),
    });
}

fn excluded(relative_path: PathBuf, size: Option<u64>, reason: ExclusionReason) -> DiscoveryEntry {
    DiscoveryEntry {
        relative_path,
        size,
        disposition: DiscoveryDisposition::Excluded(reason),
    }
}

fn display_relative(relative: &Path) -> PathBuf {
    if relative.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        relative.to_path_buf()
    }
}

fn excluded_source_boundary(path: &Path) -> io::Result<Option<ExclusionReason>> {
    if export_boundary_exists(path)? {
        return Ok(Some(ExclusionReason::PrivateExport));
    }
    for (marker, reason) in [
        (".git", ExclusionReason::NestedRepository),
        (
            crate::workspace::CONTROL_DIR,
            ExclusionReason::NestedRepository,
        ),
    ] {
        match fs::symlink_metadata(path.join(marker)) {
            Ok(_) => return Ok(Some(reason)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    Ok(None)
}

fn export_boundary_exists(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path.join(EXPORT_BOUNDARY_MARKER)) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

fn is_excluded_directory(name: &OsStr) -> bool {
    name.to_str().is_some_and(|name| {
        EXCLUDED_DIRECTORIES
            .iter()
            .any(|excluded| name.eq_ignore_ascii_case(excluded))
    })
}

fn classify_sensitivity(path: &Path) -> Option<SensitivityClass> {
    let name = path.file_name()?.to_str()?.to_ascii_lowercase();
    let extension = extension_of(path);
    if name == ".env"
        || name.starts_with(".env.")
        || name == ".envrc"
        || extension.as_deref() == Some("env")
    {
        return Some(SensitivityClass::Environment);
    }
    if matches!(
        name.as_str(),
        ".netrc"
            | ".npmrc"
            | ".pypirc"
            | ".htpasswd"
            | ".pgpass"
            | ".boto"
            | ".dockercfg"
            | "kubeconfig"
            | "service-account.json"
    ) {
        return Some(SensitivityClass::Credential);
    }
    if extension.as_deref().is_some_and(|extension| {
        matches!(
            extension,
            "key" | "pem" | "p12" | "pfx" | "ppk" | "asc" | "gpg" | "pgp"
        )
    }) || matches!(
        name.as_str(),
        "id_rsa" | "id_dsa" | "id_ecdsa" | "id_ed25519"
    ) {
        return Some(SensitivityClass::PrivateKey);
    }
    credential_word_in_name(path).map(|_| SensitivityClass::Credential)
}

const CREDENTIAL_NAME_WORDS: &[&str] = &[
    "credential",
    "credentials",
    "key",
    "keys",
    "secret",
    "secrets",
    "token",
    "tokens",
];

const NOTE_EXTENSIONS: &[&str] = &[
    "md", "mdx", "markdown", "tex", "txt", "rst", "adoc", "qmd", "rmd", "htm", "html",
];

const DOCUMENT_EXTENSIONS: &[&str] = &[
    "pdf", "doc", "docx", "odt", "rtf", "pages", "ppt", "pptx", "odp", "xls", "xlsx", "ods",
    "numbers", "epub", "mobi", "djvu", "png", "jpg", "jpeg", "gif", "webp", "heic", "heif", "tif",
    "tiff", "bmp", "svg", "eps",
];

const SHORTEST_KEY: usize = 24;

fn extension_of(path: &Path) -> Option<String> {
    Some(path.extension()?.to_str()?.to_ascii_lowercase())
}

fn extension_is_one_of(path: &Path, extensions: &[&str]) -> bool {
    extension_of(path).is_some_and(|extension| extensions.contains(&extension.as_str()))
}

fn word_in_name(path: &Path, applies: impl Fn(&str) -> bool) -> Option<&'static str> {
    let stem = path.file_stem()?.to_str()?.to_ascii_lowercase();
    stem.split(|character: char| !character.is_ascii_alphanumeric())
        .find_map(|part| {
            CREDENTIAL_NAME_WORDS
                .iter()
                .copied()
                .find(|word| *word == part && applies(word))
        })
}

fn is_key(word: &str) -> bool {
    matches!(word, "key" | "keys")
}

fn is_a_note(path: &Path) -> bool {
    extension_is_one_of(path, NOTE_EXTENSIONS)
}

pub(crate) fn credential_word_in_name(path: &Path) -> Option<&'static str> {
    if extension_is_one_of(path, DOCUMENT_EXTENSIONS) {
        return None;
    }
    let note = is_a_note(path);
    word_in_name(path, |word| !(note && is_key(word)))
}

pub(crate) fn key_word_in_note_name(path: &Path) -> Option<&'static str> {
    is_a_note(path)
        .then(|| word_in_name(path, is_key))
        .flatten()
}

pub(crate) fn has_a_line_like_a_key(text: &str) -> bool {
    text.lines()
        .map(|line| line.trim().trim_matches(['`', '"', '\'']))
        .any(|line| {
            let signed = line.starts_with("eyJ") && line.split('.').count() == 3;
            line.bytes().all(|byte| {
                byte.is_ascii_alphanumeric()
                    || matches!(byte, b'-' | b'_' | b'+' | b'/' | b'=')
                    || (signed && byte == b'.')
            }) && line.bytes().filter(u8::is_ascii_alphanumeric).count() >= SHORTEST_KEY
        })
}

fn is_left_by_a_program(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(OsStr::to_str) else {
        return false;
    };
    ["._", "~$", ".~lock."]
        .iter()
        .any(|start| name.starts_with(start))
        || extension_is_one_of(path, &["lock"])
        || GENERATED_FILES
            .iter()
            .any(|generated| name.eq_ignore_ascii_case(generated))
}

fn classify_sensitive_directory(name: &OsStr) -> Option<SensitivityClass> {
    match name.to_str()?.to_ascii_lowercase().as_str() {
        ".ssh" | ".gnupg" => Some(SensitivityClass::PrivateKey),
        ".aws" | ".azure" | ".docker" | ".kube" => Some(SensitivityClass::Credential),
        _ => None,
    }
}

pub(crate) fn kind_to_read(path: &Path, size: u64) -> Result<SourceKind, ExclusionReason> {
    if is_left_by_a_program(path) {
        return Err(ExclusionReason::BuiltIn);
    }
    let pdf = extension_is_one_of(path, &["pdf"]);
    let maximum = if pdf {
        MAX_PDF_SOURCE_BYTES
    } else {
        MAX_SOURCE_BYTES
    } as u64;
    if size > maximum {
        return Err(ExclusionReason::TooLarge { size, maximum });
    }
    if pdf {
        return Ok(SourceKind::Pdf);
    }
    if extension_is_one_of(path, SUPPORTED_EXTENSIONS) {
        return Ok(SourceKind::Text);
    }
    if extension_is_one_of(path, DOCUMENT_EXTENSIONS) {
        return Err(ExclusionReason::Unsupported);
    }
    match text::starts_as_text(path) {
        Ok(true) => Ok(SourceKind::Text),
        Ok(false) => Err(ExclusionReason::Unsupported),
        Err(error) => Err(ExclusionReason::Unreadable(error.kind())),
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct IgnoreRule {
    negated: bool,
    directory_only: bool,
    anchored: bool,
    segments: Vec<String>,
}

fn read_magnesiumignore(root: &Path) -> Result<Vec<IgnoreRule>, DiscoveryError> {
    let path = root
        .join(crate::workspace::CONTROL_DIR)
        .join("magnesiumignore");
    let metadata = match fs::symlink_metadata(&path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(source) => {
            return Err(DiscoveryError::Io {
                action: "inspect magnesiumignore",
                path,
                source,
            });
        }
    };
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err(DiscoveryError::InvalidMagnesiumignore {
            path,
            line: None,
            message: "file must be a regular file, not a symbolic link".to_owned(),
        });
    }
    if metadata.len() > MAX_MAGNESIUMIGNORE_BYTES as u64 {
        return Err(DiscoveryError::InvalidMagnesiumignore {
            path,
            line: None,
            message: format!("file exceeds the {MAX_MAGNESIUMIGNORE_BYTES}-byte limit"),
        });
    }
    let mut contents = String::new();
    fs::File::open(&path)
        .and_then(|file| {
            file.take((MAX_MAGNESIUMIGNORE_BYTES + 1) as u64)
                .read_to_string(&mut contents)
        })
        .map_err(|source| DiscoveryError::Io {
            action: "read magnesiumignore",
            path: path.clone(),
            source,
        })?;
    if contents.len() > MAX_MAGNESIUMIGNORE_BYTES {
        return Err(DiscoveryError::InvalidMagnesiumignore {
            path,
            line: None,
            message: format!("file exceeds the {MAX_MAGNESIUMIGNORE_BYTES}-byte limit"),
        });
    }

    let mut rules = Vec::new();
    for (index, line) in contents.lines().enumerate() {
        let rule =
            parse_ignore_rule(line).map_err(|message| DiscoveryError::InvalidMagnesiumignore {
                path: path.clone(),
                line: Some(index + 1),
                message,
            })?;
        if let Some(rule) = rule {
            if rules.len() == MAX_MAGNESIUMIGNORE_RULES {
                return Err(DiscoveryError::InvalidMagnesiumignore {
                    path,
                    line: Some(index + 1),
                    message: format!("file exceeds the {MAX_MAGNESIUMIGNORE_RULES}-rule limit"),
                });
            }
            rules.push(rule);
        }
    }
    Ok(rules)
}

fn parse_ignore_rule(line: &str) -> Result<Option<IgnoreRule>, String> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return Ok(None);
    }
    if line.len() > MAX_PATTERN_BYTES {
        return Err(format!(
            "pattern exceeds the {MAX_PATTERN_BYTES}-byte limit"
        ));
    }
    let (negated, pattern) = line
        .strip_prefix('!')
        .map_or((false, line), |pattern| (true, pattern));
    let anchored = pattern.starts_with('/');
    let pattern = pattern.trim_start_matches('/');
    let directory_only = pattern.ends_with('/');
    let pattern = pattern.trim_end_matches('/');
    if pattern.is_empty() {
        return Err("pattern must name a workspace-relative path".to_owned());
    }
    let segments: Vec<String> = pattern.split('/').map(ToOwned::to_owned).collect();
    if segments
        .iter()
        .any(|segment| segment.is_empty() || matches!(segment.as_str(), "." | ".."))
    {
        return Err("pattern cannot contain empty, `.` or `..` path segments".to_owned());
    }
    Ok(Some(IgnoreRule {
        negated,
        directory_only,
        anchored,
        segments,
    }))
}

fn rules_exclude(rules: &[IgnoreRule], relative: &Path, is_directory: bool) -> bool {
    let Some(path) = path_segments(relative) else {
        return false;
    };
    rules.iter().fold(false, |excluded, rule| {
        if rule.matches(&path, is_directory) {
            !rule.negated
        } else {
            excluded
        }
    })
}

impl IgnoreRule {
    fn matches(&self, path: &[String], is_directory: bool) -> bool {
        if self.directory_only && !is_directory {
            return false;
        }
        if self.anchored || self.segments.len() > 1 {
            match_segments(&self.segments, path)
        } else {
            path.iter()
                .any(|segment| wildcard_match(&self.segments[0], segment))
        }
    }
}

fn path_segments(path: &Path) -> Option<Vec<String>> {
    path.components()
        .map(|component| match component {
            Component::Normal(value) => value.to_str().map(ToOwned::to_owned),
            _ => None,
        })
        .collect()
}

fn match_segments(pattern: &[String], path: &[String]) -> bool {
    let (mut pattern_index, mut path_index) = (0, 0);
    let (mut globstar, mut retry_path) = (None, 0);
    while path_index < path.len() {
        if pattern_index < pattern.len()
            && pattern[pattern_index] != "**"
            && wildcard_match(&pattern[pattern_index], &path[path_index])
        {
            pattern_index += 1;
            path_index += 1;
        } else if pattern_index < pattern.len() && pattern[pattern_index] == "**" {
            globstar = Some(pattern_index);
            retry_path = path_index;
            pattern_index += 1;
        } else if let Some(star) = globstar {
            retry_path += 1;
            path_index = retry_path;
            pattern_index = star + 1;
        } else {
            return false;
        }
    }
    pattern[pattern_index..]
        .iter()
        .all(|segment| segment == "**")
}

fn wildcard_match(pattern: &str, value: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let value: Vec<char> = value.chars().collect();
    let (mut pattern_index, mut value_index) = (0, 0);
    let (mut star, mut retry_value) = (None, 0);
    while value_index < value.len() {
        if pattern_index < pattern.len() && pattern[pattern_index] == '*' {
            star = Some(pattern_index);
            retry_value = value_index;
            pattern_index += 1;
        } else if pattern_index < pattern.len()
            && (pattern[pattern_index] == '?' || pattern[pattern_index] == value[value_index])
        {
            pattern_index += 1;
            value_index += 1;
        } else if let Some(star_index) = star {
            retry_value += 1;
            value_index = retry_value;
            pattern_index = star_index + 1;
        } else {
            return false;
        }
    }
    pattern[pattern_index..].iter().all(|value| *value == '*')
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod learner_workspace_boundary_tests {
    use super::*;
    #[test]
    fn nested_initialized_workspace_is_not_parent_source_material() {
        let root =
            std::env::temp_dir().join(crate::learner::store::new_id("source-scope").unwrap());
        fs::create_dir_all(root.join("course").join(crate::workspace::CONTROL_DIR)).unwrap();
        fs::write(root.join("course/private.md"), "another learner workspace").unwrap();
        fs::write(root.join("shared.md"), "parent material").unwrap();
        assert!(source_relative_path_is_excluded(&root, Path::new("course/private.md")).unwrap());
        assert!(!source_relative_path_is_excluded(&root, Path::new("shared.md")).unwrap());
        assert_eq!(
            excluded_source_boundary(&root.join("course")).unwrap(),
            Some(ExclusionReason::NestedRepository)
        );
        fs::remove_dir_all(root).unwrap();
    }
}
