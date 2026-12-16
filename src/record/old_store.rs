use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rusqlite::config::DbConfig;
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
const LOGS: [&str; 2] = ["-wal", "-journal"];
const INDEX: &str = "-shm";
const KEPT_IN: &str = "backups";
const TRIAL: &str = "state-move-trial";
const FAMILY: &str = "learner-model/v2";
const WAIT_FOR_AN_OLDER_PROGRAM: Duration = Duration::from_millis(250);
const WAIT_FOR_ANOTHER_MOVE: Duration = Duration::from_secs(2);
const ONE_WAIT_LASTS: Duration = Duration::from_secs(10);
const IN_USE: &str = "another program has it open";

pub(super) const TABLES: &str = r#"
CREATE TABLE IF NOT EXISTS earlier_handled(
  event_id TEXT PRIMARY KEY REFERENCES messages(event_id),
  outcome TEXT NOT NULL CHECK (outcome IN ('processed','no_change','moved')),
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
const KEY_AT: usize = 3;
const CAPTURED_AT: usize = 10;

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
    for suffix in LOGS.into_iter().chain([INDEX, ""]) {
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

#[cfg(test)]
use tests::reached;
#[cfg(not(test))]
const fn reached(_: &str) {}

fn copy_and_set_aside(
    workspace: &Workspace,
    conn: &mut Connection,
    now_ms: i64,
) -> Result<(), Trouble> {
    let path = path(workspace);
    refuse_links(workspace, &path)?;
    let lasting = crate::workspace::syncs_to_disk();
    if lasting {
        conn.execute_batch("PRAGMA synchronous=FULL; PRAGMA fullfsync=ON;")?;
    }
    conn.busy_timeout(crate::locks::at_most(patience(
        &path,
        WAIT_FOR_ANOTHER_MOVE,
    )))?;
    let moved = move_over(workspace, conn, &path, now_ms);
    crate::locks::wait(conn, super::store::WAIT)?;
    if lasting {
        conn.execute_batch("PRAGMA synchronous=NORMAL; PRAGMA fullfsync=OFF;")?;
    }
    moved
}

fn move_over(
    workspace: &Workspace,
    conn: &mut Connection,
    path: &Path,
    now_ms: i64,
) -> Result<(), Trouble> {
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .inspect_err(|_| waited_for(path))?;
    if !waits(workspace) {
        return Ok(());
    }
    let folder = room_to_keep(workspace)?;
    let old = hold(workspace, path)?;
    reached("held");
    let mut source = read(&old)?;
    reached("read");
    let kept_as = copy(&tx, &folder, &mut source, now_ms)?;
    reached("copied");
    tx.commit()?;
    reached("committed");
    set_aside(workspace, path, &folder.join(kept_as), old)
}

static WAITED: std::sync::Mutex<Option<(PathBuf, Instant)>> = std::sync::Mutex::new(None);

fn waited_for(path: &Path) {
    *WAITED.lock().unwrap_or_else(|held| held.into_inner()) =
        Some((path.to_owned(), Instant::now()));
}

fn patience(path: &Path, at_most: Duration) -> Duration {
    let waited = WAITED.lock().unwrap_or_else(|held| held.into_inner());
    match waited.as_ref() {
        Some((held, at)) if held == path && at.elapsed() < ONE_WAIT_LASTS => Duration::ZERO,
        _ => at_most,
    }
}

fn room_to_keep(workspace: &Workspace) -> Result<PathBuf, Trouble> {
    let unusable = |error: std::io::Error| {
        Trouble::Waiting(format!(
            "the folder it would be kept in cannot take it: {error}"
        ))
    };
    let folder = workspace
        .private_dir(Path::new(KEPT_IN))
        .map_err(unusable)?;
    let (here, there) = (workspace.control().join(TRIAL), folder.join(TRIAL));
    let _ = std::fs::remove_file(&here);
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&here)
        .and_then(|file| {
            drop(file);
            std::fs::rename(&here, &there)?;
            std::fs::remove_file(&there)
        })
        .map_err(unusable)?;
    Ok(folder)
}

fn damaged(error: &rusqlite::Error) -> bool {
    matches!(
        error.sqlite_error_code(),
        Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase)
    )
}

