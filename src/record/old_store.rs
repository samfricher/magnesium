use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::types::Value;
use rusqlite::{
    Connection, ErrorCode, OpenFlags, OptionalExtension, Row, TransactionBehavior, params,
};
use serde_json::json;
use sha2::{Digest, Sha256};

use super::earlier::{self, Older};
use super::store::fail;
use crate::workspace::Workspace;

const FILE: &str = "state.sqlite";
const SIDECARS: [&str; 3] = ["-wal", "-shm", "-journal"];
const KEPT_IN: &str = "backups";
const FAMILY: &str = "learner-model/v2";
const WAIT: Duration = Duration::from_millis(if cfg!(test) { 200 } else { 5_000 });
const WAIT_FOR_ANOTHER_IMPORT: Duration = Duration::from_secs(60);

pub(super) const TABLES: &str = r#"
CREATE TABLE IF NOT EXISTS earlier_handled(
  event_id TEXT PRIMARY KEY REFERENCES messages(event_id),
  outcome TEXT NOT NULL CHECK (outcome IN ('processed','no_change')),
  request TEXT
) STRICT;
CREATE TRIGGER IF NOT EXISTS earlier_handled_kept BEFORE DELETE ON earlier_handled
BEGIN SELECT RAISE(ABORT, 'the record keeps which earlier messages were dealt with'); END;
CREATE TRIGGER IF NOT EXISTS earlier_handled_written_once BEFORE UPDATE ON earlier_handled
BEGIN SELECT RAISE(ABORT, 'how an earlier message was dealt with is written once'); END;

CREATE TABLE IF NOT EXISTS earlier_lessons(
  thread TEXT PRIMARY KEY,
  session TEXT NOT NULL,
  goal TEXT NOT NULL,
  opened_ms INTEGER NOT NULL
) STRICT;
CREATE TRIGGER IF NOT EXISTS earlier_lessons_kept BEFORE DELETE ON earlier_lessons
BEGIN SELECT RAISE(ABORT, 'the record keeps every earlier lesson'); END;
CREATE TRIGGER IF NOT EXISTS earlier_lessons_written_once BEFORE UPDATE ON earlier_lessons
BEGIN SELECT RAISE(ABORT, 'an earlier lesson is written once'); END;

CREATE TABLE IF NOT EXISTS earlier_stores(
  import_no INTEGER PRIMARY KEY,
  outcome TEXT NOT NULL CHECK (outcome IN ('whole','part','nothing')),
  messages INTEGER NOT NULL,
  answers INTEGER NOT NULL,
  digest TEXT NOT NULL,
  kept_as TEXT NOT NULL UNIQUE,
  why TEXT,
  at_ms INTEGER NOT NULL
) STRICT;
CREATE TRIGGER IF NOT EXISTS earlier_stores_kept BEFORE DELETE ON earlier_stores
BEGIN SELECT RAISE(ABORT, 'the record keeps what was brought in from an earlier store'); END;
CREATE TRIGGER IF NOT EXISTS earlier_stores_written_once BEFORE UPDATE ON earlier_stores
BEGIN SELECT RAISE(ABORT, 'an import from an earlier store is written once'); END;
"#;

const MESSAGE_COLUMNS: [&str; 11] = [
    "event_id",
    "host_kind",
    "host_thread_id",
    "external_event_key",
    "speaker",
    "kind",
    "origin",
    "text",
    "metadata_json",
    "occurred_at_ms",
    "captured_at_ms",
];
const KEPT_MESSAGE: &str =
    "SELECT event_id, host_kind, host_thread_id, external_event_key, speaker, kind, origin, text,
       metadata, occurred_ms, captured_ms FROM messages WHERE event_id = ?1";
const KEEP_MESSAGE: &str =
    "INSERT INTO messages(event_id, host_kind, host_thread_id, external_event_key, speaker,
       kind, origin, text, metadata, occurred_ms, captured_ms, message_no)
     VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)";
const CAPTURED_AT: usize = 10;
const KEY_AT: usize = 3;

#[derive(Debug)]
enum Trouble {
    Refused(String),
    Waiting(String),
}

impl From<rusqlite::Error> for Trouble {
    fn from(error: rusqlite::Error) -> Self {
        Self::Waiting(error.to_string())
    }
}

impl From<String> for Trouble {
    fn from(error: String) -> Self {
        Self::Waiting(error)
    }
}

