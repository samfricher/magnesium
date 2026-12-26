use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::Value;

use crate::runtime::{self, text};
use crate::{keys, plan};

#[derive(Clone, Debug, Serialize)]
pub struct Paper {
    pub name: String,
    pub path: String,
    pub minutes: Option<u64>,
    pub sat: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HomeState {
    Ready,
    NotSetUp,
    Unreadable,
}

#[derive(Debug, Serialize)]
pub struct Home {
    pub folder: String,
    pub name: String,
    pub state: HomeState,
    pub message: Option<String>,
    #[serde(flatten)]
    pub checks: runtime::Checks,
    pub papers: Vec<Paper>,
}

pub fn enclosing_root(folder: &Path) -> PathBuf {
    folder
        .ancestors()
        .find(|dir| fs::symlink_metadata(dir.join(".magnesium")).is_ok_and(|found| found.is_dir()))
        .unwrap_or(folder)
        .to_path_buf()
}

pub fn named(folder: &Path) -> String {
    folder
        .file_name()
        .unwrap_or(folder.as_os_str())
        .to_string_lossy()
        .into_owned()
}

pub fn home(folder: &Path) -> Home {
    let mut home = Home {
        folder: folder.to_string_lossy().into_owned(),
        name: named(folder),
        state: HomeState::Ready,
        message: None,
        checks: runtime::Checks::default(),
        papers: Vec::new(),
    };
    let closed = |home: Home, state, message: String| Home {
        state,
        message: Some(message),
        ..home
    };
    let told = match runtime::home(folder) {
        Ok(told) => told,
        Err(error) => {
            let why = format!("Magnesium could not read this space: {error}.");
            return closed(home, HomeState::Unreadable, why);
        }
    };
    if told["active"] != true {
        let why = "This space isn’t set up for Magnesium yet. Setting it up adds a hidden folder for the record of your answers and leaves your own files as they are.";
        return closed(home, HomeState::NotSetUp, why.into());
    }
    let plans = told["plans"].as_array().map_or(&[][..], Vec::as_slice);
    home.checks = runtime::checks(&told["record"]["schedule"]);
    if let Some(plan) = plan::nearest(plans)
        && let Some(target) = text(&plan["target"])
    {
        let sat = &told["record"]["papers_sat"];
        home.papers = papers(folder, &target, plan["length_minutes"].as_u64(), sat);
    }
    home
}

fn plain(name: &str) -> String {
    name.chars()
        .filter(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_ascii_lowercase()
}

fn papers(folder: &Path, target: &str, minutes: Option<u64>, sat: &Value) -> Vec<Paper> {
    let root = enclosing_root(folder);
    let place = format!("Study/{target}/papers");
    let files = fs::read_dir(root.join(&place)).into_iter().flatten();
    let pdfs: Vec<PathBuf> = files
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| {
            path.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
                && !keys::looks_like_a_key(path.strip_prefix(&root).unwrap_or(path))
        })
        .collect();
    let sat: BTreeSet<String> = sat
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|paper| paper.as_str().map(plain))
        .collect();
    let mut papers: Vec<Paper> = pdfs
        .iter()
        .map(|path| {
            let name = path.file_stem().unwrap_or_default().to_string_lossy();
            Paper {
                path: format!("{place}/{}", named(path)),
                minutes,
                sat: sat.contains(&plain(&name)),
                name: name.into_owned(),
            }
        })
        .collect();
    papers.sort_by(|a, b| (a.sat, &a.name).cmp(&(b.sat, &b.name)));
    papers
}
