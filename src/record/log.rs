use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};

use super::store::fail;
use crate::message::{
    HostContext, KEY_BYTES, KIND_BYTES, METADATA_BYTES, Metadata, NewMessage, Origin, TEXT_BYTES,
    WindowSaid,
};

pub(super) const TABLES: &str = r#"
CREATE TABLE IF NOT EXISTS messages(
  message_no INTEGER PRIMARY KEY,
  event_id TEXT NOT NULL UNIQUE,
  host_kind TEXT NOT NULL,
  host_thread_id TEXT NOT NULL,
  thread TEXT NOT NULL GENERATED ALWAYS AS (host_kind || ':' || host_thread_id) STORED,
  external_event_key TEXT NOT NULL,
  speaker TEXT NOT NULL CHECK (speaker IN ('learner','tutor','tool','source')),
  kind TEXT NOT NULL,
  origin TEXT NOT NULL CHECK (origin IN ('host_observed','model_reported')),
  text TEXT NOT NULL,
  metadata TEXT NOT NULL CHECK (json_valid(metadata)),
  occurred_ms INTEGER,
  captured_ms INTEGER NOT NULL,
  UNIQUE(host_kind, host_thread_id, external_event_key, kind)
) STRICT;
CREATE INDEX IF NOT EXISTS messages_thread ON messages(thread, message_no);
CREATE TRIGGER IF NOT EXISTS messages_kept BEFORE DELETE ON messages
BEGIN SELECT RAISE(ABORT, 'the record keeps every message'); END;
CREATE TRIGGER IF NOT EXISTS messages_written_once BEFORE UPDATE ON messages
BEGIN SELECT RAISE(ABORT, 'a message is written once, as it was sent'); END;
"#;

pub(super) const IN_PLACE: &str = "(
SELECT *, CASE WHEN message_no > 0 THEN message_no
               ELSE coalesce((SELECT min(next.message_no) FROM messages next
                               WHERE next.message_no > 0 AND next.captured_ms > messages.captured_ms),
                             9223372036854775807)
          END AS place,
          CASE WHEN message_no > 0 THEN 9223372036854775807 ELSE captured_ms END AS late
  FROM messages)";
pub(super) const OLDEST_FIRST: &str = "place, late, message_no";
pub(super) const NEWEST_FIRST: &str = "place DESC, late DESC, message_no DESC";

pub(super) type Place = (i64, i64, i64);

pub(super) fn place_of(conn: &Connection, event: &str) -> rusqlite::Result<Option<Place>> {
    conn.query_row(
        &format!("SELECT {OLDEST_FIRST} FROM {IN_PLACE} WHERE event_id = ?1"),
        [event],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )
    .optional()
}

pub(crate) const INACTIVE: &str =
    "learning_inactive: no lesson is open in this conversation, so this message was not kept";

fn immediate(conn: &Connection) -> Result<Transaction<'_>, String> {
    Transaction::new_unchecked(conn, TransactionBehavior::Immediate).map_err(fail)
}

pub(crate) fn lesson_open(conn: &Connection, host: &HostContext) -> Result<bool, String> {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM threads WHERE thread = ?1)
             OR EXISTS(SELECT 1 FROM turns WHERE thread = ?1)",
        [super::turn::thread_key(host)],
        |r| r.get(0),
    )
    .map_err(fail)
}

pub(crate) fn last_day(conn: &Connection, thread: &str) -> Option<String> {
    conn.query_row(
        "SELECT max(coalesce(occurred_ms, captured_ms)) FROM messages WHERE thread = ?1",
        [thread],
        |r| r.get::<_, Option<i64>>(0),
    )
    .ok()
    .flatten()
    .map(|ms| crate::study_day::local_day(ms).to_string())
}

pub(crate) fn open_lesson(
    conn: &Connection,
    host: &HostContext,
    now_ms: i64,
) -> Result<(), String> {
    if lesson_open(conn, host)? {
        return Ok(());
    }
    conn.execute(
        "INSERT OR IGNORE INTO threads(thread, opened_ms) VALUES(?1, ?2)",
        params![super::turn::thread_key(host), now_ms],
    )
    .map_err(fail)?;
    Ok(())
}

