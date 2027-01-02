use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::path::Path;

use serde::Serialize;

use crate::store::{Store, TurnHead};
use crate::study;

#[derive(Serialize)]
pub struct LessonInfo {
    pub session: String,
    pub title: Option<String>,
    pub opened_ms: i64,
}

pub fn lessons(store: &Store, folder: &Path) -> Vec<LessonInfo> {
    listed(store, folder, store.turn_heads(folder))
}

fn listed(store: &Store, folder: &Path, turns: Vec<TurnHead>) -> Vec<LessonInfo> {
    let mut found: BTreeMap<String, (Option<String>, i64)> = BTreeMap::new();
    for (session, note) in store.folder(folder).sessions {
        found.insert(session, (note.title, note.opened_ms.unwrap_or(0)));
    }
    for turn in turns {
        let (_, opened_ms) = found.entry(turn.session).or_default();
        *opened_ms = turn.ms.max(*opened_ms);
    }
    let lessons = found
        .into_iter()
        .map(|(session, (title, opened_ms))| LessonInfo {
            session,
            title,
            opened_ms,
        });
    let mut lessons: Vec<LessonInfo> = lessons.collect();
    lessons.sort_by_key(|lesson| Reverse(lesson.opened_ms));
    lessons
}

#[derive(Serialize)]
pub struct Workspace {
    pub folder: String,
    pub name: String,
    pub opened_ms: Option<i64>,
    pub latest: Option<LessonInfo>,
}

pub fn workspaces(store: &Store) -> Vec<Workspace> {
    let space = |folder: String| {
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
    };
    let mut spaces: Vec<Workspace> = store.recent().into_iter().map(space).collect();
    spaces.sort_by_key(|space| Reverse(space.opened_ms));
    spaces
}
