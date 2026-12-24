use rusqlite::hooks::{AuthAction, AuthContext, Authorization};
use rusqlite::types::ValueRef;
use rusqlite::{Connection, params_from_iter};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use super::store::Done;
use crate::sql::{Sql, rows_of};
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
        description = "search finds the learner's messages, your replies and the notes on marks that hold every one of the words; read returns a run of messages and replies as written, from an event id or the latest; query runs one read-only SQL SELECT over the record."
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
        description = "query: one SELECT. messages is the verbatim log (event_id, thread, speaker, kind, text, captured_ms); turns.learner_event and turns.reply_event are its event_ids. The per-item record is turns, touches, tasks, task_items, answers, answer_items, marks (each answer item's mark and outcome after any correction), corrections, disputes (marks the learner disputed), answer_strikes (latest row struck 1: no answer after all, leave it out), notes, choices, noticed (item, saw, words: what a message showed, gap or used, or how it was explained; none the learner struck)."
    )]
    pub(crate) sql: Option<String>,
}

rows_of! {
    struct Said {
        event: String,
        speaker: String,
        at: i64,
        text: String,
    }
}

const SAID: &str =
    "SELECT event_id AS event, speaker, coalesce(occurred_ms, captured_ms) AS at, text
   FROM messages WHERE kind IN ('message', 'delivery')";