#[derive(Default)]
struct Source {
    messages: Vec<Vec<Value>>,
    handled: Vec<(String, String, Option<String>)>,
    lessons: Vec<(String, String, String, i64, bool)>,
    answers: Vec<Older>,
    why: Option<String>,
    unreadable: bool,
}

pub(super) fn path(workspace: &Workspace) -> PathBuf {
    workspace.control().join(FILE)
}

fn beside(path: &Path, suffix: &str) -> PathBuf {
    PathBuf::from(format!("{}{suffix}", path.display()))
}

pub(super) fn waits(workspace: &Workspace) -> bool {
    std::fs::symlink_metadata(path(workspace)).is_ok()
}

pub(super) fn bring_in(
    workspace: &Workspace,
    conn: &mut Connection,
    now_ms: i64,
) -> Result<Option<String>, String> {
    if !waits(workspace) {
        return Ok(None);
    }
    match copy_and_set_aside(workspace, conn, now_ms) {
        Ok(()) => Ok(None),
        Err(Trouble::Refused(why)) => Err(why),
        Err(Trouble::Waiting(_)) if !waits(workspace) => Ok(None),
        Err(Trouble::Waiting(why)) => Ok(Some(why)),
    }
}

fn refuse_links(workspace: &Workspace, path: &Path) -> Result<(), Trouble> {
    crate::workspace::reject_symlink_components(path, workspace.control())
        .map_err(|e| Trouble::Refused(fail(e)))?;
    for suffix in SIDECARS.into_iter().chain([""]) {
        match std::fs::symlink_metadata(beside(path, suffix)) {
            Ok(found) if found.file_type().is_symlink() || found.is_dir() => {
                return Err(Trouble::Refused(fail(
                    "workspace_mismatch: an earlier store that is a symlink or a folder is not allowed",
                )));
            }
            _ => {}
        }
    }
    Ok(())
}

fn copy_and_set_aside(
    workspace: &Workspace,
    conn: &mut Connection,
    now_ms: i64,
) -> Result<(), Trouble> {
    let path = path(workspace);
    refuse_links(workspace, &path)?;
    let held = hold(&path)?;
    let source = read(workspace, held.as_ref())?;
    let kept_as = keep(conn, workspace, &source, now_ms)?;
    #[cfg(windows)]
    drop(held);
    set_aside(workspace, &path, &kept_as)?;
    #[cfg(not(windows))]
    drop(held);
    Ok(())
}

fn damaged(error: &rusqlite::Error) -> bool {
    matches!(
        error.sqlite_error_code(),
        Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase)
    )
}

fn hold(path: &Path) -> Result<Option<Connection>, Trouble> {
    if std::fs::metadata(path)
        .map_err(|e| Trouble::Waiting(e.to_string()))?
        .len()
        == 0
    {
        return Ok(None);
    }
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)
        .or_else(|_| Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY))?;
    conn.busy_timeout(WAIT)?;
    let held = conn
        .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
        .and_then(|()| conn.execute_batch("BEGIN IMMEDIATE"));
    match held {
        Ok(()) => Ok(Some(conn)),
        Err(error) if damaged(&error) => Ok(Some(conn)),
        Err(error) if error.sqlite_error_code() == Some(ErrorCode::ReadOnly) => {
            conn.execute_batch("BEGIN")?;
            Ok(Some(conn))
        }
        Err(error) => Err(error.into()),
    }
}

