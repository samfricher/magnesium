use rusqlite::hooks::{AuthAction, AuthContext, Authorization};
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags, OptionalExtension, params_from_iter};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use super::store::fail;
use crate::workspace::Workspace;

const BYTES_BACK: usize = 32 * 1024;
const TEXT_CHARS: usize = 4000;

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum RecordAction {
    Search,
    Read,
    Query,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct RecordRequest {
    #[schemars(
        description = "search finds the learner's messages, your replies and the notes on missed parts that hold every one of the words; read returns a run of messages and replies as written, from an event id or the latest; query runs one read-only SQL SELECT over the record."
    )]
    pub(crate) action: RecordAction,
    #[serde(default)]
    #[schemars(description = "search: the words to find, all of them, in any order.")]
    pub(crate) words: Option<String>,
    #[serde(default)]
    #[schemars(description = "search: learner or tutor, to search only one side.")]
    pub(crate) speaker: Option<String>,
    #[serde(default)]
    #[schemars(description = "read: the event id to start from. Leave it out to read the latest.")]
    pub(crate) from: Option<String>,
    #[serde(default)]
    #[schemars(
        description = "search and read: how many to return, at most 20. query: rows, at most 200."
    )]
    pub(crate) count: Option<u32>,
    #[serde(default)]
    #[schemars(
        description = "query: one SELECT. The verbatim log is learning_events (speaker, kind, text, captured_at_ms, host_thread_id); attempts holds the older marks; the per-item record is record.turns, record.touches, record.tasks, record.task_items, record.answers, record.answer_items, record.marks (each answer item's mark and outcome after any correction), record.corrections, record.disputes (marks the learner disputed), record.answer_strikes (latest row struck 1: no answer after all, leave it out), record.notes, record.choices, record.noticed (item, saw, words: what a message showed, gap or used, or how it was explained; none the learner struck)."
    )]
    pub(crate) sql: Option<String>,
}

pub(super) fn open_log(workspace: &Workspace) -> Result<Connection, String> {
    let path = workspace.store_path();
    crate::workspace::reject_symlink_components(&path, workspace.control()).map_err(fail)?;
    let conn =
        Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(fail)?;
    conn.busy_timeout(std::time::Duration::from_secs(2))
        .map_err(fail)?;
    Ok(conn)
}

pub(super) fn log(workspace: &Workspace) -> Result<Vec<Value>, String> {
    let found = std::fs::symlink_metadata(workspace.store_path());
    if !found.is_ok_and(|found| found.is_file() && found.len() > 0) {
        crate::workspace::reject_symlink_components(&workspace.store_path(), workspace.control())
            .map_err(fail)?;
        return Ok(Vec::new());
    }
    let conn = open_log(workspace)?;
    let mut statement = conn
        .prepare(
            "SELECT event_id, host_kind, host_thread_id, speaker, kind, origin, text, occurred_at_ms,
                    captured_at_ms
               FROM learning_events ORDER BY event_no",
        )
        .map_err(fail)?;
    statement
        .query_map([], |r| {
            Ok(json!({
                "event_id": r.get::<_, String>(0)?,
                "host_kind": r.get::<_, String>(1)?,
                "host_thread_id": r.get::<_, String>(2)?,
                "speaker": r.get::<_, String>(3)?,
                "kind": r.get::<_, String>(4)?,
                "origin": r.get::<_, String>(5)?,
                "text": r.get::<_, String>(6)?,
                "occurred_at_ms": r.get::<_, Option<i64>>(7)?,
                "captured_at_ms": r.get::<_, i64>(8)?,
            }))
        })
        .map_err(fail)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(fail)
}

fn stamp(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|t| {
            t.with_timezone(&chrono::Local)
                .format("%Y-%m-%d %H:%M")
                .to_string()
        })
        .unwrap_or_default()
}

