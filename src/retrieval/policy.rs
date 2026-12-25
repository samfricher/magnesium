use std::ffi::OsStr;
use std::fs;
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};

use super::SourceError;
use super::text::starts_as_text;
use crate::workspace::CONTROL_DIR;

const MAX_IGNORE_BYTES: u64 = 1024 * 1024;
const MAX_IGNORE_RULES: usize = 4096;
const MAX_PATTERN_BYTES: usize = 4096;
pub(crate) const MAX_SOURCE_BYTES: usize = 16 * 1024 * 1024;
pub(crate) const MAX_PDF_SOURCE_BYTES: usize = 64 * 1024 * 1024;

const EXCLUDED_DIRECTORIES: &[&str] = &[
    ".git",
    ".claude",
    CONTROL_DIR,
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

pub(crate) const SUPPORTED_EXTENSIONS: &[&str] = &[
    "adoc", "bash", "c", "cc", "cpp", "css", "csv", "fish", "go", "h", "hpp", "htm", "html",
    "ipynb", "java", "js", "json", "jsx", "kt", "kts", "less", "md", "mdx", "mjs", "mts", "php",
    "ps1", "py", "qmd", "rb", "rmd", "rs", "rst", "scss", "sh", "sql", "swift", "tex", "toml",
    "ts", "tsx", "txt", "xml", "yaml", "yml", "zsh", "cjs", "cts",
];

const NOTE_EXTENSIONS: &[&str] = &[
    "md", "mdx", "markdown", "tex", "txt", "rst", "adoc", "qmd", "rmd", "htm", "html",
];

const DOCUMENT_EXTENSIONS: &[&str] = &[
    "pdf", "doc", "docx", "odt", "rtf", "pages", "ppt", "pptx", "odp", "xls", "xlsx", "ods",
    "numbers", "epub", "mobi", "djvu", "png", "jpg", "jpeg", "gif", "webp", "heic", "heif", "tif",
    "tiff", "bmp", "svg", "eps",
];

const PRIVATE_DIRECTORIES: &[&str] = &[".ssh", ".gnupg", ".aws", ".azure", ".docker", ".kube"];

const PRIVATE_FILES: &[&str] = &[
    ".env",
    ".envrc",
    ".netrc",
    ".npmrc",
    ".pypirc",
    ".htpasswd",
    ".pgpass",
    ".boto",
    ".dockercfg",
    "kubeconfig",
    "service-account.json",
    "id_rsa",
    "id_dsa",
    "id_ecdsa",
    "id_ed25519",
];

const PRIVATE_EXTENSIONS: &[&str] = &[
    "env", "key", "pem", "p12", "pfx", "ppk", "asc", "gpg", "pgp",
];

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

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SourceKind {
    Text,
    Pdf,
}

impl SourceKind {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Pdf => "pdf",
        }
    }

    pub(super) fn parse(name: &str) -> Self {
        if name == Self::Pdf.as_str() {
            Self::Pdf
        } else {
            Self::Text
        }
    }

    pub(crate) const fn size_limit(self) -> usize {
        match self {
            Self::Text => MAX_SOURCE_BYTES,
            Self::Pdf => MAX_PDF_SOURCE_BYTES,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ExclusionReason {
    BuiltIn,
    Magnesiumignore,
    NestedRepository,
    Sensitive(Option<&'static str>),
    Symlink,
    TooLarge,
    Unsupported,
    Unreadable,
    EscapesWorkspace,
}

impl ExclusionReason {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::BuiltIn => "built_in",
            Self::Magnesiumignore => "magnesiumignore",
            Self::NestedRepository => "nested_repository",
            Self::Sensitive(_) => "sensitive",
            Self::Symlink => "symlink",
            Self::TooLarge => "too_large",
            Self::Unsupported => "unsupported",
            Self::Unreadable => "unreadable",
            Self::EscapesWorkspace => "escapes_workspace",
        }
    }
}

pub(crate) struct Policy {
    pub(super) root: PathBuf,
    rules: Vec<IgnoreRule>,
}

impl Policy {
    pub(crate) fn read(root: &Path) -> Result<Self, SourceError> {
        let root = fs::canonicalize(root)
            .map_err(|error| SourceError::io("resolve the study folder", root, error))?;
        let control = root.join(CONTROL_DIR);
        match fs::symlink_metadata(&control) {
            Ok(metadata) if !metadata.is_dir() => {
                return Err(SourceError::Invalid(format!(
                    "{} is not a real folder",
                    control.display()
                )));
            }
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                return Err(SourceError::io("inspect", &control, error));
            }
            _ => {}
        }
        let rules = read_ignore_rules(&control.join("magnesiumignore"))?;
        Ok(Self { root, rules })
    }

    pub(super) fn folder_exclusion(&self, relative: &Path) -> Option<ExclusionReason> {
        let name = relative.file_name()?;
        if is_private_directory(name) {
            return Some(ExclusionReason::Sensitive(None));
        }
        if is_excluded_directory(name) {
            return Some(ExclusionReason::BuiltIn);
        }
        if rules_exclude(&self.rules, relative, true) {
            return Some(ExclusionReason::Magnesiumignore);
        }
        let folder = self.root.join(relative);
        for marker in [".git", CONTROL_DIR] {
            match fs::symlink_metadata(folder.join(marker)) {
                Ok(_) => return Some(ExclusionReason::NestedRepository),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(_) => return Some(ExclusionReason::Unreadable),
            }
        }
        None
    }

    pub(super) fn file_exclusion(&self, relative: &Path) -> Option<ExclusionReason> {
        if has_private_name(relative) {
            return Some(ExclusionReason::Sensitive(None));
        }
        if let Some(word) = credential_word_in_name(relative) {
            return Some(ExclusionReason::Sensitive(Some(word)));
        }
        rules_exclude(&self.rules, relative, false).then_some(ExclusionReason::Magnesiumignore)
    }

    pub(crate) fn exclusion(
        &self,
        relative: &Path,
    ) -> Result<Option<ExclusionReason>, SourceError> {
        let mut prefix = PathBuf::new();
        let mut components = relative.components().peekable();
        while let Some(component) = components.next() {
            let Component::Normal(name) = component else {
                return Ok(Some(ExclusionReason::EscapesWorkspace));
            };
            prefix.push(name);
            let is_file = components.peek().is_none();
            let path = self.root.join(&prefix);
            match fs::symlink_metadata(&path) {
                Ok(metadata) if metadata.file_type().is_symlink() => {
                    return Ok(Some(ExclusionReason::Symlink));
                }
                Ok(metadata) if !is_file && !metadata.is_dir() => {
                    return Ok(Some(ExclusionReason::Unsupported));
                }
                Err(error) if error.kind() != io::ErrorKind::NotFound => {
                    return Err(SourceError::io("inspect", &path, error));
                }
                _ => {}
            }
            let excluded = if is_file {
                self.file_exclusion(&prefix)
            } else {
                self.folder_exclusion(&prefix)
            };
            if excluded.is_some() {
                return Ok(excluded);
            }
        }
        Ok(None)
    }
}

