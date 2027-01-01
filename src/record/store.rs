use std::path::PathBuf;
use std::time::{Duration, Instant};

use rusqlite::{Connection, ErrorCode, OpenFlags, Transaction, TransactionBehavior};

use crate::sql::Sql;
use crate::workspace::Workspace;

pub(crate) const STORE_FILE: &str = "record.sqlite";
pub(crate) const VERSION: i64 = 10;
const WAIT: Duration = Duration::from_secs(5);
const SCHEMA: &str = include_str!("schema.sql");
const WRITTEN_ONCE: [&str; 19] = [
    "touches",
    "task_items",
    "answers",
    "answer_items",
    "notes",
    "choices",
    "corrections",
    "disputes",
    "sitting_ends",
    "openings",
    "amendments",
    "standing",
    "standing_ends",
    "observations",
    "explained_as",
    "task_words",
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

pub(crate) fn open(workspace: &Workspace) -> Done<Connection> {
    let path = path(workspace);
    crate::workspace::private_database(&path, workspace.control()).map_err(fail)?;
    let conn = prepare(Connection::open_with_flags(
        &path,
        OpenFlags::SQLITE_OPEN_READ_WRITE,
    )?)?;
    let id = workspace.id().map_err(fail)?;
    let owner = conn.row("SELECT value FROM meta WHERE key = 'workspace_id'", [])?;
    match owner {
        Some((owner,)) if owner == id => {}
        Some::<(String,)>(_) => {
            return Err(
                fail("workspace_mismatch: this record belongs to another study folder").into(),
            );
        }
        None => {
            let own = "INSERT OR IGNORE INTO meta(key, value) VALUES('workspace_id', ?1)";
            conn.execute(own, [id])?;
        }
    }
    Ok(conn)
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

pub(crate) fn open_read(workspace: &Workspace) -> Done<Option<Connection>> {
    if !path(workspace).try_exists().map_err(fail)? {
        return Ok(None);
    }
    open(workspace).map(Some)
}

pub(crate) fn in_memory() -> Done<Connection> {
    prepare(Connection::open_in_memory()?)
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

pub(super) fn prepare(conn: Connection) -> Done<Connection> {
    crate::locks::wait(&conn, WAIT)?;
    let made = version(&conn)? == VERSION;
    keep_a_write_ahead_log(&conn)?;
    conn.execute_batch(
        "PRAGMA foreign_keys=ON; PRAGMA recursive_triggers=ON; PRAGMA synchronous=NORMAL; PRAGMA temp_store=MEMORY;",
    )?;
    crate::workspace::apply_sync_policy(&conn)?;
    if made {
        let has = || {
            conn.value::<bool>(
                "SELECT EXISTS(SELECT 1 FROM pragma_table_info('standing') WHERE name = 'no_checks')",
                [],
            )
        };
        if !has()? {
            let added = conn.execute_batch(
                "ALTER TABLE standing ADD COLUMN no_checks INTEGER NOT NULL DEFAULT 0 CHECK (no_checks IN (0,1))",
            );
            if !has()? {
                added?;
            }
        }
    } else {
        create(&conn)?;
    }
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