fn read(workspace: &Workspace, old: Option<&Connection>) -> Result<Source, Trouble> {
    let mut source = Source::default();
    let Some(old) = old else {
        source.why = Some("it was empty".into());
        return Ok(source);
    };
    let owner = old
        .query_row(
            "SELECT workspace_id, storage_family FROM workspace_meta WHERE singleton = 1",
            [],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        )
        .optional();
    match owner {
        Ok(Some((id, family))) => {
            if id != workspace.id().map_err(fail)? {
                return Err(Trouble::Refused(fail(
                    "workspace_mismatch: the history kept before this version belongs to another study folder",
                )));
            }
            if family != FAMILY {
                source.why = Some(format!("it was kept in an unknown form, {family}"));
            }
        }
        Ok(None) => source.why = Some("it names no study folder".into()),
        Err(error) if damaged(&error) => source.damaged(&error),
        Err(error) if error.sqlite_error_code() == Some(ErrorCode::Unknown) => {
            source.why = Some("it was not a store this version knows".into());
        }
        Err(error) => return Err(error.into()),
    }
    let events = columns(old, "learning_events", &mut source)?;
    if MESSAGE_COLUMNS
        .iter()
        .all(|column| events.iter().any(|found| found == column))
    {
        source.messages = every(
            old,
            &format!("SELECT {} FROM learning_events", MESSAGE_COLUMNS.join(", ")),
            "event_no",
            &mut source,
            |r| (0..MESSAGE_COLUMNS.len()).map(|at| r.get(at)).collect(),
            |row: &Vec<Value>| row[0].clone(),
        )?;
        if events.iter().any(|found| found == "processed_request_id") {
            source.handled = every(
                old,
                "SELECT event_id, processing, processed_request_id FROM learning_events
                  WHERE processing IN ('processed','no_change')",
                "event_no",
                &mut source,
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                |row: &(String, String, Option<String>)| Value::Text(row.0.clone()),
            )?;
        }
    } else if source.why.is_none() {
        source.why = Some("it held no messages this version can read".into());
    }
    let bindings = columns(old, "host_bindings", &mut source)?;
    let sessions = columns(old, "learning_sessions", &mut source)?;
    if !bindings.is_empty() && !sessions.is_empty() {
        source.lessons = every(
            old,
            "SELECT b.host_kind || ':' || b.host_thread_id, s.session_id, s.goal, s.created_at_ms,
                    b.learning_active = 1 AND b.recording_enabled = 1
               FROM host_bindings b JOIN learning_sessions s ON s.session_id = b.session_id",
            "s.created_at_ms",
            &mut source,
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            |row: &(String, String, String, i64, bool)| Value::Text(row.0.clone()),
        )?;
    }
    let attempts = columns(old, "attempts", &mut source)?;
    if !attempts.is_empty() {
        source.answers = every(
            old,
            &earlier::attempts_sql(&attempts),
            "attempt_no",
            &mut source,
            earlier::older,
            |row: &Older| Value::Text(row.answer.clone()),
        )?;
    }
    if source.unreadable {
        let found: std::collections::BTreeSet<String> = source
            .messages
            .iter()
            .filter_map(|row| match &row[0] {
                Value::Text(id) => Some(id.clone()),
                _ => None,
            })
            .collect();
        source.handled.retain(|(event, _, _)| found.contains(event));
    }
    Ok(source)
}

impl Source {
    fn damaged(&mut self, error: &rusqlite::Error) {
        self.unreadable = true;
        self.why = Some(format!("the file is damaged: {error}"));
    }

    fn outcome(&self) -> &'static str {
        match self.why {
            None => "whole",
            Some(_) if self.messages.is_empty() && self.answers.is_empty() => "nothing",
            Some(_) => "part",
        }
    }

    fn digest(&self) -> String {
        let mut sha = Sha256::new();
        for row in &self.messages {
            for value in row {
                take(&mut sha, value);
            }
        }
        for (event, outcome, request) in &self.handled {
            sha.update(json!([event, outcome, request]).to_string());
        }
        for (thread, session, goal, opened, open) in &self.lessons {
            sha.update(json!([thread, session, goal, opened, open]).to_string());
        }
        for answer in &self.answers {
            sha.update(answer.to_json().to_string());
        }
        hex(&sha.finalize())
    }
}