pub(super) fn excerpt(text: &str, word: &str) -> String {
    let mut lower = String::with_capacity(text.len());
    let mut origin = Vec::with_capacity(text.len());
    for (i, c) in text.char_indices() {
        let before = lower.len();
        lower.extend(c.to_lowercase());
        origin.resize(origin.len() + lower.len() - before, i);
    }
    let at = lower
        .find(&word.to_lowercase())
        .and_then(|b| origin.get(b).copied())
        .unwrap_or(0);
    let start = text[..at]
        .char_indices()
        .rev()
        .nth(160)
        .map_or(0, |(i, _)| i);
    let piece = text[start..].chars().take(400).collect::<String>();
    let piece = piece.split_whitespace().collect::<Vec<_>>().join(" ");
    format!(
        "{}{piece}{}",
        if start > 0 { "…" } else { "" },
        if text[start..].chars().count() > 400 {
            "…"
        } else {
            ""
        }
    )
}

fn like(word: &str) -> String {
    let escaped = word
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    format!("%{escaped}%")
}

fn words_of(text: &str) -> Vec<String> {
    text.split_whitespace()
        .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()).to_owned())
        .filter(|w| w.chars().count() >= 2)
        .take(8)
        .collect()
}

fn search(workspace: &Workspace, request: &RecordRequest) -> Result<Value, String> {
    let words = words_of(request.words.as_deref().unwrap_or(""));
    if words.is_empty() {
        return Err("record: search needs words, such as {\"action\":\"search\",\"words\":\"chi-square interval\"}".into());
    }
    let count = request.count.unwrap_or(10).clamp(1, 20) as i64;
    let speaker = match request.speaker.as_deref() {
        None => None,
        Some("learner") => Some("learner"),
        Some("tutor") => Some("tutor"),
        Some(other) => return Err(format!("record: speaker is learner or tutor, not {other}")),
    };
    let conn = open_log(workspace)?;
    let mut sql = "SELECT event_id, speaker, coalesce(occurred_at_ms, captured_at_ms), text FROM learning_events
                   WHERE kind IN ('message', 'delivery')"
        .to_owned();
    let mut values: Vec<String> = Vec::new();
    for word in &words {
        values.push(like(word));
        sql.push_str(&format!(" AND text LIKE ?{} ESCAPE '\\'", values.len()));
    }
    if let Some(speaker) = speaker {
        values.push(speaker.to_owned());
        sql.push_str(&format!(" AND speaker = ?{}", values.len()));
    }
    sql.push_str(&format!(" ORDER BY event_no DESC LIMIT {count}"));
    let mut statement = conn.prepare(&sql).map_err(fail)?;
    let hits = statement
        .query_map(params_from_iter(values.iter()), |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, String>(3)?,
            ))
        })
        .map_err(fail)?
        .flatten()
        .collect::<Vec<_>>();
    let oldest = hits.iter().map(|(_, _, at, _)| *at).min();
    let hits = hits
        .into_iter()
        .map(|(event, speaker, at, text)| {
            json!({"event": event, "speaker": speaker, "at": stamp(at), "excerpt": excerpt(&text, &words[0])})
        })
        .collect::<Vec<_>>();
    let mut notes = Vec::new();
    if let Some(record) = super::store::open_read(workspace)? {
        let mut sql = "SELECT i.item, n.text, a.answer_id, a.at_ms FROM notes n
                       JOIN answers a ON a.answer_no = n.answer_no
                       JOIN answer_items i ON i.answer_no = n.answer_no AND i.item = n.item WHERE 1"
            .to_owned();
        let values = words.iter().map(|w| like(w)).collect::<Vec<_>>();
        for (n, _) in values.iter().enumerate() {
            sql.push_str(&format!(
                " AND (n.text LIKE ?{0} ESCAPE '\\' OR i.item LIKE ?{0} ESCAPE '\\')",
                n + 1
            ));
        }
        sql.push_str(&format!(" ORDER BY a.answer_no DESC LIMIT {count}"));
        let mut statement = record.prepare(&sql).map_err(fail)?;
        notes = statement
            .query_map(params_from_iter(values.iter()), |r| {
                Ok(
                    json!({"item": r.get::<_, String>(0)?, "note": r.get::<_, String>(1)?,
                          "answer": r.get::<_, String>(2)?, "at": stamp(r.get::<_, i64>(3)?)}),
                )
            })
            .map_err(fail)?
            .flatten()
            .collect();
    }
    let mut out = json!({"hits": hits});
    if !notes.is_empty() {
        out["notes"] = json!(notes);
    }
    if let Some(oldest) = oldest {
        let changed = crate::course_map::facts_changed_since(workspace, oldest);
        if !changed.is_empty() {
            out["changed_since_the_oldest_hit"] = json!(changed);
        }
    }
    if out["hits"].as_array().is_some_and(Vec::is_empty) && notes.is_empty() {
        out["empty"] = json!(
            "No message holds all of those words. Try fewer words, or the learner's own spelling."
        );
    }
    Ok(out)
}

