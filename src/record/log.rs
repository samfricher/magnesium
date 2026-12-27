use rusqlite::{Connection, Transaction, TransactionBehavior, params};

use super::store::{self, Done, fail};
use super::turn::thread_key;
use crate::message::{
    ASIDE, DELIVERY, HostContext, Metadata, NewMessage, Origin, Speaker, TEXT_BYTES, WindowSaid,
};
use crate::sql::{Sql, rows_of};
use crate::study_day::{local_day, now_ms};
use crate::workspace::Workspace;

pub(crate) const INACTIVE: &str =
    "learning_inactive: no lesson is open in this conversation, so this message was not kept";
const ALREADY_KEPT: &str = "event_key_conflict";
const MOST_ASIDES: usize = 40;
const SPOKEN_AT_MOST: i64 = 400;

rows_of! {
    struct Kept {
        event_id: String,
        speaker: String,
        origin: String,
        text: String,
        metadata: String,
        at: i64,
    }
}

pub(crate) fn number_of(conn: &Connection, event: &str) -> rusqlite::Result<Option<i64>> {
    let found = conn.row(
        "SELECT message_no FROM messages WHERE event_id = ?1",
        [event],
    )?;
    Ok(found.map(|(number,)| number))
}

pub(crate) fn kept(conn: &Connection, event: &str) -> Option<Kept> {
    let found = conn.row(
        "SELECT event_id, speaker, origin, text, metadata, coalesce(occurred_ms, captured_ms) AS at
           FROM messages WHERE event_id = ?1",
        [event],
    );
    found.ok().flatten()
}

fn metadata_of(text: &str) -> Option<Metadata> {
    serde_json::from_str(text).ok()
}

pub(crate) fn text(conn: &Connection, event: &str) -> Option<String> {
    Some(kept(conn, event)?.text)
}

pub(crate) fn metadata(conn: &Connection, event: &str) -> Option<Metadata> {
    metadata_of(&kept(conn, event)?.metadata)
}

pub(crate) fn lesson_open(conn: &Connection, host: &HostContext) -> Result<bool, String> {
    let open = "SELECT EXISTS(SELECT 1 FROM threads WHERE thread = ?1)";
    conn.value(open, [thread_key(host)]).map_err(fail)
}

pub(crate) fn last_day(conn: &Connection, thread: &str) -> Option<chrono::NaiveDate> {
    let last = conn.value::<Option<i64>>(
        "SELECT max(coalesce(occurred_ms, captured_ms)) FROM messages WHERE thread = ?1",
        [thread],
    );
    last.ok().flatten().map(local_day)
}

pub(crate) fn open_lesson(
    conn: &Connection,
    host: &HostContext,
    now_ms: i64,
) -> Result<(), String> {
    if !lesson_open(conn, host)? {
        conn.execute(
            "INSERT OR IGNORE INTO threads(thread, opened_ms) VALUES(?1, ?2)",
            params![thread_key(host), now_ms],
        )
        .map_err(fail)?;
    }
    Ok(())
}

pub(crate) fn capture(
    conn: &Connection,
    host: &HostContext,
    message: &NewMessage,
    now_ms: i64,
) -> Result<String, String> {
    in_one_step(conn, |tx| {
        if !lesson_open(tx, host)? {
            return Err(INACTIVE.into());
        }
        keep(tx, host, message, Origin::HostObserved, now_ms)
    })
}

pub(crate) fn capture_prompt(
    conn: &Connection,
    host: &HostContext,
    message: &NewMessage,
    now_ms: i64,
) -> Result<String, String> {
    match capture(conn, host, message, now_ms) {
        Err(error) if error.starts_with(ALREADY_KEPT) => {
            let said = serde_json::to_vec(&(&message.text, &message.metadata)).map_err(fail)?;
            let queued = NewMessage {
                key: format!("{}:{}", message.key, crate::adapter::sha256_hex(&said)),
                ..message.clone()
            };
            capture(conn, host, &queued, now_ms)
        }
        kept => kept,
    }
}

pub(crate) fn capture_opening(
    conn: &Connection,
    host: &HostContext,
    message: &NewMessage,
    origin: Origin,
    now_ms: i64,
) -> Result<String, String> {
    in_one_step(conn, |tx| {
        open_lesson(tx, host, now_ms)?;
        keep(tx, host, message, origin, now_ms)
    })
}

fn in_one_step(
    conn: &Connection,
    write: impl FnOnce(&Connection) -> Done<String>,
) -> Result<String, String> {
    let kept = || {
        let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
        let event = write(&tx)?;
        tx.commit()?;
        Ok::<_, store::Refused>(event)
    };
    Ok(kept()?)
}