fn take(sha: &mut Sha256, value: &Value) {
    let (kind, bytes): (u8, Vec<u8>) = match value {
        Value::Null => (0, Vec::new()),
        Value::Integer(n) => (1, n.to_be_bytes().to_vec()),
        Value::Real(x) => (2, x.to_bits().to_be_bytes().to_vec()),
        Value::Text(text) => (3, text.clone().into_bytes()),
        Value::Blob(bytes) => (4, bytes.clone()),
    };
    sha.update([kind]);
    sha.update((bytes.len() as u64).to_be_bytes());
    sha.update(bytes);
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn columns(old: &Connection, table: &str, source: &mut Source) -> Result<Vec<String>, Trouble> {
    let found = old
        .prepare("SELECT name FROM pragma_table_info(?1)")
        .and_then(|mut statement| statement.query_map([table], |r| r.get(0))?.collect());
    match found {
        Ok(names) => Ok(names),
        Err(error) if damaged(&error) => {
            source.damaged(&error);
            Ok(Vec::new())
        }
        Err(error) => Err(error.into()),
    }
}

fn every<T>(
    old: &Connection,
    sql: &str,
    order: &str,
    source: &mut Source,
    read: impl Fn(&Row<'_>) -> rusqlite::Result<T>,
    key: impl Fn(&T) -> Value,
) -> Result<Vec<T>, Trouble> {
    let mut run = |direction: &str| -> Result<(Vec<T>, bool), Trouble> {
        let mut found = Vec::new();
        let mut step = || -> rusqlite::Result<()> {
            let mut statement = old.prepare(&format!("{sql} ORDER BY {order} {direction}"))?;
            let mut rows = statement.query([])?;
            while let Some(row) = rows.next()? {
                found.push(read(row)?);
            }
            Ok(())
        };
        match step() {
            Ok(()) => Ok((found, true)),
            Err(error) if damaged(&error) => {
                source.damaged(&error);
                Ok((found, false))
            }
            Err(error) => Err(error.into()),
        }
    };
    let (mut found, whole) = run("ASC")?;
    if !whole {
        let (mut from_the_end, _) = run("DESC")?;
        from_the_end.retain(|row| !found.iter().any(|held| key(held) == key(row)));
        from_the_end.reverse();
        found.extend(from_the_end);
    }
    Ok(found)
}

fn keep(
    conn: &mut Connection,
    workspace: &Workspace,
    source: &Source,
    now_ms: i64,
) -> Result<String, Trouble> {
    let lasting = crate::workspace::syncs_to_disk();
    if lasting {
        conn.execute_batch(
            "PRAGMA synchronous=FULL; PRAGMA fullfsync=ON; PRAGMA checkpoint_fullfsync=ON;",
        )?;
    }
    conn.busy_timeout(WAIT_FOR_ANOTHER_IMPORT)?;
    let kept = keep_in_one_go(conn, workspace, source, now_ms);
    let settled = kept.and_then(|kept_as| {
        conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
        Ok(kept_as)
    });
    conn.busy_timeout(Duration::from_secs(5))?;
    if lasting {
        conn.execute_batch("PRAGMA synchronous=NORMAL; PRAGMA fullfsync=OFF;")?;
    }
    settled
}

fn keep_in_one_go(
    conn: &mut Connection,
    workspace: &Workspace,
    source: &Source,
    now_ms: i64,
) -> Result<String, Trouble> {
    let digest = source.digest();
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let mut sent = Vec::with_capacity(source.messages.len());
    let mut new = Vec::new();
    {
        let mut clash = tx.prepare(
            "SELECT EXISTS(SELECT 1 FROM messages WHERE host_kind = ?1 AND host_thread_id = ?2
                             AND external_event_key = ?3 AND kind = ?4 AND event_id <> ?5)",
        )?;
        let mut held = tx.prepare("SELECT EXISTS(SELECT 1 FROM messages WHERE event_id = ?1)")?;
        for row in &source.messages {
            let mut row = row.clone();
            if clash.query_row(params![row[1], row[2], row[3], row[5], row[0]], |r| {
                r.get(0)
            })? && let (Value::Text(event), Value::Text(key)) =
                (row[0].clone(), &mut row[KEY_AT])
            {
                *key = format!("{key}#{event}");
            }
            if !held.query_row([&row[0]], |r| r.get::<_, bool>(0))? {
                new.push(sent.len());
            }
            sent.push(row);
        }
    }
    let first = place(
        &tx,
        new.first().map(|at| &sent[*at][CAPTURED_AT]),
        new.len(),
    )?;
    {
        let mut message = tx.prepare(KEEP_MESSAGE)?;
        for (number, at) in (first..).zip(new) {
            let mut row = sent[at].clone();
            row.push(Value::Integer(number));
            message.execute(rusqlite::params_from_iter(row))?;
        }
        let mut handled = tx.prepare(
            "INSERT OR IGNORE INTO earlier_handled(event_id, outcome, request) VALUES(?1, ?2, ?3)",
        )?;
        for (event, outcome, request) in &source.handled {
            handled.execute(params![event, outcome, request])?;
        }
    }
    for (thread, session, goal, opened, open) in &source.lessons {
        tx.execute(
            "INSERT OR IGNORE INTO earlier_lessons(thread, session, goal, opened_ms) VALUES(?1, ?2, ?3, ?4)",
            params![thread, session, goal, opened],
        )?;
        if *open {
            tx.execute(
                "INSERT OR IGNORE INTO threads(thread, opened_ms) VALUES(?1, ?2)",
                params![thread, opened],
            )?;
        }
    }
    earlier::keep(&tx, &source.answers, now_ms)?;
    check(&tx, source, &sent)?;
    let kept_as = match kept_before(&tx, &digest)?
        .filter(|kept| !workspace.control().join(KEPT_IN).join(kept).exists())
    {
        Some(kept) => kept,
        None if !waits(workspace) => {
            return Err(Trouble::Waiting(
                "another program set the earlier store aside first".into(),
            ));
        }
        None => {
            let kept = format!(
                "state-{}-{}.sqlite",
                chrono::Utc::now().format("%Y%m%dT%H%M%SZ"),
                crate::workspace::os_random_hex(4).map_err(fail)?
            );
            tx.execute(
                "INSERT INTO earlier_stores(outcome, messages, answers, digest, kept_as, why, at_ms)
                 VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    source.outcome(),
                    source.messages.len() as i64,
                    source.answers.len() as i64,
                    digest,
                    kept,
                    source.why,
                    now_ms
                ],
            )?;
            kept
        }
    };
    tx.commit()?;
    Ok(kept_as)
}

