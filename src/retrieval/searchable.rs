use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use serde_json::{Value, json};

use super::index::State;
use super::policy::{LeftOut, Policy, credential_word, is_pdf};
use super::read::look_at;
use crate::workspace::Workspace;

fn problem(policy: &Policy, relative: &Path) -> Option<(&'static str, String)> {
    let Some((state, passages)) = look_at(policy, relative) else {
        let missing = "there is no such file in the study folder";
        return Some(("missing", missing.to_owned()));
    };
    let blank = passages
        .iter()
        .filter(|passage| passage.body.trim().is_empty());
    match (state, blank.count(), passages.len()) {
        (State::LeftOut(LeftOut::PrivateName), ..) if credential_word(relative).is_some() => {
            let why = "a word in its name says that it may hold a password or a key";
            Some(("name_word", why.to_owned()))
        }
        (State::LeftOut(LeftOut::Unsupported), ..) => {
            Some(("unsupported_type", LeftOut::Unsupported.why().to_owned()))
        }
        (State::LeftOut(reason), ..) => Some(("left_out", reason.why().to_owned())),
        (State::Waiting | State::Failed(_), ..) => {
            Some(("unreadable", "its text could not be read".to_owned()))
        }
        (State::Read { .. }, ..) if !is_pdf(relative) => None,
        (State::Read { .. }, blank, pages) if blank == pages => Some((
            "scanned",
            "it is a scan with no text, so it cannot be searched".to_owned(),
        )),
        (State::Read { .. }, 0, _) => None,
        (State::Read { .. }, blank, pages) => {
            let why =
                format!("{blank} of its {pages} pages have no text, so those cannot be searched");
            Some(("partly_scanned", why))
        }
    }
}

fn within(root: &Path, given: &Path) -> Option<PathBuf> {
    let full = std::path::absolute(given).ok()?;
    let real = full.ancestors().skip(1).find_map(|folder| {
        let rest = full.strip_prefix(folder).ok()?;
        Some(fs::canonicalize(folder).ok()?.join(rest))
    });
    real?.strip_prefix(root).ok().map(Path::to_path_buf)
}

fn verdict(policy: &Policy, given: &Path) -> Value {
    let relative = within(&policy.root, given);
    let shown = relative.as_deref().unwrap_or(given);
    let found = match &relative {
        Some(relative) => problem(policy, relative),
        None => Some(("outside", LeftOut::Outside.why().to_owned())),
    };
    let (reason, detail) = found.unzip();
    json!({
        "path": shown,
        "searchable": matches!(reason, None | Some("partly_scanned")),
        "reason": reason,
        "word": credential_word(shown),
        "detail": detail,
    })
}

pub(crate) fn run(paths: &[PathBuf]) -> ExitCode {
    let found = || {
        let cwd = std::env::current_dir().map_err(|error| error.to_string())?;
        let workspace = Workspace::discover(&cwd).map_err(|error| error.to_string())?;
        let root = workspace.as_ref().map_or(cwd.as_path(), Workspace::root);
        let policy = Policy::read(root)?;
        let files: Vec<_> = paths.iter().map(|path| verdict(&policy, path)).collect();
        Ok(json!({ "files": files }))
    };
    crate::cli::show(found())
}