fn keep(
    tx: &Connection,
    host: &HostContext,
    message: &NewMessage,
    origin: Origin,
    now_ms: i64,
) -> Done<String> {
    let metadata = serde_json::to_string(&message.metadata)?;
    let length = message.text.len();
    if length > TEXT_BYTES {
        return Err(format!(
            "field_too_large: text is {length} bytes, over its limit of {TEXT_BYTES}"
        )
        .into());
    }
    let held = tx.row::<Kept>(
        "SELECT event_id, speaker, origin, text, metadata, captured_ms AS at FROM messages
          WHERE host_kind = ?1 AND host_thread_id = ?2 AND external_event_key = ?3 AND kind = ?4",
        params![
            host.host_kind,
            host.host_thread_id,
            message.key,
            message.kind
        ],
    );
    if let Some(held) = held? {
        let same = held.text == message.text
            && metadata_of(&held.metadata).as_ref() == Some(&message.metadata);
        return match same {
            true => Ok(held.event_id),
            false => Err(format!(
                "{ALREADY_KEPT}: a different message is already kept under {}",
                message.key
            )
            .into()),
        };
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
    )?;
    Ok(event)
}

pub(crate) fn waiting(conn: &Connection, host: &HostContext) -> Result<Vec<String>, String> {
    waiting_before(conn, host, None)
}

pub(crate) fn waiting_before(
    conn: &Connection,
    host: &HostContext,
    event: Option<&str>,
) -> Result<Vec<String>, String> {
    let waiting = conn.values(
        "WITH until(no) AS (SELECT iif(?2 IS NULL, 9e18, (SELECT message_no FROM messages WHERE event_id = ?2)))
         SELECT event_id FROM messages, until
          WHERE thread = ?1 AND speaker = 'learner' AND kind = 'message' AND message_no < until.no
            AND message_no > coalesce((SELECT max(u.message_no) FROM turns t
                                         JOIN messages u ON u.event_id = t.learner_event
                                        WHERE t.thread = ?1 AND u.message_no < until.no), 0)
          ORDER BY message_no DESC",
        params![thread_key(host), event],
    );
    waiting.map_err(fail)
}

pub(crate) struct Spoken {
    pub(crate) event: String,
    pub(crate) tutor: bool,
    pub(crate) at_ms: i64,
    pub(crate) text: String,
    pub(crate) said: Option<WindowSaid>,
}

pub(crate) fn spoken(conn: &Connection, thread: &str, after: Option<&str>) -> Vec<Spoken> {
    let found = conn.rows::<Kept>(
        "SELECT event_id, speaker, origin, text, metadata, coalesce(occurred_ms, captured_ms) AS at
           FROM messages
          WHERE thread = ?1 AND kind IN ('message', 'delivery') AND speaker IN ('learner', 'tutor')
            AND message_no > coalesce((SELECT message_no FROM messages WHERE event_id = ?2), 0)
          ORDER BY message_no DESC LIMIT ?3",
        params![thread, after, SPOKEN_AT_MOST],
    );
    let spoken = found
        .unwrap_or_default()
        .into_iter()
        .rev()
        .map(|kept| Spoken {
            tutor: kept.speaker == Speaker::Tutor.as_str(),
            said: metadata_of(&kept.metadata).and_then(|kept| kept.said),
            event: kept.event_id,
            at_ms: kept.at,
            text: kept.text,
        });
    spoken.collect()
}

fn tutor_said(key: String, kind: &str, text: &str) -> NewMessage {
    NewMessage {
        key,
        speaker: Speaker::Tutor,
        kind: kind.into(),
        text: text.to_owned(),
        metadata: Metadata::default(),
    }
}

fn in_lesson(workspace: &Workspace, host: &HostContext) -> Result<Option<Connection>, String> {
    let Some(conn) = store::open_read(workspace)? else {
        return Ok(None);
    };
    Ok(lesson_open(&conn, host)?.then_some(conn))
}

