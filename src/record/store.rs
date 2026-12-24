use std::cell::RefCell;
use std::ops::{Deref, DerefMut};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rusqlite::{Connection, ErrorCode, OpenFlags, OptionalExtension, TransactionBehavior};

use crate::workspace::Workspace;

pub(crate) const STORE_FILE: &str = "record.sqlite";
pub(crate) const VERSION: i64 = 10;
const WAIT: Duration = Duration::from_secs(5);
const SCHEMA: &str = include_str!("schema.sql");
const WRITTEN_ONCE: [&str; 26] = [
    "touches",
    "task_items",
    "answers",
    "answer_items",
    "notes",
    "choices",
    "wishes",
    "threads",
    "corrections",
    "disputes",
    "sitting_ends",
    "openings",
    "amendments",
    "standing",
    "standing_ends",
    "observations",
    "observation_strikes",
    "explained_as",
    "explained_strikes",
    "answer_strikes",
    "task_words",
    "checks",
    "answer_checks",
    "item_moves",
    "task_openings",
    "messages",
];

pub(crate) fn fail(error: impl std::fmt::Display) -> String {
    format!("record: {error}")
}

pub(crate) fn path(workspace: &Workspace) -> PathBuf {
    workspace.control().join(STORE_FILE)
}

fn refuse_links(path: &Path) -> Result<(), String> {
    for suffix in ["", "-wal", "-shm", "-journal"] {
        let candidate = PathBuf::from(format!("{}{suffix}", path.display()));
        if std::fs::symlink_metadata(&candidate).is_ok_and(|m| m.file_type().is_symlink()) {
            return Err(fail("a symlinked record store is not allowed"));
        }
    }
    Ok(())
}

fn create_private(path: &Path) -> Result<(), String> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    match options.open(path) {
        Ok(_) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(e) => Err(fail(e)),
    }
}

thread_local! {
    static KEPT_OPEN: RefCell<Option<Vec<Record>>> = const { RefCell::new(None) };
    #[cfg(test)]
    pub(crate) static OPENINGS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn connect(path: &Path, flags: OpenFlags) -> Result<Connection, String> {
    #[cfg(test)]
    OPENINGS.set(OPENINGS.get() + 1);
    Connection::open_with_flags(path, flags).map_err(fail)
}

pub(crate) struct OpenedOnce(());

impl OpenedOnce {
    pub(crate) fn begin() -> Self {
        KEPT_OPEN.with_borrow_mut(|kept| *kept = Some(Vec::new()));
        Self(())
    }
}

impl Drop for OpenedOnce {
    fn drop(&mut self) {
        drop(KEPT_OPEN.take());
    }
}

#[derive(Debug)]
pub(crate) struct Record {
    conn: Option<Connection>,
    path: PathBuf,
}

impl Record {
    fn kept_open(path: &Path) -> Option<Self> {
        KEPT_OPEN.with_borrow_mut(|kept| {
            let kept = kept.as_mut()?;
            let at = kept.iter().position(|record| record.path == path)?;
            Some(kept.swap_remove(at))
        })
    }

    fn reading_only(self, only: bool) -> Result<Self, String> {
        self.pragma_update(None, "query_only", only).map_err(fail)?;
        Ok(self)
    }
}

impl Deref for Record {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        self.conn.as_ref().expect("open until it is dropped")
    }
}

impl DerefMut for Record {
    fn deref_mut(&mut self) -> &mut Connection {
        self.conn.as_mut().expect("open until it is dropped")
    }
}

impl Drop for Record {
    fn drop(&mut self) {
        let Some(conn) = self.conn.take() else {
            return;
        };
        let _ = KEPT_OPEN.try_with(|kept| {
            if let Ok(mut kept) = kept.try_borrow_mut()
                && let Some(kept) = kept.as_mut()
                && conn.is_autocommit()
            {
                kept.push(Self {
                    conn: Some(conn),
                    path: std::mem::take(&mut self.path),
                });
            }
        });
    }
}

pub(crate) fn open(workspace: &Workspace) -> Result<Record, String> {
    let path = path(workspace);
    if let Some(record) = Record::kept_open(&path) {
        return record.reading_only(false);
    }
    crate::workspace::reject_symlink_components(&path, workspace.control()).map_err(fail)?;
    refuse_links(&path)?;
    create_private(&path)?;
    let conn = prepare(connect(&path, OpenFlags::SQLITE_OPEN_READ_WRITE)?, || {
        own_ids(workspace)
    })?;
    if let Some(id) = folder_id(workspace)?
        && !owned(&conn, &id)?
    {
        conn.execute(
            "INSERT OR IGNORE INTO meta(key, value) VALUES('workspace_id', ?1)",
            [&id],
        )
        .map_err(fail)?;
        owned(&conn, &id)?;
    }
    Ok(Record {
        conn: Some(conn),
        path,
    })
}

fn own_ids(workspace: &Workspace) -> bool {
    !crate::course_map::names_items(workspace)
}

fn folder_id(workspace: &Workspace) -> Result<Option<String>, String> {
    if !workspace.configured() {
        return Ok(None);
    }
    workspace.id().map(Some).map_err(fail)
}

