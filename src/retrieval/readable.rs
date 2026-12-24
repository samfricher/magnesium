use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::process::ExitCode;

use serde_json::{Value, json};

use super::chunking::chunk_text;
use super::policy::{
    ExclusionReason, SourceKind, is_a_note, key_word_in_note_name, kind_to_read, source_exclusion,
};
use super::secrets::{has_real_key, has_secret, text_has_secret};
use super::text::decode_text;
use super::{convert, pdf};
use crate::request::OperationCancellation;
use crate::workspace::Workspace;

struct Verdict {
    path: String,
    searchable: bool,
    reason: Option<&'static str>,
    word: Option<&'static str>,
    detail: String,
    pages: Option<usize>,
    pages_without_text: Option<usize>,
}

impl Verdict {
    fn yes(path: &str) -> Self {
        Self {
            path: path.to_owned(),
            searchable: true,
            reason: None,
            word: None,
            detail: "Search reads it.".to_owned(),
            pages: None,
            pages_without_text: None,
        }
    }

    fn no(path: &str, reason: &'static str, detail: &str) -> Self {
        Self {
            searchable: false,
            reason: Some(reason),
            detail: detail.to_owned(),
            ..Self::yes(path)
        }
    }

    fn to_json(&self) -> Value {
        json!({
            "path": self.path,
            "searchable": self.searchable,
            "reason": self.reason,
            "word": self.word,
            "detail": self.detail,
            "pages": self.pages,
            "pages_without_text": self.pages_without_text,
        })
    }
}

fn check(root: &Path, relative: &Path) -> Verdict {
    let shown = relative.to_string_lossy().into_owned();
    let exclusion = match source_exclusion(root, relative) {
        Ok(exclusion) => exclusion,
        Err(error) => {
            return Verdict::no(
                &shown,
                "unreadable",
                &format!("Its place in the study folder could not be checked: {error}."),
            );
        }
    };
    if let Some(reason) = exclusion {
        return left_out(&shown, relative, reason);
    }
    let full = root.join(relative);
    let metadata = match fs::symlink_metadata(&full) {
        Ok(metadata) if metadata.is_file() => metadata,
        _ => {
            return Verdict::no(
                &shown,
                "missing",
                "There is no such file in the study folder.",
            );
        }
    };
    match kind_to_read(&full, metadata.len()) {
        Ok(SourceKind::Text) => check_text(&shown, &full),
        Ok(SourceKind::Pdf) => check_pdf(&shown, &full),
        Err(reason) => left_out(&shown, relative, reason),
    }
}

fn left_out(shown: &str, relative: &Path, reason: ExclusionReason) -> Verdict {
    match reason {
        ExclusionReason::Sensitive(Some(word)) => {
            let kind = if is_a_note(relative) {
                "a written note"
            } else {
                "a code, data or settings file"
            };
            Verdict {
                word: Some(word),
                ..Verdict::no(
                    shown,
                    "name_word",
                    &format!(
                        "Search leaves out {kind} whose name has the word \"{word}\", in case it holds a password or a key."
                    ),
                )
            }
        }
        ExclusionReason::Sensitive(None) => Verdict::no(
            shown,
            "private_name",
            "Search leaves it out, because its name or its folder's name looks like a password or key file.",
        ),
        ExclusionReason::Magnesiumignore => Verdict::no(
            shown,
            "ignored",
            "The folder's ignore list, .magnesium/magnesiumignore, leaves it out of search.",
        ),
        ExclusionReason::BuiltIn => Verdict::no(
            shown,
            "built_in_folder",
            "A program made it, or the folder it sits in, so search never reads it: .DS_Store, a lock file, node_modules and build are like that.",
        ),
        ExclusionReason::NestedRepository => Verdict::no(
            shown,
            "other_study_folder",
            "It sits in a folder that is a project or study folder of its own.",
        ),
        ExclusionReason::Symlink => Verdict::no(
            shown,
            "link",
            "It is a link to a file, not the file itself, and search does not follow links.",
        ),
        ExclusionReason::EscapesWorkspace => {
            Verdict::no(shown, "outside", "It is outside the study folder.")
        }
        ExclusionReason::TooLarge => Verdict::no(shown, "too_large", "It is too large for search."),
        ExclusionReason::Unsupported => Verdict::no(
            shown,
            "unsupported_type",
            "Search does not read this kind of file. It reads PDFs and every kind of text file, such as notes, LaTeX, web pages, notebooks, data and code.",
        ),
        ExclusionReason::Unreadable => {
            Verdict::no(shown, "unreadable", "The file could not be read.")
        }
    }
}