pub(super) fn event_message(workspace: &Workspace, event: &str) -> Option<(String, String)> {
    open_log(workspace)
        .ok()?
        .query_row(
            "SELECT speaker, text FROM learning_events WHERE event_id = ?1",
            [event],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .ok()
        .flatten()
}

pub(super) fn event_text(workspace: &Workspace, event: &str) -> Option<String> {
    event_message(workspace, event).map(|(_, text)| text)
}

pub(super) fn event_at(workspace: &Workspace, event: &str) -> Option<i64> {
    open_log(workspace)
        .ok()?
        .query_row(
            "SELECT coalesce(occurred_at_ms, captured_at_ms) FROM learning_events WHERE event_id = ?1",
            [event],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten()
}

pub(super) struct Spoken {
    pub(super) event: String,
    pub(super) tutor: bool,
    pub(super) at_ms: i64,
    pub(super) text: String,
    pub(super) said: Option<crate::learner::WindowSaid>,
}

const SPOKEN_AT_MOST: i64 = 400;

pub(super) fn spoken(workspace: &Workspace, threads: &[&str], after: Option<&str>) -> Vec<Spoken> {
    let read = || -> rusqlite::Result<Vec<Spoken>> {
        let Ok(conn) = open_log(workspace) else {
            return Ok(Vec::new());
        };
        let threads = serde_json::to_string(threads).unwrap_or_default();
        let mut statement = conn.prepare(
            "SELECT event_id, speaker, coalesce(occurred_at_ms, captured_at_ms), text, metadata_json
               FROM learning_events
              WHERE host_kind || ':' || host_thread_id IN (SELECT value FROM json_each(?1))
                AND kind IN ('message', 'delivery') AND speaker IN ('learner', 'tutor')
                AND event_no > coalesce((SELECT event_no FROM learning_events WHERE event_id = ?2), 0)
              ORDER BY event_no DESC LIMIT ?3",
        )?;
        let mut found = statement
            .query_map(rusqlite::params![threads, after, SPOKEN_AT_MOST], |r| {
                Ok(Spoken {
                    event: r.get(0)?,
                    tutor: r.get::<_, String>(1)? == "tutor",
                    at_ms: r.get(2)?,
                    text: r.get(3)?,
                    said: serde_json::from_str::<Option<crate::learner::EventMetadata>>(
                        &r.get::<_, String>(4)?,
                    )
                    .ok()
                    .flatten()
                    .and_then(|metadata| metadata.said),
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        found.reverse();
        Ok(found)
    };
    read().unwrap_or_default()
}

pub(super) fn event_said(workspace: &Workspace, event: &str) -> Option<crate::learner::WindowSaid> {
    event_metadata(workspace, event)?.said
}

pub(super) fn event_metadata(
    workspace: &Workspace,
    event: &str,
) -> Option<crate::learner::EventMetadata> {
    let metadata: String = open_log(workspace)
        .ok()?
        .query_row(
            "SELECT metadata_json FROM learning_events WHERE event_id = ?1",
            [event],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten()?;
    serde_json::from_str::<Option<crate::learner::EventMetadata>>(&metadata)
        .ok()
        .flatten()
}

fn read(workspace: &Workspace, request: &RecordRequest) -> Result<Value, String> {
    let count = request.count.unwrap_or(8).clamp(1, 20) as i64;
    let conn = open_log(workspace)?;
    let rows = match request.from.as_deref() {
        Some(from) => {
            let (start, thread): (i64, String) = conn
                .query_row(
                    "SELECT event_no, host_thread_id FROM learning_events WHERE event_id = ?1",
                    [from],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()
                .map_err(fail)?
                .ok_or_else(|| format!("record: no event {from}"))?;
            let mut statement = conn
                .prepare(
                    "SELECT event_id, speaker, coalesce(occurred_at_ms, captured_at_ms), text FROM learning_events
                     WHERE host_thread_id = ?1 AND event_no >= ?2 AND kind IN ('message', 'delivery')
                     ORDER BY event_no LIMIT ?3",
                )
                .map_err(fail)?;
            statement
                .query_map(rusqlite::params![thread, start, count], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, i64>(2)?,
                        r.get::<_, String>(3)?,
                    ))
                })
                .map_err(fail)?
                .flatten()
                .collect::<Vec<_>>()
        }
        None => {
            let mut statement = conn
                .prepare(
                    "SELECT event_id, speaker, coalesce(occurred_at_ms, captured_at_ms), text FROM learning_events
                     WHERE kind IN ('message', 'delivery') ORDER BY event_no DESC LIMIT ?1",
                )
                .map_err(fail)?;
            let mut rows = statement
                .query_map([count], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, i64>(2)?,
                        r.get::<_, String>(3)?,
                    ))
                })
                .map_err(fail)?
                .flatten()
                .collect::<Vec<_>>();
            rows.reverse();
            rows
        }
    };
    let mut used = 0;
    let mut turns = Vec::new();
    for (event, speaker, at, text) in rows {
        let cut = text.chars().count() > TEXT_CHARS;
        let text = text.chars().take(TEXT_CHARS).collect::<String>();
        used += text.len();
        if used > BYTES_BACK && !turns.is_empty() {
            break;
        }
        let mut row = json!({"event": event, "speaker": speaker, "at": stamp(at), "text": text});
        if cut {
            row["cut"] = json!(true);
        }
        turns.push(row);
    }
    Ok(json!({"messages": turns}))
}

pub(super) fn authorize(context: AuthContext<'_>) -> Authorization {
    match context.action {
        AuthAction::Select
        | AuthAction::Read { .. }
        | AuthAction::Function { .. }
        | AuthAction::Recursive => Authorization::Allow,
        _ => Authorization::Deny,
    }
}

fn cell(value: ValueRef<'_>) -> Value {
    match value {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(n) => json!(n),
        ValueRef::Real(x) => json!(x),
        ValueRef::Text(bytes) => {
            let text = String::from_utf8_lossy(bytes);
            json!(text.chars().take(TEXT_CHARS).collect::<String>())
        }
        ValueRef::Blob(bytes) => json!(format!("<{} bytes>", bytes.len())),
    }
}

fn query(workspace: &Workspace, request: &RecordRequest) -> Result<Value, String> {
    let sql = request
        .sql
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or("record: query needs sql, one SELECT")?;
    let limit = request.count.unwrap_or(50).clamp(1, 200) as usize;
    let conn = open_log(workspace)?;
    let record = super::store::path(workspace);
    if super::store::open_read(workspace)?.is_some() {
        conn.execute("ATTACH DATABASE ?1 AS record", [record.to_string_lossy()])
            .map_err(fail)?;
    }
    conn.execute_batch("PRAGMA query_only = 1;").map_err(fail)?;
    conn.authorizer(Some(authorize)).map_err(fail)?;
    let mut statement = conn
        .prepare(sql)
        .map_err(|e| format!("record: {e}. query takes one read-only SELECT"))?;
    if !statement.readonly() {
        return Err("record: query takes one read-only SELECT".into());
    }
    let columns = statement
        .column_names()
        .into_iter()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let mut rows = statement.query([]).map_err(fail)?;
    let mut out = Vec::new();
    let mut used = 0;
    let mut more = false;
    while let Some(row) = rows.next().map_err(fail)? {
        if out.len() == limit || used > BYTES_BACK {
            more = true;
            break;
        }
        let values = (0..columns.len())
            .map(|i| row.get_ref(i).map(cell).unwrap_or(Value::Null))
            .collect::<Vec<_>>();
        used += serde_json::to_string(&values).map(|s| s.len()).unwrap_or(0);
        out.push(values);
    }
    let mut value = json!({"columns": columns, "rows": out});
    if more {
        value["more"] = json!(true);
    }
    Ok(value)
}

pub(crate) fn handle(workspace: &Workspace, request: &RecordRequest) -> Result<Value, String> {
    match request.action {
        RecordAction::Search => search(workspace, request),
        RecordAction::Read => read(workspace, request),
        RecordAction::Query => query(workspace, request),
    }
}