fn kept_before(tx: &Connection, digest: &str) -> Result<Option<String>, Trouble> {
    Ok(tx
        .query_row(
            "SELECT kept_as FROM earlier_stores WHERE digest = ?1 ORDER BY import_no DESC LIMIT 1",
            [digest],
            |r| r.get(0),
        )
        .optional()?)
}

fn place(tx: &Connection, captured: Option<&Value>, count: usize) -> Result<i64, Trouble> {
    let (lowest, highest, latest): (Option<i64>, Option<i64>, Option<i64>) = tx.query_row(
        "SELECT min(message_no), max(message_no), max(captured_ms) FROM messages",
        [],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    let (Some(lowest), Some(highest), Some(latest)) = (lowest, highest, latest) else {
        return Ok(1);
    };
    Ok(match captured {
        Some(Value::Integer(captured)) if *captured < latest => lowest - count as i64,
        _ => highest + 1,
    })
}

fn check(tx: &Connection, source: &Source, sent: &[Vec<Value>]) -> Result<(), Trouble> {
    let mut kept = tx.prepare(KEPT_MESSAGE)?;
    for row in sent {
        let held: Option<Vec<Value>> = kept
            .query_row([&row[0]], |r| {
                (0..MESSAGE_COLUMNS.len()).map(|at| r.get(at)).collect()
            })
            .optional()?;
        if held.as_ref() != Some(row) {
            return Err(Trouble::Waiting(format!(
                "the copy of message {:?} differs from the original, so nothing was copied",
                row[0]
            )));
        }
    }
    let answers = earlier::held(tx)?;
    for answer in &source.answers {
        if answers.get(&answer.answer) != Some(answer) {
            return Err(Trouble::Waiting(format!(
                "the copy of answer {} differs from the original, so nothing was copied",
                answer.answer
            )));
        }
    }
    Ok(())
}

fn set_aside(workspace: &Workspace, path: &Path, kept_as: &str) -> Result<(), Trouble> {
    let folder = workspace.private_dir(Path::new(KEPT_IN)).map_err(fail)?;
    let kept = folder.join(kept_as);
    for suffix in SIDECARS.into_iter().chain([""]) {
        match std::fs::rename(beside(path, suffix), beside(&kept, suffix)) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(Trouble::Waiting(error.to_string())),
        }
    }
    #[cfg(unix)]
    for folder in [folder.as_path(), workspace.control()] {
        std::fs::File::open(folder)
            .and_then(|folder| crate::workspace::sync_to_disk(&folder))
            .map_err(fail)?;
    }
    Ok(())
}

pub(crate) fn brought_in(conn: &Connection) -> Result<Vec<serde_json::Value>, String> {
    conn.prepare(
        "SELECT outcome, messages, answers, kept_as, why, at_ms FROM earlier_stores ORDER BY import_no",
    )
    .and_then(|mut statement| {
        statement
            .query_map([], |r| {
                Ok(json!({
                    "outcome": r.get::<_, String>(0)?,
                    "messages": r.get::<_, i64>(1)?,
                    "answers": r.get::<_, i64>(2)?,
                    "kept_as": format!(".magnesium/{KEPT_IN}/{}", r.get::<_, String>(3)?),
                    "why": r.get::<_, Option<String>>(4)?,
                    "at_ms": r.get::<_, i64>(5)?,
                }))
            })?
            .collect()
    })
    .map_err(fail)
}

#[cfg(test)]
mod tests;
