use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::PathBuf;

use serde_json::{Value, json};

use crate::workspace::Workspace;
use crate::workspace::reject_symlink_components;

pub(crate) const FILE: &str = "problems.jsonl";
const MAX_CHARS: usize = 600;
const MAX_FILE_BYTES: u64 = 256 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Sender {
    Tutor,
    Planner,
}

impl Sender {
    fn name(self) -> &'static str {
        match self {
            Sender::Tutor => "tutor",
            Sender::Planner => "planner",
        }
    }
}

pub(crate) fn path(workspace: &Workspace) -> PathBuf {
    workspace.control().join(FILE)
}

fn one_line(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(MAX_CHARS)
        .collect()
}

fn open(path: &std::path::Path, options: &mut OpenOptions) -> std::io::Result<File> {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32);
    }
    options.open(path)
}

fn safe(workspace: &Workspace) -> Result<PathBuf, String> {
    let path = path(workspace);
    reject_symlink_components(&path, workspace.root())
        .map_err(|error| format!("the problems file was not written: {error}"))?;
    Ok(path)
}

pub(crate) fn note(
    workspace: &Workspace,
    from: Sender,
    text: Option<&str>,
    now_ms: i64,
) -> Result<(), String> {
    let text = one_line(text.unwrap_or_default());
    if text.is_empty() {
        return Ok(());
    }
    let path = safe(workspace)?;
    let fail = |error: std::io::Error| format!("the problems file was not written: {error}");
    let mut file = open(
        &path,
        OpenOptions::new().read(true).append(true).create(true),
    )
    .map_err(fail)?;
    let size = file.metadata().map_err(fail)?.len();
    if size >= MAX_FILE_BYTES {
        return Err(format!(
            "the problems file is full ({} KiB); nothing more is added until it is cleared",
            MAX_FILE_BYTES / 1024
        ));
    }
    let mut kept = String::new();
    file.read_to_string(&mut kept).map_err(fail)?;
    let last = kept
        .lines()
        .rev()
        .find_map(|line| serde_json::from_str::<Value>(line).ok());
    if last.is_some_and(|last| last["from"] == from.name() && last["problem"] == text) {
        return Ok(());
    }
    let mut line = json!({"at_ms": now_ms, "from": from.name(), "problem": text}).to_string();
    line.push('\n');
    file.write_all(line.as_bytes()).map_err(fail)
}

pub(crate) fn on_file(workspace: &Workspace) -> Option<Value> {
    let path = safe(workspace).ok()?;
    let file = open(&path, OpenOptions::new().read(true)).ok()?;
    let mut kept = String::new();
    file.take(MAX_FILE_BYTES + 64 * 1024)
        .read_to_string(&mut kept)
        .ok()?;
    let count = kept.lines().filter(|line| !line.trim().is_empty()).count();
    (count > 0).then(|| json!({"count": count, "file": path.to_string_lossy()}))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn study_folder() -> (Folder, Workspace) {
        let root = std::env::temp_dir().join(crate::learner::store::new_id("problems").unwrap());
        std::fs::create_dir_all(root.join(".magnesium")).unwrap();
        let workspace = Workspace::discover(&root).unwrap().unwrap();
        (Folder(root), workspace)
    }

    fn lines(workspace: &Workspace) -> Vec<Value> {
        std::fs::read_to_string(path(workspace))
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    #[test]
    fn a_problem_is_one_line_saying_who_sent_it_and_nothing_is_written_without_one() {
        let (_folder, workspace) = study_folder();
        note(&workspace, Sender::Tutor, None, 1).unwrap();
        note(&workspace, Sender::Tutor, Some("  \n "), 2).unwrap();
        assert!(!path(&workspace).exists());
        assert!(on_file(&workspace).is_none());
        note(
            &workspace,
            Sender::Tutor,
            Some("week4.pdf could not be read:\n sources returned nothing"),
            3,
        )
        .unwrap();
        note(
            &workspace,
            Sender::Planner,
            Some("inventory listed no files"),
            4,
        )
        .unwrap();
        assert_eq!(
            lines(&workspace),
            vec![
                json!({"at_ms": 3, "from": "tutor", "problem": "week4.pdf could not be read: sources returned nothing"}),
                json!({"at_ms": 4, "from": "planner", "problem": "inventory listed no files"}),
            ]
        );
        let shown = on_file(&workspace).unwrap();
        assert_eq!(shown["count"], 2);
        assert_eq!(shown["file"], path(&workspace).to_string_lossy().as_ref());
    }

    #[test]
    fn the_same_problem_sent_again_at_once_is_kept_once() {
        let (_folder, workspace) = study_folder();
        note(&workspace, Sender::Tutor, Some("turn failed"), 1).unwrap();
        note(&workspace, Sender::Tutor, Some("turn failed"), 2).unwrap();
        note(&workspace, Sender::Planner, Some("turn failed"), 3).unwrap();
        note(&workspace, Sender::Tutor, Some("turn failed"), 4).unwrap();
        let from = lines(&workspace)
            .iter()
            .map(|line| line["from"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>();
        assert_eq!(from, ["tutor", "planner", "tutor"]);
    }

    #[test]
    fn a_long_problem_is_cut_to_its_cap_and_a_full_file_takes_no_more() {
        let (_folder, workspace) = study_folder();
        note(&workspace, Sender::Tutor, Some(&"é".repeat(5000)), 1).unwrap();
        let kept = lines(&workspace);
        assert_eq!(
            kept[0]["problem"].as_str().unwrap().chars().count(),
            MAX_CHARS
        );
        let full = "x".repeat(usize::try_from(MAX_FILE_BYTES).unwrap());
        std::fs::write(path(&workspace), &full).unwrap();
        let refused = note(&workspace, Sender::Tutor, Some("one more"), 2).unwrap_err();
        assert!(refused.contains("full"), "{refused}");
        assert_eq!(std::fs::read_to_string(path(&workspace)).unwrap(), full);
    }

    #[cfg(unix)]
    #[test]
    fn a_problems_file_or_folder_that_is_a_link_is_never_written_through() {
        let (_folder, workspace) = study_folder();
        let outside = std::env::temp_dir().join(crate::learner::store::new_id("outside").unwrap());
        let _outside = Folder(outside.clone());
        std::fs::create_dir_all(&outside).unwrap();
        let target = outside.join("elsewhere.jsonl");
        std::fs::write(&target, "").unwrap();
        std::os::unix::fs::symlink(&target, path(&workspace)).unwrap();
        let refused = note(&workspace, Sender::Tutor, Some("read failed"), 1).unwrap_err();
        assert!(refused.contains("symbolic link"), "{refused}");
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "");
        assert!(on_file(&workspace).is_none());

        let (_linked, linked) = study_folder();
        let control = linked.control().to_path_buf();
        std::fs::remove_dir_all(&control).unwrap();
        std::os::unix::fs::symlink(&outside, &control).unwrap();
        assert!(note(&linked, Sender::Planner, Some("read failed"), 1).is_err());
        assert!(!outside.join(FILE).exists());
    }
}