pub(crate) fn keep_reply(
    workspace: &Workspace,
    host: &HostContext,
    key: &str,
    text: &str,
) -> Result<(), String> {
    let Some(conn) = in_lesson(workspace, host)? else {
        return Ok(());
    };
    let reply = tutor_said(key.to_owned(), DELIVERY, text);
    let event = match capture(&conn, host, &reply, now_ms()) {
        Err(error) if error.starts_with(ALREADY_KEPT) => {
            return aside(&conn, host, key, text, now_ms());
        }
        captured => captured?,
    };
    conn.execute(
        "WITH heard(turn_no, message_no, reported, key) AS (
           SELECT t.turn_no, m.message_no, t.learner_reported, m.external_event_key
             FROM turns t JOIN messages m ON m.event_id = t.learner_event
            WHERE t.thread = ?1),
         answered(message_no) AS (
           SELECT coalesce(
             (SELECT message_no FROM messages
               WHERE thread = ?1 AND external_event_key = ?3 AND kind = 'message'),
             (SELECT message_no FROM heard ORDER BY turn_no DESC LIMIT 1)))
         UPDATE turns SET reply_event = ?2
          WHERE reply_event IS NULL AND turn_no IN
            (SELECT turn_no FROM heard JOIN answered ON heard.message_no >= answered.message_no
              WHERE heard.reported OR heard.key = ?3 OR heard.key LIKE ?3 || ':%')",
        params![
            thread_key(host),
            event,
            crate::adapter::native_capture::event_key(key)
        ],
    )
    .map_err(fail)?;
    Ok(())
}

pub(crate) fn unrecorded(
    workspace: &Workspace,
    host: &HostContext,
    key: &str,
) -> Result<bool, String> {
    let Some(conn) = in_lesson(workspace, host)? else {
        return Ok(false);
    };
    conn.value(
        "SELECT EXISTS(SELECT 1 FROM messages
          WHERE thread = ?1 AND kind = 'message'
            AND (external_event_key = ?2 OR external_event_key LIKE ?2 || ':%')
            AND message_no > coalesce((SELECT max(m.message_no) FROM turns t
                                         JOIN messages m ON m.event_id = t.learner_event
                                        WHERE t.thread = ?1), 0))",
        params![thread_key(host), key],
    )
    .map_err(fail)
}

pub(crate) fn keep_cut_reply(
    workspace: &Workspace,
    host: &HostContext,
    words: &str,
) -> Result<(), String> {
    let Some(conn) = in_lesson(workspace, host)? else {
        return Ok(());
    };
    let answered = conn.row::<(i64,)>(
        "SELECT message_no FROM messages WHERE thread = ?1 AND kind = 'message'
          ORDER BY message_no DESC LIMIT 1",
        params![thread_key(host)],
    );
    match answered.map_err(fail)? {
        Some((message,)) => aside(&conn, host, &format!("cut:{message}"), words, now_ms()),
        None => Ok(()),
    }
}

pub(crate) fn keep_aside(
    workspace: &Workspace,
    host: &HostContext,
    key: &str,
    text: &str,
) -> Result<(), String> {
    match in_lesson(workspace, host)? {
        Some(conn) => aside(&conn, host, key, text, now_ms()),
        None => Ok(()),
    }
}

fn aside(
    conn: &Connection,
    host: &HostContext,
    key: &str,
    text: &str,
    at_ms: i64,
) -> Result<(), String> {
    for nth in 1..=MOST_ASIDES {
        let key = match nth {
            1 => key.to_owned(),
            nth => format!("{key}:{nth}"),
        };
        let words = tutor_said(key, ASIDE, text);
        match capture(conn, host, &words, at_ms) {
            Err(error) if error.starts_with(ALREADY_KEPT) => {}
            kept => return kept.map(drop),
        }
    }
    Ok(())
}

pub(crate) struct CutShort {
    pub(crate) turn: String,
    pub(crate) answers: String,
    pub(crate) said: crate::asides::Said,
}

pub(crate) fn keep_replies_cut_short(
    workspace: &Workspace,
    host: &HostContext,
    replies: Vec<CutShort>,
) -> Result<(), String> {
    if replies.is_empty() {
        return Ok(());
    }
    let Some(conn) = in_lesson(workspace, host)? else {
        return Ok(());
    };
    for CutShort {
        turn,
        answers,
        said,
    } in replies
    {
        let owed = conn.value(
            "SELECT EXISTS(SELECT 1 FROM messages WHERE host_kind = ?1 AND host_thread_id = ?2
                             AND external_event_key = ?4 AND speaker = 'learner')
                AND NOT EXISTS(SELECT 1 FROM messages WHERE host_kind = ?1 AND host_thread_id = ?2
                                 AND external_event_key = ?3 AND speaker = 'tutor')",
            params![host.host_kind, host.host_thread_id, turn, answers],
        );
        if owed.map_err(fail)? {
            let at_ms = said.at_ms.unwrap_or_else(now_ms);
            aside(&conn, host, &turn, &said.words, at_ms)?;
        }
    }
    Ok(())
}
