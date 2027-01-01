use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const MAX_DEPTH: usize = 4;
const SKIPPED_AT_HOME: &str = "Library Applications Music Movies Pictures Public";
const SKIPPED: &str = "node_modules target build dist venv vendor Pods DerivedData";

fn is_study_folder(folder: &Path) -> bool {
    folder.join(".magnesium/config.toml").is_file()
}

fn children(folder: &Path, skipped: &str) -> Vec<PathBuf> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let folders = entries.filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()));
    let looked_in = |entry: &fs::DirEntry| {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let closed = [".app", ".photoslibrary"]
            .iter()
            .any(|end| name.ends_with(end));
        let skipped = skipped.split(' ').any(|skipped| skipped == name);
        !name.starts_with('.') && !closed && (!skipped || is_study_folder(&entry.path()))
    };
    let mut children: Vec<PathBuf> = folders
        .filter(looked_in)
        .map(|entry| entry.path())
        .collect();
    children.sort();
    children
}

pub fn study_folders(home: &Path, limit: Duration) -> Vec<PathBuf> {
    let began = Instant::now();
    let mut found = Vec::new();
    let mut level = children(home, &format!("{SKIPPED_AT_HOME} {SKIPPED}"));
    for _ in 0..MAX_DEPTH {
        let (courses, others): (Vec<_>, Vec<_>) = level
            .into_iter()
            .partition(|folder| is_study_folder(folder));
        found.extend(courses);
        let in_time = others.iter().take_while(|_| began.elapsed() < limit);
        level = in_time
            .flat_map(|folder| children(folder, SKIPPED))
            .collect();
    }
    found
}
