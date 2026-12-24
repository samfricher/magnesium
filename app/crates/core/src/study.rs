use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use chrono::{Local, NaiveDate};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::runtime::{self, text};
use crate::store::{PaperSitting, Store};
use crate::{keys, plan};

#[derive(Debug, Serialize)]
pub struct Last {
    pub goal: String,
    pub stopped_at: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Paper {
    pub target: String,
    pub name: String,
    pub path: String,
    pub minutes: Option<u32>,
    pub sat: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HomeState {
    Ready,
    Empty,
    NotSetUp,
    NoRuntime,
    Unreadable,
}

#[derive(Debug, Serialize)]
pub struct Home {
    pub folder: String,
    pub name: String,
    pub state: HomeState,
    pub message: Option<String>,
    pub last: Option<Last>,
    #[serde(flatten)]
    pub checks: runtime::Checks,
    pub papers: Vec<Paper>,
    pub sitting: Option<PaperSitting>,
    pub block_minutes: u32,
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

fn day(text: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(text, "%Y-%m-%d").ok()
}

pub fn home(folder: &Path, store: &Store) -> Home {
    let mut home = Home {
        folder: folder.to_string_lossy().into_owned(),
        name: named(folder),
        state: HomeState::Ready,
        message: None,
        last: None,
        checks: runtime::Checks::default(),
        papers: Vec::new(),
        sitting: store.folder(folder).paper,
        block_minutes: store.settings().block_minutes.unwrap_or(50),
    };
    let closed = |home: Home, state, message: String| Home {
        state,
        message: Some(message),
        ..home
    };
    if runtime::program().is_none() {
        let why = "The magnesium program is not installed, or the window cannot find it. Install Magnesium, then open the window again.";
        return closed(home, HomeState::NoRuntime, why.into());
    }
    let digest = match runtime::digest(folder) {
        Ok(digest) => digest,
        Err(error) => {
            let why = format!("Magnesium could not read this space: {error}.");
            return closed(home, HomeState::Unreadable, why);
        }
    };
    if digest["active"] != true {
        let why = "This space isn’t set up for Magnesium yet. Setting it up adds a hidden folder for the record of your answers and leaves your own files as they are.";
        return closed(home, HomeState::NotSetUp, why.into());
    }
    let plans = digest["plans"].as_array().cloned().unwrap_or_default();
    home.checks = runtime::checks(folder);
    home.last = last(folder, store, &plans);
    if let Some(target) = plan::nearest(&plans).and_then(|plan| text(&plan["target"])) {
        home.papers = papers(folder, &target);
    }
    if plans.is_empty() && home.last.is_none() {
        home.state = HomeState::Empty;
    }
    home
}

fn last(folder: &Path, store: &Store, plans: &[Value]) -> Option<Last> {
    let lesson = runtime::lesson(folder, None)?;
    let remembered = store.folder(folder);
    let stopped = remembered
        .stopped_ms
        .and_then(chrono::DateTime::from_timestamp_millis)
        .map(|at| at.with_timezone(&Local).date_naive());
    let studied = lesson.last_day.as_deref().and_then(day);
    let studied_since = stopped.is_some_and(|stopped| studied.is_some_and(|day| day > stopped));
    let title = plans
        .iter()
        .find(|plan| plan["target"] == lesson.goal.as_str())
        .and_then(|plan| text(&plan["title"]));
    Some(Last {
        goal: title.unwrap_or(lesson.goal),
        stopped_at: remembered.stopped_at.filter(|_| !studied_since),
    })
}

fn plain(name: &str) -> String {
    name.chars()
        .filter(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_ascii_lowercase()
}

fn papers(folder: &Path, target: &str) -> Vec<Paper> {
    let root = enclosing_root(folder);
    let place = format!("Study/{target}/papers");
    let files = fs::read_dir(root.join(&place)).into_iter().flatten();
    let pdfs: Vec<PathBuf> = files
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| {
            path.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
                && !keys::looks_like_a_key(path)
        })
        .collect();
    if pdfs.is_empty() {
        return Vec::new();
    }
    let minutes = plan::page(&root, target).and_then(|page| plan::length_minutes(&page));
    let answered: BTreeSet<String> = runtime::marks(folder)
        .into_iter()
        .flatten()
        .filter(|mark| !mark.struck)
        .filter_map(|mark| mark.paper)
        .map(|paper| plain(&paper))
        .collect();
    let mut papers: Vec<Paper> = pdfs
        .iter()
        .map(|path| {
            let name = path.file_stem().unwrap_or_default().to_string_lossy();
            Paper {
                target: target.to_owned(),
                path: format!("{place}/{}", named(path)),
                minutes,
                sat: answered.contains(&plain(&name)),
                name: name.into_owned(),
            }
        })
        .collect();
    papers.sort_by(|a, b| (a.sat, &a.name).cmp(&(b.sat, &b.name)));
    papers
}