fn owned(conn: &Connection, id: &str) -> Result<bool, String> {
    let owner: Option<String> = conn
        .query_row(
            "SELECT value FROM meta WHERE key = 'workspace_id'",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(fail)?;
    match owner {
        Some(owner) if owner != id => Err(fail(
            "workspace_mismatch: this record belongs to another study folder",
        )),
        owner => Ok(owner.is_some()),
    }
}

pub(crate) fn version(conn: &Connection) -> Result<i64, String> {
    let tables: i64 = conn
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE type = 'table'",
            [],
            |r| r.get(0),
        )
        .map_err(fail)?;
    if tables == 0 {
        return Ok(0);
    }
    let found = conn
        .query_row("SELECT value FROM meta WHERE key = 'version'", [], |r| {
            r.get::<_, String>(0)
        })
        .ok()
        .and_then(|version| version.parse().ok())
        .ok_or_else(|| {
            fail("record.sqlite is not a Magnesium record, so nothing was changed in it")
        })?;
    if found != VERSION {
        let (by, then) = if found > VERSION {
            ("a newer", ". Update Magnesium to go on")
        } else {
            ("an earlier", ", so it was left as it is")
        };
        return Err(fail(format!(
            "this folder's record was written by {by} Magnesium (record version {found}; this one reads {VERSION}){then}."
        )));
    }
    Ok(found)
}

pub(crate) fn open_read(workspace: &Workspace) -> Result<Option<Record>, String> {
    let path = path(workspace);
    if let Some(record) = Record::kept_open(&path) {
        return record.reading_only(true).map(Some);
    }
    crate::workspace::reject_symlink_components(&path, workspace.control()).map_err(fail)?;
    refuse_links(&path)?;
    if !path.try_exists().map_err(fail)? {
        return Ok(None);
    }
    if KEPT_OPEN.with_borrow(Option::is_some) {
        return open(workspace)?.reading_only(true).map(Some);
    }
    let read = || {
        let conn = connect(&path, OpenFlags::SQLITE_OPEN_READ_WRITE)
            .or_else(|_| connect(&path, OpenFlags::SQLITE_OPEN_READ_ONLY))?;
        crate::locks::wait(&conn, WAIT).map_err(fail)?;
        conn.execute_batch("PRAGMA temp_store=MEMORY;")
            .map_err(fail)?;
        Ok::<_, String>(conn)
    };
    let mut conn = read()?;
    if version(&conn)? == VERSION {
        if let Some(id) = folder_id(workspace)? {
            owned(&conn, &id)?;
        }
    } else {
        drop(conn);
        drop(open(workspace)?);
        conn = read()?;
    }
    super::strikes::leave_out(&conn, || own_ids(workspace))?;
    conn.execute_batch("PRAGMA query_only=ON;").map_err(fail)?;
    Ok(Some(Record {
        conn: Some(conn),
        path,
    }))
}

#[cfg(test)]
pub(crate) fn in_memory() -> Result<Connection, String> {
    prepare(Connection::open_in_memory().map_err(fail)?, || true)
}

fn keep_a_write_ahead_log(conn: &Connection) -> rusqlite::Result<()> {
    let until = Instant::now() + WAIT;
    loop {
        match conn.query_row("PRAGMA journal_mode=WAL", [], |_| Ok(())) {
            Err(error)
                if Instant::now() < until
                    && matches!(
                        error.sqlite_error_code(),
                        Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked)
                    ) =>
            {
                std::thread::sleep(Duration::from_millis(2));
            }
            done => return done,
        }
    }
}

pub(super) fn prepare(
    mut conn: Connection,
    own_ids: impl FnOnce() -> bool,
) -> Result<Connection, String> {
    crate::locks::wait(&conn, WAIT).map_err(fail)?;
    keep_a_write_ahead_log(&conn).map_err(fail)?;
    conn.execute_batch(
        "PRAGMA foreign_keys=ON; PRAGMA recursive_triggers=ON; PRAGMA synchronous=NORMAL; PRAGMA temp_store=MEMORY;",
    )
    .map_err(fail)?;
    crate::workspace::apply_sync_policy(&conn).map_err(fail)?;
    if version(&conn)? != VERSION {
        create(&mut conn)?;
    }
    super::strikes::leave_out(&conn, own_ids)?;
    if !super::state::projections_current(&conn) {
        super::state::rebuild_projections(&mut conn)?;
    }
    Ok(conn)
}

fn create(conn: &mut Connection) -> Result<(), String> {
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(fail)?;
    if version(&tx)? != VERSION {
        tx.execute_batch(SCHEMA).map_err(fail)?;
        for table in WRITTEN_ONCE.iter().chain(&["turns", "tasks"]) {
            tx.execute_batch(&format!(
                "CREATE TRIGGER {table}_kept BEFORE DELETE ON {table}
                 BEGIN SELECT RAISE(ABORT, 'the record keeps every row of {table}'); END;"
            ))
            .map_err(fail)?;
        }
        for table in WRITTEN_ONCE {
            tx.execute_batch(&format!(
                "CREATE TRIGGER {table}_written_once BEFORE UPDATE ON {table}
                 BEGIN SELECT RAISE(ABORT, 'a row of {table} is written once'); END;"
            ))
            .map_err(fail)?;
        }
    }
    tx.commit().map_err(fail)
}
