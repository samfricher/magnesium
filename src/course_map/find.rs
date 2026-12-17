use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{Connection, params};
use serde_json::{Value, json};

use super::store::MapStore;
use crate::workspace::Workspace;

const SHOWN: usize = 5;
const WORDS: usize = 16;
const CONSIDERED: i64 = 40;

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

const COMMON: &[&str] = &[
    "a", "about", "an", "and", "are", "as", "at", "be", "but", "by", "can", "did", "do", "does",
    "for", "from", "had", "has", "have", "how", "i", "if", "in", "into", "is", "it", "its", "me",
    "my", "no", "not", "of", "on", "or", "such", "that", "the", "their", "then", "there", "these",
    "they", "this", "to", "was", "we", "were", "what", "when", "where", "which", "who", "why",
    "will", "with", "you", "your",
];

fn telling(words: &[String]) -> Vec<&String> {
    let kept: Vec<&String> = words
        .iter()
        .filter(|word| !COMMON.contains(&word.as_str()))
        .collect();
    if kept.is_empty() {
        words.iter().collect()
    } else {
        kept
    }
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

struct Row {
    id: String,
    kind: String,
    title: String,
    note: Option<String>,
    known: Option<String>,
    start: Option<i64>,
    end: Option<i64>,
    path: String,
    anchor: Option<String>,
}

fn rows(conn: &Connection, prefix: &str) -> rusqlite::Result<Vec<Row>> {
    conn.prepare(
        "SELECT i.id, i.kind, i.title, i.note, i.knowledge_type, i.anchor_start, i.anchor_end,
                f.path, f.anchor_kind
           FROM items i JOIN files f ON f.code = i.file
          WHERE ?1 = '' OR f.path = ?1 OR substr(f.path, 1, length(?1) + 1) = ?1 || '/'
          ORDER BY f.path, i.position, i.id",
    )?
    .query_map([prefix], |r| {
        Ok(Row {
            id: r.get(0)?,
            kind: r.get(1)?,
            title: r.get(2)?,
            note: r.get(3)?,
            known: r.get(4)?,
            start: r.get(5)?,
            end: r.get(6)?,
            path: r.get(7)?,
            anchor: r.get(8)?,
        })
    })?
    .collect()
}

fn ranked(rows: &[Row], words: &[String]) -> rusqlite::Result<Vec<usize>> {
    let index = Connection::open_in_memory()?;
    index.execute_batch(
        "CREATE VIRTUAL TABLE said USING fts5(title, note, tokenize = 'porter unicode61');",
    )?;
    {
        let mut add = index.prepare("INSERT INTO said(rowid, title, note) VALUES (?1, ?2, ?3)")?;
        for (at, row) in rows.iter().enumerate() {
            add.execute(params![
                at as i64,
                row.title,
                row.note.as_deref().unwrap_or("")
            ])?;
        }
    }
    let quoted = |word: &String| format!("\"{word}\"");
    let telling = telling(words);
    let mut held: BTreeMap<i64, usize> = BTreeMap::new();
    {
        let mut with = index.prepare("SELECT rowid FROM said WHERE said MATCH ?1")?;
        for word in &telling {
            for at in with.query_map([quoted(word)], |r| r.get::<_, i64>(0))? {
                *held.entry(at?).or_insert(0) += 1;
            }
        }
    }
    let any = words.iter().map(quoted).collect::<Vec<_>>().join(" OR ");
    let needed = telling.len() / 2 + 1;
    let found = index
        .prepare("SELECT rowid FROM said WHERE said MATCH ?1 ORDER BY bm25(said, 4.0, 2.0), rowid LIMIT ?2")?
        .query_map(params![any, CONSIDERED], |r| r.get::<_, i64>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(found
        .into_iter()
        .filter(|at| held.get(at).copied().unwrap_or(0) >= needed)
        .take(SHOWN)
        .map(|at| at as usize)
        .collect())
}

pub(crate) fn found_in(
    conn: &Connection,
    query: &str,
    prefix: &str,
    open: &BTreeSet<String>,
) -> Vec<Value> {
    let words = words_of(query);
    if words.is_empty() {
        return Vec::new();
    }
    let Ok(mut all) = rows(conn, prefix) else {
        return Vec::new();
    };
    all.retain(|row| open.contains(&row.path));
    let Ok(order) = ranked(&all, &words) else {
        return Vec::new();
    };
    order
        .into_iter()
        .map(|at| {
            let row = &all[at];
            let mut hit =
                json!({"item": row.id, "kind": row.kind, "title": row.title, "path": row.path});
            for (key, value) in [
                ("note", &row.note),
                ("knowledge_type", &row.known),
                ("anchor_kind", &row.anchor),
            ] {
                if let Some(value) = value {
                    hit[key] = json!(value);
                }
            }
            for (key, value) in [("anchor_start", row.start), ("anchor_end", row.end)] {
                if let Some(value) = value {
                    hit[key] = json!(value);
                }
            }
            hit
        })
        .collect()
}

pub(crate) fn found(workspace: &Workspace, query: &str, prefix: Option<&str>) -> Vec<Value> {
    let Ok(Some(store)) = MapStore::open_existing(workspace) else {
        return Vec::new();
    };
    let index = crate::workspace::source_index_path(workspace.root());
    let Ok(files) = crate::retrieval::indexed_files(&index) else {
        return Vec::new();
    };
    let open = files
        .into_iter()
        .filter(|file| !kept_private(file.exclusion_reason.as_deref()))
        .map(|file| file.path)
        .collect();
    found_in(
        &store.conn,
        query,
        prefix.unwrap_or("").trim_end_matches('/'),
        &open,
    )
}

pub(crate) fn nearest(items: &BTreeMap<String, String>, name: &str, at_most: usize) -> Vec<String> {
    let words = words_of(name);
    if words.is_empty() {
        return Vec::new();
    }
    let ranked = || -> rusqlite::Result<Vec<String>> {
        let index = Connection::open_in_memory()?;
        index.execute_batch(
            "CREATE VIRTUAL TABLE named USING fts5(id UNINDEXED, title, last, tokenize = 'porter unicode61');",
        )?;
        {
            let mut add =
                index.prepare("INSERT INTO named(id, title, last) VALUES (?1, ?2, ?3)")?;
            for (id, title) in items {
                let last = id.rsplit('.').next().unwrap_or(id);
                add.execute(params![id, title, last])?;
            }
        }
        let any = words
            .iter()
            .map(|word| format!("\"{word}\""))
            .collect::<Vec<_>>()
            .join(" OR ");
        index
            .prepare("SELECT id FROM named WHERE named MATCH ?1 ORDER BY bm25(named), id LIMIT ?2")?
            .query_map(params![any, at_most as i64], |r| r.get(0))?
            .collect()
    };
    ranked().unwrap_or_default()
}