pub(crate) fn capture(
    conn: &Connection,
    host: &HostContext,
    message: &NewMessage,
    origin: Origin,
    now_ms: i64,
) -> Result<String, String> {
    let tx = immediate(conn)?;
    if !lesson_open(&tx, host)? {
        return Err(INACTIVE.into());
    }
    let event = keep(&tx, host, message, origin, now_ms)?;
    tx.commit().map_err(fail)?;
    Ok(event)
}

pub(crate) fn capture_opening(
    conn: &Connection,
    host: &HostContext,
    message: &NewMessage,
    origin: Origin,
    now_ms: i64,
) -> Result<String, String> {
    let tx = immediate(conn)?;
    open_lesson(&tx, host, now_ms)?;
    let event = keep(&tx, host, message, origin, now_ms)?;
    tx.commit().map_err(fail)?;
    Ok(event)
}

fn within(field: &str, length: usize, limit: usize) -> Result<(), String> {
    if length > limit {
        return Err(format!(
            "field_too_large: {field} is {length} bytes, over its limit of {limit}"
        ));
    }
    Ok(())
}

fn keep(
    tx: &Connection,
    host: &HostContext,
    message: &NewMessage,
    origin: Origin,
    now_ms: i64,
) -> Result<String, String> {
    within("text", message.text.len(), TEXT_BYTES)?;
    within("key", message.key.len(), KEY_BYTES)?;
    within("kind", message.kind.len(), KIND_BYTES)?;
    let metadata = serde_json::to_string(&message.metadata).map_err(fail)?;
    within("metadata", metadata.len(), METADATA_BYTES)?;
    if origin != Origin::HostObserved && message.metadata != Metadata::default() {
        return Err("invalid_message: what the learner chose in the study window and how a message was sent come from the host alone, never with a reported message".into());
    }
    let held = tx
        .query_row(
            "SELECT event_id, speaker, origin, text, metadata FROM messages
              WHERE host_kind = ?1 AND host_thread_id = ?2 AND external_event_key = ?3 AND kind = ?4",
            params![
                host.host_kind,
                host.host_thread_id,
                message.key,
                message.kind
            ],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    (
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        metadata_of(&r.get::<_, String>(4)?),
                    ),
                ))
            },
        )
        .optional()
        .map_err(fail)?;
    if let Some((event, held)) = held {
        let sent = (
            message.speaker.as_str().to_owned(),
            origin.as_str().to_owned(),
            message.text.clone(),
            Some(message.metadata.clone()),
        );
        if held != sent {
            return Err(format!(
                "event_key_conflict: a different message is already kept under {}",
                message.key
            ));
        }
        return Ok(event);
    }
    let event = crate::ids::new_id("e")?;
    tx.execute(
        "INSERT INTO messages(event_id, host_kind, host_thread_id, external_event_key, speaker, kind,
                              origin, text, metadata, captured_ms)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            event,
            host.host_kind,
            host.host_thread_id,
            message.key,
            message.speaker.as_str(),
            message.kind,
            origin.as_str(),
            message.text,
            metadata,
            now_ms
        ],
    )
    .map_err(fail)?;
    Ok(event)
}

fn metadata_of(text: &str) -> Option<Metadata> {
    serde_json::from_str::<Option<Metadata>>(text)
        .ok()
        .map(Option::unwrap_or_default)
}

pub(crate) fn waiting(conn: &Connection, host: &HostContext) -> Result<Vec<String>, String> {
    since_the_turn_before(conn, host, None)
}

pub(crate) fn waiting_before(
    conn: &Connection,
    host: &HostContext,
    event: &str,
) -> Result<Vec<String>, String> {
    match place_of(conn, event).map_err(fail)? {
        Some(place) => since_the_turn_before(conn, host, Some(place)),
        None => Ok(Vec::new()),
    }
}

