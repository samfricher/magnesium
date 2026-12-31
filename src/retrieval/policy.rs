use std::path::{Component, Path, PathBuf};
use std::sync::LazyLock;

use ignore::gitignore::{Gitignore, GitignoreBuilder};
use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::workspace::CONTROL_DIR;

const MAX_TEXT_BYTES: u64 = 16 * 1024 * 1024;
const MAX_PDF_BYTES: u64 = 64 * 1024 * 1024;

const LEFT_OUT_FOLDERS: &[&str] = &[
    ".git",
    ".hg",
    ".svn",
    ".claude",
    CONTROL_DIR,
    ".learn",
    ".ssh",
    ".gnupg",
    ".aws",
    ".azure",
    ".docker",
    ".kube",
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
    "site-packages",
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
    "deriveddata",
    "cmakefiles",
    ".dart_tool",
    ".terraform",
    ".eggs",
    ".ruff_cache",
    ".ipynb_checkpoints",
    ".rproj.user",
    "__macosx",
    "_assets",
    "site_libs",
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
pub(crate) const IMAGE_EXTENSIONS: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "webp", "heic", "heif", "tif", "tiff", "bmp", "svg", "eps",
];
pub(crate) const DOCUMENT_EXTENSIONS: &[&str] = &[
    "doc", "docx", "ppt", "pptx", "pages", "xls", "xlsx", "numbers", "odt", "odp", "ods", "rtf",
    "epub", "mobi", "djvu",
];
pub(crate) const PAGE_CODE_EXTENSIONS: &[&str] =
    &["css", "scss", "less", "js", "mjs", "cjs", "map"];
const PAGE_CODE_FOLDERS: &[&str] = &["_assets", "site_libs", "libs", "assets", "static", "vendor"];

static PRIVATE_NAME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?i)^(\.env(\..*)?|\.(envrc|netrc|npmrc|pypirc|htpasswd|pgpass|boto|dockercfg)",
        r"|kubeconfig|service-account\.json|id_(rsa|dsa|ecdsa|ed25519)",
        r"|.*\.(env|key|pem|p12|pfx|ppk|asc|gpg|pgp))$",
    ))
    .expect("the pattern is valid")
});
static MADE_BY_A_PROGRAM: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?i)^(\._.*|~\$.*|\.~lock\..*|.*\.lock|\.DS_Store|(eh)?thumbs\.db|desktop\.ini|Icon\r",
        r"|package-lock\.json|npm-shrinkwrap\.json|pnpm-lock\.yaml|go\.sum)$",
    ))
    .expect("the pattern is valid")
});
static PAGE_CODE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\.(css|scss|less|js|mjs|cjs|map|html?|json|xml|ya?ml)\b")
        .expect("the pattern is valid")
});
static GLOB_LETTER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[\[\]{}\\]").expect("the pattern is valid"));
const CREDENTIAL_WORDS: &[&str] = &[
    "credential",
    "credentials",
    "secret",
    "secrets",
    "token",
    "tokens",
    "key",
    "keys",
];

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum LeftOut {
    BuiltIn,
    #[serde(rename = "magnesiumignore")]
    Ignored,
    Link,
    OtherFolder,
    Outside,
    #[serde(rename = "sensitive")]
    PrivateName,
    #[serde(rename = "sensitive_content")]
    SecretText,
    TooLarge,
    Unreadable,
    Unsupported,
}

impl LeftOut {
    pub(super) fn is_by_name(self) -> bool {
        matches!(self, Self::BuiltIn | Self::Ignored | Self::PrivateName)
    }

    pub(crate) fn why(self) -> &'static str {
        match self {
            Self::BuiltIn => {
                "a program made it, or the folder it sits in, so search never reads it"
            }
            Self::Ignored => "the folder's ignore list, .magnesium/magnesiumignore, leaves it out",
            Self::Link => "it is a link, and search does not follow links",
            Self::OtherFolder => "it sits in a folder that is a project or study folder of its own",
            Self::Outside => "it is outside the study folder",
            Self::PrivateName => "its name looks like a password or key file",
            Self::SecretText => "its text looks like it holds a password or key",
            Self::TooLarge => "it is too large for search",
            Self::Unreadable => "it could not be opened",
            Self::Unsupported => {
                "search does not read this kind of file: it reads PDFs and every kind of text file"
            }
        }
    }
}

pub(crate) struct Policy {
    pub(super) root: PathBuf,
    ignored: Gitignore,
}

