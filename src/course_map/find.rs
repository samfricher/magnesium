use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{Connection, params};
use serde_json::{Value, json};

use super::map::Map;
use super::store::MapStore;
use crate::sql::Sql;
use crate::workspace::Workspace;

const SHOWN: usize = 5;
const WORDS: usize = 16;
const CONSIDERED: usize = 40;

const COMMON: &[&str] = &[
    "a", "about", "an", "and", "are", "as", "at", "be", "but", "by", "can", "did", "do", "does",
    "for", "from", "had", "has", "have", "how", "i", "if", "in", "into", "is", "it", "its", "me",
    "my", "no", "not", "of", "on", "or", "such", "that", "the", "their", "then", "there", "these",
    "they", "this", "to", "was", "we", "were", "what", "when", "where", "which", "who", "why",
    "will", "with", "you", "your",
];

pub(crate) fn kept_private(reason: Option<&str>) -> bool {
    matches!(
        reason,
        Some(
            "sensitive"
                | "sensitive_content"
                | "sensitive_extracted"
                | "magnesiumignore"
                | "symlink"
                | "private_export"
        )
    )
}

fn words_of(query: &str) -> Vec<String> {
    let mut seen = BTreeSet::new();
    query
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .filter(|word| seen.insert(word.clone()))
        .take(WORDS)
        .collect()
}

fn any_of<'a>(words: impl IntoIterator<Item = &'a String>) -> String {
    let quoted = words.into_iter().map(|word| format!("\"{word}\""));
    quoted.collect::<Vec<_>>().join(" OR ")
}

fn index_of<'a>(
    rows: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> rusqlite::Result<Connection> {
    let index = Connection::open_in_memory()?;
    index.execute_batch(
        "CREATE VIRTUAL TABLE said USING fts5(title, more, tokenize = 'porter unicode61');",
    )?;
    let mut add = index.prepare("INSERT INTO said(rowid, title, more) VALUES (?1, ?2, ?3)")?;
    for (at, (title, more)) in rows.into_iter().enumerate() {
        add.execute(params![at as i64, title, more])?;
    }
    drop(add);
    Ok(index)
}

fn ranked(rows: &[(&str, &str)], words: &[String]) -> rusqlite::Result<Vec<usize>> {
    let index = index_of(rows.iter().copied())?;
    let common = |word: &&String| COMMON.contains(&word.as_str());
    let mut telling = words.iter().filter(|w| !common(w)).collect::<Vec<_>>();
    if telling.is_empty() {
        telling = words.iter().collect();
    }
    let mut held: BTreeMap<i64, usize> = BTreeMap::new();
    for word in &telling {
        let with = "SELECT rowid FROM said WHERE said MATCH ?1";
        for at in index.values(with, [any_of([*word])])? {
            *held.entry(at).or_insert(0) += 1;
        }
    }
    let mut found: Vec<i64> = index.values(
        "SELECT rowid FROM said WHERE said MATCH ?1 ORDER BY bm25(said, 4.0, 2.0), rowid LIMIT ?2",
        params![any_of(words), CONSIDERED as i64],
    )?;
    found.retain(|at| held.get(at).is_some_and(|held| *held > telling.len() / 2));
    Ok(found
        .into_iter()
        .take(SHOWN)
        .map(|at| at as usize)
        .collect())
}

pub(crate) fn found_on_the_map(
    workspace: &Workspace,
    query: &str,
    path_prefix: Option<&str>,
) -> Vec<Value> {
    let words = words_of(query);
    let index = crate::workspace::source_index_path(workspace.root());
    let (false, Ok(Some(store)), Ok(files)) = (
        words.is_empty(),
        MapStore::open_existing(workspace),
        crate::retrieval::indexed_files(&index),
    ) else {
        return Vec::new();
    };
    let open: BTreeSet<String> = files
        .into_iter()
        .filter(|file| !kept_private(file.exclusion_reason.as_deref()))
        .map(|file| file.path)
        .collect();
    let Ok(map) = Map::load(&store.conn) else {
        return Vec::new();
    };
    let prefix = path_prefix.unwrap_or("").trim_end_matches('/');
    let inside = |path: &str| {
        let rest = path.strip_prefix(prefix);
        prefix.is_empty() || rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    };
    let items = map
        .items
        .iter()
        .filter_map(|item| Some((item, map.file_of(item)?)))
        .filter(|(_, file)| open.contains(&file.path) && inside(&file.path))
        .collect::<Vec<_>>();
    let said = items
        .iter()
        .map(|(item, _)| (&*item.title, item.note.as_deref().unwrap_or("")))
        .collect::<Vec<_>>();
    let order = ranked(&said, &words).unwrap_or_default().into_iter();
    let told = order.map(|at| {
        let (item, file) = items[at];
        super::without_nulls(json!({
            "item": item.id,
            "kind": item.kind,
            "title": item.title,
            "path": file.path,
            "note": item.note,
            "knowledge_type": item.knowledge_type,
            "anchor_kind": file.anchor_kind,
            "anchor_start": item.anchor_start,
            "anchor_end": item.anchor_end,
        }))
    });
    told.collect()
}

pub(crate) fn nearest_items(
    items: &BTreeMap<String, String>,
    name: &str,
    at_most: usize,
) -> Vec<String> {
    let words = words_of(name);
    if words.is_empty() {
        return Vec::new();
    }
    let last = |id: &'_ str| id.rfind('.').map_or(0, |dot| dot + 1);
    let named = items
        .iter()
        .map(|(id, title)| (title.as_str(), &id[last(id)..]));
    let sql = "SELECT rowid FROM said WHERE said MATCH ?1 ORDER BY bm25(said), rowid LIMIT ?2";
    let found: Vec<i64> = index_of(named)
        .and_then(|index| index.values(sql, params![any_of(&words), at_most as i64]))
        .unwrap_or_default();
    let ids = items.keys().collect::<Vec<_>>();
    found.iter().map(|at| ids[*at as usize].clone()).collect()
}