fn since_the_turn_before(
    conn: &Connection,
    host: &HostContext,
    before: Option<Place>,
) -> Result<Vec<String>, String> {
    let thread = super::turn::thread_key(host);
    let of_a_turn = before.is_some();
    let end = before.unwrap_or((i64::MAX, i64::MAX, i64::MAX));
    let dealt_with_to: Option<Place> = conn
        .query_row(
            &format!(
                "SELECT {OLDEST_FIRST} FROM turns t CROSS JOIN {IN_PLACE} u ON u.event_id = t.learner_event
                  WHERE t.thread = ?1 AND ({OLDEST_FIRST}) < (?2, ?3, ?4)
                  ORDER BY {NEWEST_FIRST} LIMIT 1"
            ),
            params![thread, end.0, end.1, end.2],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
        .map_err(fail)?;
    let start = dealt_with_to.unwrap_or((i64::MIN, i64::MIN, i64::MIN));
    conn.prepare(&format!(
        "SELECT event_id FROM {IN_PLACE} m
          WHERE thread = ?1 AND speaker = 'learner' AND kind = 'message'
            AND ({OLDEST_FIRST}) > (?2, ?3, ?4) AND ({OLDEST_FIRST}) < (?5, ?6, ?7)
            AND (?8 OR NOT EXISTS (SELECT 1 FROM earlier_handled h WHERE h.event_id = m.event_id))
          ORDER BY {NEWEST_FIRST}"
    ))
    .and_then(|mut statement| {
        statement
            .query_map(
                params![
                    thread, start.0, start.1, start.2, end.0, end.1, end.2, of_a_turn
                ],
                |r| r.get(0),
            )?
            .collect()
    })
    .map_err(fail)
}

pub(crate) fn reported(conn: &Connection, event: &str) -> Result<bool, String> {
    conn.query_row(
        "SELECT origin <> 'host_observed' FROM messages WHERE event_id = ?1",
        [event],
        |r| r.get(0),
    )
    .map_err(fail)
}

pub(crate) fn text(conn: &Connection, event: &str) -> Option<String> {
    conn.query_row(
        "SELECT text FROM messages WHERE event_id = ?1",
        [event],
        |r| r.get(0),
    )
    .optional()
    .ok()
    .flatten()
}

pub(crate) fn message(conn: &Connection, event: &str) -> Option<(String, String)> {
    conn.query_row(
        "SELECT speaker, text FROM messages WHERE event_id = ?1",
        [event],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .optional()
    .ok()
    .flatten()
}

pub(crate) fn metadata(conn: &Connection, event: &str) -> Option<Metadata> {
    let kept: String = conn
        .query_row(
            "SELECT metadata FROM messages WHERE event_id = ?1",
            [event],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten()?;
    metadata_of(&kept)
}

pub(crate) fn sent_at(conn: &Connection, event: &str) -> Option<i64> {
    conn.query_row(
        "SELECT coalesce(occurred_ms, captured_ms) FROM messages WHERE event_id = ?1",
        [event],
        |r| r.get(0),
    )
    .optional()
    .ok()
    .flatten()
}

pub(crate) struct Spoken {
    pub(crate) event: String,
    pub(crate) tutor: bool,
    pub(crate) at_ms: i64,
    pub(crate) text: String,
    pub(crate) said: Option<WindowSaid>,
}

const SPOKEN_AT_MOST: i64 = 400;

pub(crate) fn spoken(conn: &Connection, threads: &[&str], after: Option<&str>) -> Vec<Spoken> {
    let read = || -> rusqlite::Result<Vec<Spoken>> {
        let threads = serde_json::to_string(threads).unwrap_or_default();
        let (place, late, number) = after
            .map(|event| place_of(conn, event))
            .transpose()?
            .flatten()
            .unwrap_or((i64::MIN, i64::MIN, i64::MIN));
        let mut statement = conn.prepare(&format!(
            "SELECT event_id, speaker, coalesce(occurred_ms, captured_ms), text, metadata
               FROM {IN_PLACE}
              WHERE thread IN (SELECT value FROM json_each(?1))
                AND kind IN ('message', 'delivery') AND speaker IN ('learner', 'tutor')
                AND ({OLDEST_FIRST}) > (?2, ?3, ?4)
              ORDER BY {NEWEST_FIRST} LIMIT ?5"
        ))?;
        let mut found = statement
            .query_map(params![threads, place, late, number, SPOKEN_AT_MOST], |r| {
                Ok(Spoken {
                    event: r.get(0)?,
                    tutor: r.get::<_, String>(1)? == "tutor",
                    at_ms: r.get(2)?,
                    text: r.get(3)?,
                    said: metadata_of(&r.get::<_, String>(4)?).and_then(|kept| kept.said),
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        found.reverse();
        Ok(found)
    };
    read().unwrap_or_default()
}
