use std::collections::BTreeMap;
use std::path::Path;

use serde::Serialize;

use crate::store::{Store, TurnHead};
use crate::study;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LessonInfo {
    pub session: String,
    pub title: Option<String>,
    pub opened_ms: i64,
}

pub fn lessons(store: &Store, folder: &Path) -> Vec<LessonInfo> {
    listed(store, folder, store.turn_heads(folder))
}

fn listed(store: &Store, folder: &Path, turns: Vec<TurnHead>) -> Vec<LessonInfo> {
    let state = store.folder(folder);
    let blank = |session: &str| LessonInfo {
        session: session.to_owned(),
        title: None,
        opened_ms: 0,
    };
    let mut found: BTreeMap<String, LessonInfo> = BTreeMap::new();
    for turn in turns {
        let info = found
            .entry(turn.session)
            .or_insert_with_key(|session| blank(session));
        info.opened_ms = info.opened_ms.max(turn.ms);
    }
    for (session, note) in &state.sessions {
        let info = found
            .entry(session.clone())
            .or_insert_with(|| blank(session));
        info.opened_ms = info.opened_ms.max(note.opened_ms.unwrap_or(0));
        info.title.clone_from(&note.title);
    }
    let mut out: Vec<LessonInfo> = found.into_values().collect();
    out.sort_by_key(|lesson| std::cmp::Reverse(lesson.opened_ms));
    out
}

#[derive(Clone, Debug, Serialize)]
pub struct Workspace {
    pub folder: String,
    pub name: String,
    pub opened_ms: Option<i64>,
    pub latest: Option<LessonInfo>,
}

pub fn workspaces(store: &Store) -> Vec<Workspace> {
    let recent = store.recent().into_iter();
    let mut out: Vec<Workspace> = recent.map(|folder| workspace(store, folder)).collect();
    out.sort_by_key(|space| std::cmp::Reverse(space.opened_ms));
    out
}

fn workspace(store: &Store, folder: String) -> Workspace {
    let path = Path::new(&folder);
    let turns = store.latest_heads(path, None).unwrap_or_default();
    let latest = listed(store, path, turns).into_iter().next();
    let studied_ms = latest.as_ref().map(|lesson| lesson.opened_ms);
    Workspace {
        name: study::named(path),
        opened_ms: store.folder(path).opened_ms.max(studied_ms),
        latest,
        folder,
    }
}
