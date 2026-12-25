use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const MAX_DEPTH: usize = 4;
const MAX_FOLDERS: usize = 30_000;

const SKIPPED_AT_HOME: [&str; 6] = [
    "Library",
    "Applications",
    "Music",
    "Movies",
    "Pictures",
    "Public",
];
const SKIPPED: [&str; 8] = [
    "node_modules",
    "target",
    "build",
    "dist",
    "venv",
    "vendor",
    "Pods",
    "DerivedData",
];

fn is_study_folder(folder: &Path) -> bool {
    let control = folder.join(".magnesium");
    control.join("record.sqlite").is_file() || control.join("config.toml").is_file()
}

pub fn study_folders(start: &Path, limit: Duration) -> Vec<PathBuf> {
    let began = Instant::now();
    let mut found = Vec::new();
    let mut seen = 0usize;
    let mut queue: VecDeque<(PathBuf, usize)> = VecDeque::from([(start.to_path_buf(), 0)]);
    while let Some((folder, depth)) = queue.pop_front() {
        if began.elapsed() > limit || seen >= MAX_FOLDERS {
            break;
        }
        seen += 1;
        if depth > 0 && is_study_folder(&folder) {
            found.push(folder);
            continue;
        }
        if depth >= MAX_DEPTH {
            continue;
        }
        let Ok(entries) = fs::read_dir(&folder) else {
            continue;
        };
        let mut children: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
            .filter(|entry| {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                let skipped = name.starts_with('.')
                    || name.ends_with(".app")
                    || name.ends_with(".photoslibrary")
                    || depth == 0 && SKIPPED_AT_HOME.contains(&name.as_ref())
                    || SKIPPED.contains(&name.as_ref()) && !is_study_folder(&entry.path());
                !skipped
            })
            .map(|entry| entry.path())
            .collect();
        children.sort();
        queue.extend(children.into_iter().map(|child| (child, depth + 1)));
    }
    found
}
