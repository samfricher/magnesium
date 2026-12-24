use std::cell::RefCell;
use std::ops::{Deref, DerefMut};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rusqlite::{Connection, ErrorCode, OpenFlags, Transaction, TransactionBehavior};

use crate::sql::Sql;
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

#[derive(Debug)]
pub(crate) struct Refused(String);

pub(crate) type Done<T = ()> = Result<T, Refused>;

impl From<rusqlite::Error> for Refused {
    fn from(error: rusqlite::Error) -> Self {
        Self(fail(error))
    }
}

impl From<serde_json::Error> for Refused {
    fn from(error: serde_json::Error) -> Self {
        Self(fail(error))
    }
}

impl From<String> for Refused {
    fn from(why: String) -> Self {
        Self(why)
    }
}

impl From<&str> for Refused {
    fn from(why: &str) -> Self {
        Self(why.to_owned())
    }
}

impl From<Refused> for String {
    fn from(Refused(why): Refused) -> Self {
        why
    }
}

pub(crate) fn path(workspace: &Workspace) -> PathBuf {
    workspace.control().join(STORE_FILE)
}

fn unlinked(workspace: &Workspace, path: &Path) -> Result<(), String> {
    crate::workspace::reject_symlink_components(path, workspace.control()).map_err(fail)?;
    let linked = |suffix: &&str| {
        let beside = PathBuf::from(format!("{}{suffix}", path.display()));
        std::fs::symlink_metadata(beside).is_ok_and(|found| found.file_type().is_symlink())
    };
    match ["", "-wal", "-shm", "-journal"].into_iter().find(linked) {
        Some(_) => Err(fail("a symlinked record store is not allowed")),
        None => Ok(()),
    }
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
    unlinked(workspace, &path)?;
    create_private(&path)?;
    let conn = prepare(connect(&path, OpenFlags::SQLITE_OPEN_READ_WRITE)?)?;
    if let Some(id) = still_to_own(workspace, &conn)? {
        let own = "INSERT OR IGNORE INTO meta(key, value) VALUES('workspace_id', ?1)";
        conn.execute(own, [id]).map_err(fail)?;
    }
    Ok(Record {
        conn: Some(conn),
        path,
    })
}

fn still_to_own(workspace: &Workspace, conn: &Connection) -> Done<Option<String>> {
    if !workspace.configured() {
        return Ok(None);
    }
    let id = workspace.id().map_err(fail)?;
    let owner = conn.row("SELECT value FROM meta WHERE key = 'workspace_id'", [])?;
    match owner as Option<(String,)> {
        Some((owner,)) if owner != id => {
            Err(fail("workspace_mismatch: this record belongs to another study folder").into())
        }
        owner => Ok(owner.is_none().then_some(id)),
    }
}

pub(crate) fn version(conn: &Connection) -> Done<i64> {
    let tables = "SELECT count(*) FROM sqlite_master WHERE type = 'table'";
    if conn.value::<i64>(tables, [])? == 0 {
        return Ok(0);
    }
    let found = conn.value::<String>("SELECT value FROM meta WHERE key = 'version'", []);
    let found = found.ok().and_then(|version| version.parse().ok());
    let found = found.ok_or_else(|| {
        fail("record.sqlite is not a Magnesium record, so nothing was changed in it")
    })?;
    if found == VERSION {
        return Ok(found);
    }
    let (by, then) = match found > VERSION {
        true => ("a newer", ". Update Magnesium to go on"),
        false => ("an earlier", ", so it was left as it is"),
    };
    Err(fail(format!(
        "this folder's record was written by {by} Magnesium (record version {found}; this one reads {VERSION}){then}."
    ))
    .into())
}

pub(crate) fn open_read(workspace: &Workspace) -> Result<Option<Record>, String> {
    let path = path(workspace);
    if let Some(record) = Record::kept_open(&path) {
        return record.reading_only(true).map(Some);
    }
    unlinked(workspace, &path)?;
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
        Ok::<_, String>(conn)
    };
    let mut conn = read()?;
    if version(&conn)? == VERSION {
        still_to_own(workspace, &conn)?;
    } else {
        drop(conn);
        drop(open(workspace)?);
        conn = read()?;
    }
    conn.execute_batch("PRAGMA temp_store=MEMORY;")
        .map_err(fail)?;
    super::strikes::leave_out(&conn)?;
    Record {
        conn: Some(conn),
        path,
    }
    .reading_only(true)
    .map(Some)
}

pub(crate) fn in_memory() -> Result<Connection, String> {
    prepare(Connection::open_in_memory().map_err(fail)?)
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

pub(super) fn prepare(conn: Connection) -> Result<Connection, String> {
    crate::locks::wait(&conn, WAIT).map_err(fail)?;
    keep_a_write_ahead_log(&conn).map_err(fail)?;
    conn.execute_batch(
        "PRAGMA foreign_keys=ON; PRAGMA recursive_triggers=ON; PRAGMA synchronous=NORMAL; PRAGMA temp_store=MEMORY;",
    )
    .map_err(fail)?;
    crate::workspace::apply_sync_policy(&conn).map_err(fail)?;
    if version(&conn)? != VERSION {
        create(&conn)?;
    }
    super::strikes::leave_out(&conn)?;
    Ok(conn)
}

fn create(conn: &Connection) -> Done {
    let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
    if version(&tx)? != VERSION {
        tx.execute_batch(SCHEMA)?;
        for table in WRITTEN_ONCE.iter().chain(&["turns", "tasks"]) {
            tx.execute_batch(&format!(
                "CREATE TRIGGER {table}_kept BEFORE DELETE ON {table}
                 BEGIN SELECT RAISE(ABORT, 'the record keeps every row of {table}'); END;"
            ))?;
        }
        for table in WRITTEN_ONCE {
            tx.execute_batch(&format!(
                "CREATE TRIGGER {table}_written_once BEFORE UPDATE ON {table}
                 BEGIN SELECT RAISE(ABORT, 'a row of {table} is written once'); END;"
            ))?;
        }
    }
    Ok(tx.commit()?)
}