impl Policy {
    pub(crate) fn read(root: &Path) -> Result<Self, String> {
        let root = std::fs::canonicalize(root)
            .map_err(|error| format!("cannot resolve the study folder: {error}"))?;
        let list = root.join(CONTROL_DIR).join("magnesiumignore");
        let mut ignored = GitignoreBuilder::new(&root);
        if list.exists() || list.is_symlink() {
            let list = std::fs::read_to_string(&list)
                .map_err(|error| format!("cannot read magnesiumignore: {error}"))?;
            for name in list.lines().map(str::trim) {
                let name = name.strip_prefix("./").unwrap_or(name);
                let name = GLOB_LETTER.replace_all(name, r"\$0");
                ignored
                    .add_line(None, &name)
                    .map_err(|error| format!("cannot read magnesiumignore: {error}"))?;
            }
        }
        let ignored = ignored.build().map_err(|error| error.to_string())?;
        Ok(Self { root, ignored })
    }

    pub(super) fn by_name(&self, relative: &Path, is_folder: bool) -> Option<LeftOut> {
        let name = relative.file_name()?.to_string_lossy();
        let path = self.root.join(relative);
        if is_folder {
            if LEFT_OUT_FOLDERS.contains(&&*name.to_lowercase()) {
                return Some(LeftOut::BuiltIn);
            }
            if path.join(".git").exists() || path.join(CONTROL_DIR).exists() {
                return Some(LeftOut::OtherFolder);
            }
        } else if PRIVATE_NAME.is_match(&name) || credential_word(relative).is_some() {
            return Some(LeftOut::PrivateName);
        } else if MADE_BY_A_PROGRAM.is_match(&name)
            || PAGE_CODE.is_match(&name) && page_code_folder(&relative.to_string_lossy()).is_some()
        {
            return Some(LeftOut::BuiltIn);
        }
        let ignored = self.ignored.matched(&path, is_folder).is_ignore();
        ignored.then_some(LeftOut::Ignored)
    }

    pub(super) fn exclusion(&self, relative: &Path) -> Option<LeftOut> {
        let inside = |part| matches!(part, Component::Normal(_));
        if !relative.components().all(inside) {
            return Some(LeftOut::Outside);
        }
        relative
            .ancestors()
            .filter(|part| !part.as_os_str().is_empty())
            .find_map(|part| {
                let link = self.root.join(part).is_symlink();
                let is_folder = part != relative;
                link.then_some(LeftOut::Link)
                    .or_else(|| self.by_name(part, is_folder))
            })
    }
}

pub(crate) fn source_exclusion(root: &Path, relative: &Path) -> Result<Option<LeftOut>, String> {
    Ok(Policy::read(root)?.exclusion(relative))
}

pub(crate) fn has_extension(path: &Path, extensions: &[&str]) -> bool {
    let extension = path.extension().unwrap_or_default().to_string_lossy();
    extensions.contains(&&*extension.to_lowercase())
}

pub(crate) fn is_pdf(path: &Path) -> bool {
    has_extension(path, &["pdf"])
}

pub(super) fn by_kind(path: &Path, size: u64) -> Option<LeftOut> {
    let most = if is_pdf(path) {
        MAX_PDF_BYTES
    } else {
        MAX_TEXT_BYTES
    };
    if has_extension(path, IMAGE_EXTENSIONS) || has_extension(path, DOCUMENT_EXTENSIONS) {
        Some(LeftOut::Unsupported)
    } else {
        (size > most).then_some(LeftOut::TooLarge)
    }
}

fn credential_words(path: &Path) -> Vec<String> {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let stem = stem.to_lowercase();
    let words = stem.split(|c: char| !c.is_ascii_alphanumeric());
    words
        .filter(|word| CREDENTIAL_WORDS.contains(word))
        .map(str::to_owned)
        .collect()
}

pub(super) fn is_a_note_on_keys(path: &Path) -> bool {
    has_extension(path, NOTE_EXTENSIONS)
        && credential_words(path)
            .iter()
            .any(|word| word.starts_with("key"))
}

pub(super) fn credential_word(path: &Path) -> Option<String> {
    let never = [&["pdf"], DOCUMENT_EXTENSIONS, IMAGE_EXTENSIONS];
    if never.iter().any(|kinds| has_extension(path, kinds)) {
        return None;
    }
    let note = has_extension(path, NOTE_EXTENSIONS);
    let mut words = credential_words(path).into_iter();
    words.find(|word| !(note && word.starts_with("key")))
}

pub(crate) fn page_code_folder(path: &str) -> Option<String> {
    let parts = path.split('/').collect::<Vec<_>>();
    let folders = &parts[..parts.len() - 1];
    let at = folders
        .iter()
        .position(|part| PAGE_CODE_FOLDERS.contains(part) || part.ends_with("_files"))?;
    Some(parts[..=at].join("/"))
}