fn in_use(error: &rusqlite::Error) -> bool {
    matches!(
        error.sqlite_error_code(),
        Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked)
    )
}

struct Old {
    conn: Option<Connection>,
    broken: Option<String>,
}

fn hold(workspace: &Workspace, path: &Path) -> Result<Old, Trouble> {
    let until = Instant::now() + patience(path, WAIT_FOR_AN_OLDER_PROGRAM);
    loop {
        if let Some(old) = take_hold(workspace, path)? {
            return Ok(old);
        }
        if Instant::now() >= until {
            waited_for(path);
            return Err(Trouble::Waiting(IN_USE.into()));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn take_hold(workspace: &Workspace, path: &Path) -> Result<Option<Old>, Trouble> {
    let gone = |error: std::io::Error| Trouble::Waiting(error.to_string());
    let found = identity(path).map_err(gone)?;
    make_writable(path).map_err(gone)?;
    if length(path) == 0 && length(&beside(path, "-wal")) > 0 {
        return Ok(Some(Old {
            conn: None,
            broken: Some("the file is empty and its log is not".into()),
        }));
    }
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    reached("opened");
    conn.busy_timeout(Duration::ZERO)?;
    if crate::workspace::syncs_to_disk() {
        conn.execute_batch("PRAGMA fullfsync=ON;")?;
    }
    match owner(&conn) {
        Err(error) if in_use(&error) => return Ok(None),
        Ok(Some((id, _))) if id != workspace.id().map_err(fail)? => {
            conn.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)?;
            return Err(Trouble::Refused(fail(
                "workspace_mismatch: the history kept before this version belongs to another study folder",
            )));
        }
        _ => {}
    }
    let broken = match alone_with(&conn) {
        Ok(true) => None,
        Ok(false) => return Ok(None),
        Err(error) if in_use(&error) => return Ok(None),
        Err(error) if damaged(&error) => {
            conn.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)?;
            Some(format!("the file is damaged: {error}"))
        }
        Err(error) => return Err(error.into()),
    };
    Ok((identity(path).map_err(gone)? == found).then_some(Old {
        conn: Some(conn),
        broken,
    }))
}

fn alone_with(conn: &Connection) -> rusqlite::Result<bool> {
    conn.query_row("PRAGMA journal_mode=DELETE", [], |_| Ok(()))?;
    conn.execute_batch("BEGIN EXCLUSIVE")?;
    let mode: String = conn.query_row("PRAGMA journal_mode", [], |r| r.get(0))?;
    Ok(mode != "wal")
}

fn length(path: &Path) -> u64 {
    std::fs::symlink_metadata(path).map_or(0, |found| found.len())
}

#[cfg(unix)]
fn identity(path: &Path) -> std::io::Result<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    std::fs::symlink_metadata(path).map(|found| (found.dev(), found.ino()))
}

#[cfg(not(unix))]
fn identity(path: &Path) -> std::io::Result<(u64, u64)> {
    std::fs::symlink_metadata(path).map(|_| (0, 0))
}

#[cfg(unix)]
fn make_writable(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::symlink_metadata(path)?.permissions().mode();
    if mode & 0o200 != 0 {
        return Ok(());
    }
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
}

#[cfg(not(unix))]
const fn make_writable(_: &Path) -> std::io::Result<()> {
    Ok(())
}

