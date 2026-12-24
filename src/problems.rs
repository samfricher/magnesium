use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;

use serde_json::{Value, json};

use crate::workspace::Workspace;

const FILE: &str = "problems.jsonl";
const MAX_CHARS: usize = 600;
const MAX_FILE_BYTES: usize = 256 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Sender {
    Tutor,
    Planner,
}

fn read(workspace: &Workspace) -> std::io::Result<(PathBuf, String)> {
    let path = workspace.private_file(FILE)?;
    let kept = match std::fs::read_to_string(&path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        kept => kept?,
    };
    Ok((path, kept))
}

pub(crate) fn note(
    workspace: &Workspace,
    from: Sender,
    text: Option<&str>,
    now_ms: i64,
) -> Result<(), String> {
    let words: Vec<&str> = text.unwrap_or_default().split_whitespace().collect();
    let text: String = words.join(" ").chars().take(MAX_CHARS).collect();
    if text.is_empty() {
        return Ok(());
    }
    let fail = |error: std::io::Error| format!("the problems file was not written: {error}");
    let (path, kept) = read(workspace).map_err(fail)?;
    if kept.len() >= MAX_FILE_BYTES {
        return Err(format!(
            "the problems file is full ({} KiB); nothing more is added until it is cleared",
            MAX_FILE_BYTES / 1024
        ));
    }
    let from = match from {
        Sender::Tutor => "tutor",
        Sender::Planner => "planner",
    };
    let last: Value = kept
        .lines()
        .last()
        .and_then(|line| serde_json::from_str(line).ok())
        .unwrap_or_default();
    if last["from"] == from && last["problem"] == text {
        return Ok(());
    }
    let line = json!({"at_ms": now_ms, "from": from, "problem": text});
    OpenOptions::new()
        .append(true)
        .create(true)
        .open(path)
        .and_then(|mut file| file.write_all(format!("{line}\n").as_bytes()))
        .map_err(fail)
}

pub(crate) fn on_file(workspace: &Workspace) -> Option<Value> {
    let (path, kept) = read(workspace).ok()?;
    let count = kept.lines().filter(|line| !line.trim().is_empty()).count();
    (count > 0).then(|| json!({"count": count, "file": path.to_string_lossy()}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_problem_is_kept_once_with_who_sent_it_until_the_file_is_full() {
        let root = std::env::temp_dir().join(crate::ids::new_id("problems").unwrap());
        std::fs::create_dir_all(root.join(".magnesium")).unwrap();
        let workspace = Workspace::discover(&root).unwrap().unwrap();
        let note = |from, text| note(&workspace, from, Some(text), 1);
        note(Sender::Tutor, " \n ").unwrap();
        assert!(on_file(&workspace).is_none());
        note(Sender::Tutor, "week4.pdf could not\n be read").unwrap();
        note(Sender::Tutor, "week4.pdf could not be read").unwrap();
        let long = "é".repeat(5000);
        note(Sender::Planner, &long).unwrap();
        let (path, kept) = read(&workspace).unwrap();
        let kept: Vec<Value> = kept
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(
            kept,
            [
                json!({"at_ms": 1, "from": "tutor", "problem": "week4.pdf could not be read"}),
                json!({"at_ms": 1, "from": "planner", "problem": "é".repeat(MAX_CHARS)}),
            ]
        );
        assert_eq!(on_file(&workspace).unwrap()["count"], 2);
        std::fs::write(path, "x".repeat(MAX_FILE_BYTES)).unwrap();
        let refused = note(Sender::Tutor, "one more").unwrap_err();
        assert!(refused.contains("full"), "{refused}");
        std::fs::remove_dir_all(root).unwrap();
    }
}