fn check_text(shown: &str, full: &Path) -> Verdict {
    let mut bytes = Vec::new();
    let limit = SourceKind::Text.size_limit() as u64;
    let read = fs::File::open(full).and_then(|file| file.take(limit).read_to_end(&mut bytes));
    if read.is_err() {
        return Verdict::no(shown, "unreadable", "The file could not be read.");
    }
    let has_password = has_secret(&bytes);
    let text = decode_text(bytes);
    if let Some(text) = &text
        && let Some(word) = key_word_in_note_name(full)
        && has_real_key(full, text)
    {
        return Verdict {
            word: Some(word),
            ..Verdict::no(
                shown,
                "secret_content",
                &format!(
                    "Search leaves it out, because its name has the word \"{word}\" and one of its lines looks like a real key."
                ),
            )
        };
    }
    let text_has_password = text
        .as_ref()
        .is_some_and(|text| text_has_secret(full, text, &chunk_text(full, text)));
    if has_password || text_has_password {
        return Verdict::no(
            shown,
            "secret_content",
            "Search leaves it out, because its text looks like it holds a password or key.",
        );
    }
    if text.is_none() {
        return Verdict::no(
            shown,
            "unreadable",
            "Its text could not be read, so it cannot be searched.",
        );
    }
    Verdict::yes(shown)
}

fn check_pdf(shown: &str, full: &Path) -> Verdict {
    let Ok(file) = fs::File::open(full) else {
        return Verdict::no(shown, "unreadable", "The file could not be read.");
    };
    let Ok(pages) = pdf::extract(file, &OperationCancellation::none()) else {
        return Verdict::no(
            shown,
            "unreadable",
            "Its text could not be read, so it cannot be searched.",
        );
    };
    let pages = pages.into_iter().map(|page| page.text).collect::<Vec<_>>();
    let without_text = pages.iter().filter(|page| page.trim().is_empty()).count();
    let counts = |verdict: Verdict| Verdict {
        pages: Some(pages.len()),
        pages_without_text: Some(without_text),
        ..verdict
    };
    if pages.iter().any(|page| has_secret(page.as_bytes())) {
        return counts(Verdict::no(
            shown,
            "secret_content",
            "Search leaves it out, because its text looks like it holds a password or key.",
        ));
    }
    if without_text == pages.len() {
        return counts(if convert::is_available() {
            Verdict {
                reason: Some("scan_converted"),
                detail: "It is a scan with no text. The conversion worker will try to read it."
                    .into(),
                ..Verdict::yes(shown)
            }
        } else {
            Verdict::no(
                shown,
                "scanned",
                "It is a scan with no text, so its text cannot be searched.",
            )
        });
    }
    counts(if without_text > 0 {
        Verdict {
            reason: Some("partly_scanned"),
            detail: format!(
                "{without_text} of its {} pages have no text, so those pages cannot be searched.",
                pages.len()
            ),
            ..Verdict::yes(shown)
        }
    } else {
        Verdict::yes(shown)
    })
}

fn from_root(root: &Path, cwd: &Path, given: &Path) -> Option<PathBuf> {
    let joined = if given.is_absolute() {
        given.to_path_buf()
    } else {
        cwd.join(given)
    };
    let mut parts: Vec<Component> = Vec::new();
    for part in joined.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                if !matches!(parts.last(), Some(Component::Normal(_))) {
                    return None;
                }
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    let normal: PathBuf = parts.into_iter().collect();
    let canonical_root = fs::canonicalize(root).ok();
    [Some(root), canonical_root.as_deref()]
        .into_iter()
        .flatten()
        .find_map(|base| normal.strip_prefix(base).ok())
        .map(Path::to_path_buf)
        .filter(|relative| !relative.as_os_str().is_empty())
}

fn verdicts(root: &Path, cwd: &Path, given: &[PathBuf]) -> Vec<Verdict> {
    given
        .iter()
        .map(|path| match from_root(root, cwd, path) {
            Some(relative) => check(root, &relative),
            None => Verdict::no(
                &path.to_string_lossy(),
                "outside",
                "It is outside the study folder.",
            ),
        })
        .collect()
}

fn render(verdicts: &[Verdict]) -> String {
    verdicts
        .iter()
        .map(|verdict| {
            let state = if verdict.searchable {
                "search reads it"
            } else {
                "left out of search"
            };
            let note = match (verdict.searchable, verdict.reason) {
                (true, None) => String::new(),
                _ => format!(". {}", verdict.detail),
            };
            format!("{}: {state}{note}\n", verdict.path)
        })
        .collect()
}

pub(crate) fn run(paths: &[PathBuf], as_json: bool) -> ExitCode {
    let result = (|| -> Result<Vec<Verdict>, String> {
        let cwd = std::env::current_dir().map_err(|error| error.to_string())?;
        let root = match Workspace::discover(&cwd).map_err(|error| error.to_string())? {
            Some(workspace) => workspace.root().to_path_buf(),
            None => cwd.clone(),
        };
        Ok(verdicts(&root, &cwd, paths))
    })();
    match result {
        Ok(verdicts) => {
            if as_json {
                let files: Vec<Value> = verdicts.iter().map(Verdict::to_json).collect();
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "files": files })).unwrap_or_default()
                );
            } else {
                print!("{}", render(&verdicts));
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("magnesium: {error}");
            ExitCode::FAILURE
        }
    }
}
