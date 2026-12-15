use rusqlite::hooks::{AuthAction, AuthContext, Authorization};
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OptionalExtension, params_from_iter};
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
        description = "query: one SELECT. messages is the verbatim log (event_id, thread, speaker, kind, text, captured_ms); turns.learner_event and turns.reply_event are its event_ids. The per-item record is turns, touches, tasks, task_items, answers, answer_items, marks (each answer item's mark and outcome after any correction), corrections, disputes (marks the learner disputed), answer_strikes (latest row struck 1: no answer after all, leave it out), notes, choices, noticed (item, saw, words: what a message showed, gap or used, or how it was explained; none the learner struck). earlier_answers holds the marks from before this record, earlier_corrections their later changes."
    )]
    pub(crate) sql: Option<String>,
}

fn open_record(workspace: &Workspace) -> Result<Connection, String> {
    super::store::open_read(workspace)?
        .ok_or_else(|| "record: nothing is recorded in this study folder yet".to_owned())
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
    let conn = open_record(workspace)?;
    let mut sql = "SELECT event_id, speaker, coalesce(occurred_ms, captured_ms), text FROM messages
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
    sql.push_str(&format!(" ORDER BY message_no DESC LIMIT {count}"));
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
    let mut statement = conn.prepare(&sql).map_err(fail)?;
    let notes: Vec<Value> = statement
        .query_map(params_from_iter(values.iter()), |r| {
            Ok(
                json!({"item": r.get::<_, String>(0)?, "note": r.get::<_, String>(1)?,
                      "answer": r.get::<_, String>(2)?, "at": stamp(r.get::<_, i64>(3)?)}),
            )
        })
        .map_err(fail)?
        .flatten()
        .collect();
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

fn read(workspace: &Workspace, request: &RecordRequest) -> Result<Value, String> {
    let count = request.count.unwrap_or(8).clamp(1, 20) as i64;
    let conn = open_record(workspace)?;
    let row = |r: &rusqlite::Row<'_>| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, i64>(2)?,
            r.get::<_, String>(3)?,
        ))
    };
    let rows = match request.from.as_deref() {
        Some(from) => {
            let (number, thread): (i64, String) = conn
                .query_row(
                    "SELECT message_no, thread FROM messages WHERE event_id = ?1",
                    [from],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()
                .map_err(fail)?
                .ok_or_else(|| format!("record: no event {from}"))?;
            conn.prepare(
                "SELECT event_id, speaker, coalesce(occurred_ms, captured_ms), text FROM messages
                  WHERE thread = ?1 AND message_no >= ?2
                    AND kind IN ('message', 'delivery')
                  ORDER BY message_no LIMIT ?3",
            )
            .and_then(|mut statement| {
                statement
                    .query_map(rusqlite::params![thread, number, count], row)?
                    .collect::<Result<Vec<_>, _>>()
            })
            .map_err(fail)?
        }
        None => {
            let mut rows = conn
                .prepare(
                    "SELECT event_id, speaker, coalesce(occurred_ms, captured_ms), text FROM messages
                      WHERE kind IN ('message', 'delivery')
                      ORDER BY message_no DESC LIMIT ?1",
                )
                .and_then(|mut statement| {
                    statement
                        .query_map([count], row)?
                        .collect::<Result<Vec<_>, _>>()
                })
                .map_err(fail)?;
            rows.reverse();
            rows
        }
    };
    let mut used = 0;
    let mut turns = Vec::new();
    for (event, speaker, at, text) in rows {
        let length = text.chars().count();
        let text = text.chars().take(TEXT_CHARS).collect::<String>();
        used += text.len();
        if used > BYTES_BACK && !turns.is_empty() {
            break;
        }
        let mut row = json!({"event": &event, "speaker": speaker, "at": stamp(at), "text": text});
        if length > TEXT_CHARS {
            row["cut"] = json!(format!(
                "the first {TEXT_CHARS} of {length} characters; read on with query: {}",
                rest_of(&event, TEXT_CHARS + 1)
            ));
        }
        turns.push(row);
    }
    Ok(json!({"messages": turns}))
}

fn rest_of(event: &str, start: usize) -> String {
    format!("SELECT substr(text, {start}, {TEXT_CHARS}) FROM messages WHERE event_id = '{event}'")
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

fn cell(value: ValueRef<'_>, cut: &mut bool) -> Value {
    match value {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(n) => json!(n),
        ValueRef::Real(x) => json!(x),
        ValueRef::Text(bytes) => {
            let text = String::from_utf8_lossy(bytes);
            *cut |= text.chars().nth(TEXT_CHARS).is_some();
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
    let conn = open_record(workspace)?;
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
    let mut cut = false;
    while let Some(row) = rows.next().map_err(fail)? {
        if out.len() == limit || used > BYTES_BACK {
            more = true;
            break;
        }
        let values = (0..columns.len())
            .map(|i| {
                row.get_ref(i)
                    .map_or(Value::Null, |value| cell(value, &mut cut))
            })
            .collect::<Vec<_>>();
        used += serde_json::to_string(&values).map(|s| s.len()).unwrap_or(0);
        out.push(values);
    }
    let mut value = json!({"columns": columns, "rows": out});
    if more {
        value["more"] = json!(true);
    }
    if cut {
        value["cut"] = json!(format!(
            "each text stops at {TEXT_CHARS} characters; substr(text, {}, {TEXT_CHARS}) reads on",
            TEXT_CHARS + 1
        ));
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