pub(crate) fn source_exclusion(
    root: &Path,
    relative: &Path,
) -> Result<Option<ExclusionReason>, SourceError> {
    Policy::read(root)?.exclusion(relative)
}

pub(super) fn is_excluded_directory(name: &OsStr) -> bool {
    is_one_of(name, EXCLUDED_DIRECTORIES)
}

pub(super) fn is_private_directory(name: &OsStr) -> bool {
    is_one_of(name, PRIVATE_DIRECTORIES)
}

fn is_one_of(name: &OsStr, names: &[&str]) -> bool {
    name.to_str()
        .is_some_and(|name| names.iter().any(|known| name.eq_ignore_ascii_case(known)))
}

fn has_private_name(path: &Path) -> bool {
    let Some(name) = path.file_name() else {
        return false;
    };
    is_one_of(name, PRIVATE_FILES)
        || has_extension(path, PRIVATE_EXTENSIONS)
        || name
            .to_str()
            .is_some_and(|name| name.to_ascii_lowercase().starts_with(".env."))
}

pub(crate) fn has_extension(path: &Path, extensions: &[&str]) -> bool {
    path.extension()
        .is_some_and(|extension| is_one_of(extension, extensions))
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

pub(super) fn is_a_note(path: &Path) -> bool {
    has_extension(path, NOTE_EXTENSIONS)
}

fn credential_word_in_name(path: &Path) -> Option<&'static str> {
    if has_extension(path, DOCUMENT_EXTENSIONS) {
        return None;
    }
    let note = is_a_note(path);
    word_in_name(path, |word| !(note && is_key(word)))
}

pub(super) fn key_word_in_note_name(path: &Path) -> Option<&'static str> {
    is_a_note(path)
        .then(|| word_in_name(path, is_key))
        .flatten()
}

fn is_left_by_a_program(path: &Path) -> bool {
    let Some(name) = path.file_name() else {
        return false;
    };
    has_extension(path, &["lock"])
        || is_one_of(name, GENERATED_FILES)
        || name.to_str().is_some_and(|name| {
            ["._", "~$", ".~lock."]
                .iter()
                .any(|start| name.starts_with(start))
        })
}

pub(super) fn kind_to_read(path: &Path, size: u64) -> Result<SourceKind, ExclusionReason> {
    if is_left_by_a_program(path) {
        return Err(ExclusionReason::BuiltIn);
    }
    let kind = if has_extension(path, &["pdf"]) {
        SourceKind::Pdf
    } else {
        SourceKind::Text
    };
    if size > kind.size_limit() as u64 {
        return Err(ExclusionReason::TooLarge);
    }
    if kind == SourceKind::Pdf || has_extension(path, SUPPORTED_EXTENSIONS) {
        return Ok(kind);
    }
    if has_extension(path, DOCUMENT_EXTENSIONS) {
        return Err(ExclusionReason::Unsupported);
    }
    match starts_as_text(path) {
        Ok(true) => Ok(kind),
        Ok(false) => Err(ExclusionReason::Unsupported),
        Err(_) => Err(ExclusionReason::Unreadable),
    }
}