fn owner(old: &Connection) -> rusqlite::Result<Option<(String, String)>> {
    old.query_row(
        "SELECT workspace_id, storage_family FROM workspace_meta WHERE singleton = 1",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .optional()
}

fn read(old: &Old) -> Result<Source, Trouble> {
    let mut source = Source {
        why: old.broken.clone(),
        ..Default::default()
    };
    let Some(old) = &old.conn else {
        return Ok(source);
    };
    match owner(old) {
        Ok(Some((_, family))) => {
            if family != FAMILY {
                source.why = Some(format!("it was kept in an unknown form, {family}"));
            }
        }
        Ok(None) => source.why = Some("it names no study folder".into()),
        Err(error) if damaged(&error) => source.damaged(&error),
        Err(error) if error.sqlite_error_code() == Some(ErrorCode::Unknown) => {
            let empty: bool =
                old.query_row("SELECT count(*) = 0 FROM sqlite_master", [], |r| r.get(0))?;
            source.why = Some(if empty {
                "it was empty".into()
            } else {
                "it was not a store this version knows".into()
            });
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
            message,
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
    Ok(source)
}

fn message(r: &Row<'_>) -> rusqlite::Result<Vec<Value>> {
    (0..MESSAGE_COLUMNS.len()).map(|at| r.get(at)).collect()
}

const NAMED: usize = 10;

impl Source {
    fn damaged(&mut self, error: &rusqlite::Error) {
        self.why = Some(format!("the file is damaged: {error}"));
    }

    fn left_out(&mut self, rows: usize) {
        self.why
            .get_or_insert_with(|| format!("rows whose bytes are damaged were left out: {rows}"));
    }

    fn refused(&mut self, rows: &[String]) {
        if rows.is_empty() {
            return;
        }
        let mut named = rows
            .iter()
            .take(NAMED)
            .cloned()
            .collect::<Vec<_>>()
            .join(", ");
        if rows.len() > NAMED {
            named.push_str(", …");
        }
        let said = match rows.len() {
            1 => format!(
                "1 earlier message or mark could not be brought in and is kept only in the set-aside file: {named}"
            ),
            many => format!(
                "{many} earlier messages or marks could not be brought in and are kept only in the set-aside file: {named}"
            ),
        };
        self.why = Some(match self.why.take() {
            Some(before) => format!("{before}; {said}"),
            None => said,
        });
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
        let mut unreadable = 0;
        let mut step = || -> rusqlite::Result<()> {
            let mut statement = old.prepare(&format!("{sql} ORDER BY {order} {direction}"))?;
            let mut rows = statement.query([])?;
            while let Some(row) = rows.next()? {
                match read(row) {
                    Ok(row) => found.push(row),
                    Err(error) if error.sqlite_error().is_none() => unreadable += 1,
                    Err(error) => return Err(error),
                }
            }
            Ok(())
        };
        match step() {
            Ok(()) => {
                if unreadable > 0 {
                    source.left_out(unreadable);
                }
                Ok((found, true))
            }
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

fn copy(
    tx: &Connection,
    folder: &Path,
    source: &mut Source,
    now_ms: i64,
) -> Result<String, Trouble> {
    let mut sent = Vec::with_capacity(source.messages.len());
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
            let new = !held.query_row([&row[0]], |r| r.get::<_, bool>(0))?;
            sent.push((row, new));
        }
    }
    let new = sent.iter().filter(|(_, new)| *new).count();
    let first = sent
        .iter()
        .find(|(_, new)| *new)
        .map(|(row, _)| &row[CAPTURED_AT]);
    let mut numbers = place(tx, first, new)?..;
    let mut kept_rows = Vec::with_capacity(sent.len());
    let mut refused = Vec::new();
    {
        let handled: std::collections::HashMap<&str, (&str, Option<&str>)> = source
            .handled
            .iter()
            .map(|(event, outcome, request)| {
                (event.as_str(), (outcome.as_str(), request.as_deref()))
            })
            .collect();
        let mut message = tx.prepare(KEEP_MESSAGE)?;
        let mut kept = tx.prepare(KEPT_MESSAGE)?;
        let mut dealt_with = tx.prepare(
            "INSERT INTO earlier_handled(event_id, outcome, request) VALUES(?1, ?2, ?3)
             ON CONFLICT(event_id) DO NOTHING",
        )?;
        for (at, (row, new)) in sent.iter().enumerate() {
            let number = new.then(|| numbers.next()).flatten();
            let whole = one_row(tx, || {
                if let Some(number) = number {
                    message.execute(rusqlite::params_from_iter(
                        row.iter().cloned().chain([Value::Integer(number)]),
                    ))?;
                }
                let held: Option<Vec<Value>> = kept
                    .query_row([&row[0]], |r| {
                        (0..MESSAGE_COLUMNS.len()).map(|at| r.get(at)).collect()
                    })
                    .optional()?;
                if held.as_ref() != Some(row) {
                    return Ok(false);
                }
                let (outcome, request) = match &row[0] {
                    Value::Text(event) => handled.get(event.as_str()).copied(),
                    _ => None,
                }
                .unwrap_or(("moved", None));
                dealt_with.execute(params![row[0], outcome, request])?;
                Ok(true)
            })?;
            if whole {
                kept_rows.push(at);
            } else {
                refused.push(name(&row[0]));
            }
        }
    }
    let mut messages = std::mem::take(&mut source.messages);
    source.messages = kept_rows
        .into_iter()
        .map(|at| std::mem::take(&mut messages[at]))
        .collect();
    let brought: std::collections::HashSet<String> =
        source.messages.iter().map(|row| name(&row[0])).collect();
    source
        .handled
        .retain(|(event, _, _)| brought.contains(event));
    let mut answers = Vec::with_capacity(source.answers.len());
    for answer in std::mem::take(&mut source.answers) {
        if one_row(tx, || earlier::keep(tx, &answer, now_ms))? {
            answers.push(answer);
        } else {
            refused.push(answer.answer);
        }
    }
    source.answers = answers;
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
    source.refused(&refused);
    let digest = source.digest();
    if let Some(kept) = kept_before(tx, &digest)?
        && !folder.join(&kept).exists()
    {
        return Ok(kept);
    }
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
    Ok(kept)
}

fn name(event: &Value) -> String {
    match event {
        Value::Text(event) => event.clone(),
        other => format!("{other:?}"),
    }
}

fn one_row(
    tx: &Connection,
    keep: impl FnOnce() -> rusqlite::Result<bool>,
) -> Result<bool, Trouble> {
    tx.execute_batch("SAVEPOINT one_row")?;
    let whole = match keep() {
        Ok(whole) => whole,
        Err(error) if error.sqlite_error_code() == Some(ErrorCode::ConstraintViolation) => false,
        Err(error) => return Err(error.into()),
    };
    if !whole {
        tx.execute_batch("ROLLBACK TO one_row")?;
    }
    tx.execute_batch("RELEASE one_row")?;
    Ok(whole)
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

fn set_aside(workspace: &Workspace, path: &Path, kept: &Path, old: Old) -> Result<(), Trouble> {
    let trouble = |error: std::io::Error| Trouble::Waiting(error.to_string());
    for log in LOGS.into_iter().filter(|_| old.broken.is_some()) {
        match std::fs::copy(beside(path, log), beside(kept, log)) {
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(trouble(error)),
        }
    }
    reached("beside");
    #[cfg(windows)]
    drop(old);
    std::fs::rename(path, kept).map_err(trouble)?;
    reached("moved");
    #[cfg(not(windows))]
    drop(old);
    for left in LOGS.into_iter().chain([INDEX]) {
        let _ = std::fs::remove_file(beside(path, left));
    }
    #[cfg(unix)]
    for folder in [
        kept.parent().unwrap_or(workspace.control()),
        workspace.control(),
    ] {
        std::fs::File::open(folder)
            .and_then(|folder| crate::workspace::sync_to_disk(&folder))
            .map_err(trouble)?;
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