fn stamp(ms: i64) -> String {
    let at = chrono::DateTime::from_timestamp_millis(ms);
    at.map(|t| {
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
        lower.extend(c.to_lowercase());
        origin.resize(lower.len(), i);
    }
    let found = lower.find(&word.to_lowercase());
    let at = found.map_or(0, |at| origin[at]);
    let before = text[..at].char_indices().rev().nth(160);
    let start = before.map_or(0, |(i, _)| i);
    let end = text[start..].char_indices().nth(400);
    let end = end.map_or(text.len(), |(i, _)| start + i);
    let piece = text[start..end]
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let cut = |cut: bool| if cut { "…" } else { "" };
    format!("{}{piece}{}", cut(start > 0), cut(end < text.len()))
}

fn like(word: &str) -> String {
    let mut pattern = String::from("%");
    for c in word.chars() {
        if matches!(c, '\\' | '%' | '_') {
            pattern.push('\\');
        }
        pattern.push(c);
    }
    pattern + "%"
}

fn search(workspace: &Workspace, conn: &Connection, request: &RecordRequest) -> Done<Value> {
    let words = request.words.as_deref().unwrap_or("").split_whitespace();
    let words = words.map(|word| word.trim_matches(|c: char| !c.is_alphanumeric()));
    let words: Vec<&str> = words
        .filter(|word| word.chars().nth(1).is_some())
        .take(8)
        .collect();
    if words.is_empty() {
        return Err("record: search needs words, such as {\"action\":\"search\",\"words\":\"chi-square interval\"}".into());
    }
    let count = request.count.unwrap_or(10).clamp(1, 20);
    let speaker = match request.speaker.as_deref() {
        None => String::new(),
        Some(side @ ("learner" | "tutor")) => format!(" AND speaker = '{side}'"),
        Some(other) => {
            return Err(format!("record: speaker is learner or tutor, not {other}").into());
        }
    };
    let every = |holds: &str| -> String {
        let nth = 1..=words.len();
        nth.map(|n| format!(" AND ({})", holds.replace('?', &format!("?{n}"))))
            .collect()
    };
    let wanted = || params_from_iter(words.iter().map(|word| like(word)));
    let holds = every("text LIKE ? ESCAPE '\\'");
    let hits = conn.rows::<Said>(
        &format!("{SAID}{holds}{speaker} ORDER BY message_no DESC LIMIT {count}"),
        wanted(),
    )?;
    let holds = every("n.text LIKE ? ESCAPE '\\' OR n.item LIKE ? ESCAPE '\\'");
    let notes = conn.rows::<(String, String, String, i64)>(
        &format!(
            "SELECT n.item, n.text, a.answer_id, a.at_ms FROM notes n
               JOIN answers a ON a.answer_no = n.answer_no
              WHERE 1{holds} ORDER BY a.answer_no DESC LIMIT {count}"
        ),
        wanted(),
    )?;
    let mut out = json!({
        "hits": hits.iter().map(|Said { event, speaker, at, text }| {
            json!({"event": event, "speaker": speaker, "at": stamp(*at), "excerpt": excerpt(text, words[0])})
        }).collect::<Vec<_>>(),
    });
    if !notes.is_empty() {
        let note = |(item, note, answer, at)| json!({"item": item, "note": note, "answer": answer, "at": stamp(at)});
        out["notes"] = notes.into_iter().map(note).collect();
    } else if hits.is_empty() {
        out["empty"] = json!(
            "No message holds all of those words. Try fewer words, or the learner's own spelling."
        );
    }
    if let Some(oldest) = hits.iter().map(|hit| hit.at).min() {
        let changed = crate::course_map::facts_changed_since(workspace, oldest);
        if !changed.is_empty() {
            out["changed_since_the_oldest_hit"] = json!(changed);
        }
    }
    Ok(out)
}

fn read(conn: &Connection, request: &RecordRequest) -> Done<Value> {
    let count = request.count.unwrap_or(8).clamp(1, 20);
    let said = if let Some(from) = &request.from {
        let number = super::log::number_of(conn, from)?;
        let number = number.ok_or_else(|| format!("record: no event {from}"))?;
        conn.rows::<Said>(
            &format!(
                "{SAID} AND thread = (SELECT thread FROM messages WHERE message_no = ?1)
                   AND message_no >= ?1 ORDER BY message_no LIMIT ?2"
            ),
            [number, count.into()],
        )?
    } else {
        let latest = format!("{SAID} ORDER BY message_no DESC LIMIT ?1");
        let mut said = conn.rows::<Said>(&latest, [count])?;
        said.reverse();
        said
    };
    let mut used = 0;
    let mut turns = Vec::new();
    for Said {
        event,
        speaker,
        at,
        text,
    } in said
    {
        let length = text.chars().count();
        let text: String = text.chars().take(TEXT_CHARS).collect();
        used += text.len();
        if used > BYTES_BACK && !turns.is_empty() {
            break;
        }
        let mut row = json!({"event": event, "speaker": speaker, "at": stamp(at), "text": text});
        if length > TEXT_CHARS {
            row["cut"] = json!(format!(
                "the first {TEXT_CHARS} of {length} characters; read on with query: SELECT substr(text, {}, {TEXT_CHARS}) FROM messages WHERE event_id = '{event}'",
                TEXT_CHARS + 1
            ));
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

fn query(conn: &Connection, request: &RecordRequest) -> Done<Value> {
    let sql = super::turn::kept_words(request.sql.as_deref());
    let sql = sql.ok_or("record: query needs sql, one SELECT")?;
    let limit = request.count.unwrap_or(50).clamp(1, 200) as usize;
    conn.authorizer(Some(authorize))?;
    let mut statement = conn
        .prepare(sql)
        .map_err(|e| format!("record: {e}. query takes one read-only SELECT"))?;
    if !statement.readonly() {
        return Err("record: query takes one read-only SELECT".into());
    }
    let names = statement.column_names().into_iter();
    let columns: Vec<String> = names.map(str::to_owned).collect();
    let mut found = statement.query([])?;
    let mut rows = Vec::new();
    let (mut used, mut more, mut cut) = (0, false, false);
    while let Some(row) = found.next()? {
        more = rows.len() == limit || used > BYTES_BACK;
        if more {
            break;
        }
        let read = (0..columns.len()).map(|at| Ok(cell(row.get_ref(at)?, &mut cut)));
        let values = Value::Array(read.collect::<rusqlite::Result<_>>()?);
        used += values.to_string().len();
        rows.push(values);
    }
    let mut value = json!({"columns": columns, "rows": rows});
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
    let conn = || {
        super::store::open_read(workspace)?
            .ok_or_else(|| "record: nothing is recorded in this study folder yet".to_owned())
    };
    Ok(match request.action {
        RecordAction::Search => search(workspace, &*conn()?, request)?,
        RecordAction::Read => read(&*conn()?, request)?,
        RecordAction::Query => query(&*conn()?, request)?,
    })
}