struct IgnoreRule {
    negated: bool,
    directory_only: bool,
    anchored: bool,
    segments: Vec<String>,
}

fn read_ignore_rules(path: &Path) -> Result<Vec<IgnoreRule>, SourceError> {
    let invalid = |line: Option<usize>, message: &str| {
        let line = line.map_or_else(String::new, |line| format!(" at line {line}"));
        SourceError::Invalid(format!(
            "invalid magnesiumignore {}{line}: {message}",
            path.display()
        ))
    };
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() => {}
        Ok(_) => {
            return Err(invalid(
                None,
                "file must be a regular file, not a symbolic link",
            ));
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(SourceError::io("inspect magnesiumignore", path, error)),
    }
    let mut contents = String::new();
    fs::File::open(path)
        .and_then(|file| {
            file.take(MAX_IGNORE_BYTES + 1)
                .read_to_string(&mut contents)
        })
        .map_err(|error| SourceError::io("read magnesiumignore", path, error))?;
    if contents.len() as u64 > MAX_IGNORE_BYTES {
        return Err(invalid(
            None,
            &format!("file exceeds the {MAX_IGNORE_BYTES}-byte limit"),
        ));
    }
    let mut rules = Vec::new();
    for (index, line) in contents.lines().enumerate() {
        let rule = parse_ignore_rule(line).map_err(|error| invalid(Some(index + 1), error))?;
        rules.extend(rule);
        if rules.len() > MAX_IGNORE_RULES {
            return Err(invalid(
                Some(index + 1),
                &format!("file exceeds the {MAX_IGNORE_RULES}-rule limit"),
            ));
        }
    }
    Ok(rules)
}

fn parse_ignore_rule(line: &str) -> Result<Option<IgnoreRule>, &'static str> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return Ok(None);
    }
    if line.len() > MAX_PATTERN_BYTES {
        return Err("pattern exceeds the 4096-byte limit");
    }
    let (negated, pattern) = line
        .strip_prefix('!')
        .map_or((false, line), |pattern| (true, pattern));
    let anchored = pattern.starts_with('/');
    let pattern = pattern.trim_start_matches('/');
    let directory_only = pattern.ends_with('/');
    let pattern = pattern.trim_end_matches('/');
    if pattern.is_empty() {
        return Err("pattern must name a workspace-relative path");
    }
    let segments: Vec<String> = pattern.split('/').map(ToOwned::to_owned).collect();
    if segments
        .iter()
        .any(|segment| matches!(segment.as_str(), "" | "." | ".."))
    {
        return Err("pattern cannot contain empty, `.` or `..` path segments");
    }
    Ok(Some(IgnoreRule {
        negated,
        directory_only,
        anchored,
        segments,
    }))
}

fn rules_exclude(rules: &[IgnoreRule], relative: &Path, is_directory: bool) -> bool {
    if rules.is_empty() {
        return false;
    }
    let Some(path) = relative
        .iter()
        .map(OsStr::to_str)
        .collect::<Option<Vec<_>>>()
    else {
        return false;
    };
    rules
        .iter()
        .rev()
        .find(|rule| rule.matches(&path, is_directory))
        .is_some_and(|rule| !rule.negated)
}

impl IgnoreRule {
    fn matches(&self, path: &[&str], is_directory: bool) -> bool {
        if self.directory_only && !is_directory {
            return false;
        }
        if self.anchored || self.segments.len() > 1 {
            segments_match(&self.segments, path)
        } else {
            path.iter()
                .any(|segment| wildcard_match(&self.segments[0], segment))
        }
    }
}

fn segments_match(pattern: &[String], path: &[&str]) -> bool {
    glob(
        pattern,
        path,
        |segment| segment == "**",
        |segment, name| wildcard_match(segment, name),
    )
}

fn wildcard_match(pattern: &str, value: &str) -> bool {
    glob(
        &pattern.chars().collect::<Vec<_>>(),
        &value.chars().collect::<Vec<_>>(),
        |character| *character == '*',
        |character, found| *character == '?' || character == found,
    )
}

fn glob<P, V>(
    pattern: &[P],
    value: &[V],
    is_star: impl Fn(&P) -> bool,
    matches: impl Fn(&P, &V) -> bool,
) -> bool {
    let (mut next, mut at) = (0, 0);
    let mut star = None;
    while at < value.len() {
        if next < pattern.len() && is_star(&pattern[next]) {
            star = Some((next, at));
            next += 1;
        } else if next < pattern.len() && matches(&pattern[next], &value[at]) {
            next += 1;
            at += 1;
        } else if let Some((place, retry)) = star {
            star = Some((place, retry + 1));
            next = place + 1;
            at = retry + 1;
        } else {
            return false;
        }
    }
    pattern[next..].iter().all(is_star)
}
