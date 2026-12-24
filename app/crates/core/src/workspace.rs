use std::collections::BTreeMap;
use std::path::Path;

use serde::Serialize;

use crate::store::Store;
use crate::study;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LessonInfo {
    pub session: String,
    pub turns: usize,
    pub opening: String,
    pub current: bool,
    pub title: Option<String>,
    pub opened_ms: i64,
}

pub fn lessons(store: &Store, folder: &Path) -> Vec<LessonInfo> {
    let state = store.folder(folder);
    let blank = |session: &str| LessonInfo {
        session: session.to_owned(),
        turns: 0,
        opening: String::new(),
        current: state.session_id.as_deref() == Some(session),
        title: None,
        opened_ms: 0,
    };
    let mut found: BTreeMap<String, LessonInfo> = BTreeMap::new();
    for turn in store.turn_heads(folder) {
        let info = found
            .entry(turn.session)
            .or_insert_with_key(|session| blank(session));
        info.turns += 1;
        info.opened_ms = info.opened_ms.max(turn.ms);
        if info.opening.is_empty() {
            info.opening = one_line(&turn.learner);
        }
    }
    for (session, note) in &state.sessions {
        if note.opened_ms.is_some() || found.contains_key(session) {
            let info = found
                .entry(session.clone())
                .or_insert_with(|| blank(session));
            info.opened_ms = info.opened_ms.max(note.opened_ms.unwrap_or(0));
            info.title.clone_from(&note.title);
        }
    }
    let mut out: Vec<LessonInfo> = found.into_values().collect();
    out.sort_by_key(|lesson| std::cmp::Reverse(lesson.opened_ms));
    out
}

fn one_line(text: &str) -> String {
    let line = text.trim_start().lines().next().unwrap_or("").trim_end();
    if line.chars().count() <= 120 {
        return line.to_owned();
    }
    let cut: String = line.chars().take(117).collect();
    format!("{}…", cut.trim_end())
}

#[derive(Clone, Debug, Serialize)]
pub struct Workspace {
    pub folder: String,
    pub name: String,
    pub opened_ms: Option<i64>,
    pub latest: Option<LessonInfo>,
}

pub fn workspaces(store: &Store) -> Vec<Workspace> {
    let recent = store.recent();
    let mut out: Vec<Workspace> = std::thread::scope(|scope| {
        let reading: Vec<_> = recent
            .into_iter()
            .map(|folder| scope.spawn(move || workspace(store, folder)))
            .collect();
        reading
            .into_iter()
            .map(|one| one.join().expect("a space is read to its end"))
            .collect()
    });
    out.sort_by_key(|space| std::cmp::Reverse(space.opened_ms));
    out
}

fn workspace(store: &Store, folder: String) -> Workspace {
    let path = Path::new(&folder);
    let latest = lessons(store, path).into_iter().next();
    let studied_ms = latest.as_ref().map(|lesson| lesson.opened_ms);
    Workspace {
        name: study::named(path),
        opened_ms: store.folder(path).opened_ms.max(studied_ms),
        latest,
        folder,
    }
}
