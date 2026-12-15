use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};

pub(crate) use crate::study_day::{local_day, now_ms};
use crate::workspace::Workspace;

pub(crate) const STORE_FILE: &str = "sittings.sqlite";
const STORE_VERSION: i64 = 2;
const READ_VERSIONS: [i64; 2] = [1, STORE_VERSION];
pub(crate) const SITTING_GAP_MS: i64 = 3 * 60 * 60 * 1000;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS meta(
  singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
  version INTEGER NOT NULL,
  last_learner_ms INTEGER
);
CREATE TABLE IF NOT EXISTS sittings(
  sitting_no INTEGER PRIMARY KEY,
  sitting_id TEXT NOT NULL UNIQUE,
  started_ms INTEGER NOT NULL,
  day TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS sitting_ends(
  sitting_id TEXT PRIMARY KEY REFERENCES sittings(sitting_id),
  ended_ms INTEGER NOT NULL,
  ended_by TEXT,
  shown_ms INTEGER
);
";

pub(crate) struct Sittings {
    conn: Connection,
}

pub(crate) const FACTS_ENV: &str = "MAGNESIUM_FACTS_BEFORE_REPLY";

pub(crate) fn facts_before_reply() -> bool {
    std::env::var(FACTS_ENV).is_ok_and(|value| value == "1")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SittingNow {
    pub(crate) id: String,
    pub(crate) started_ms: i64,
    pub(crate) ended_ms: Option<i64>,
    pub(crate) ended_by: Option<String>,
    pub(crate) shown_ms: Option<i64>,
}

pub(crate) fn now_state_read_only(workspace: &Workspace) -> Result<Option<SittingNow>, String> {
    let path = workspace.control().join(STORE_FILE);
    if !path.try_exists().map_err(error)? {
        return Ok(None);
    }
    crate::workspace::reject_symlink_components(&path, workspace.control()).map_err(error)?;
    let conn = Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(error)?;
    conn.busy_timeout(crate::locks::at_most(Duration::from_secs(2)))
        .map_err(error)?;
    let has = |table: &str| -> Result<bool, String> {
        conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
            [table],
            |r| r.get(0),
        )
        .map_err(error)
    };
    if !has("sittings")? {
        return Ok(None);
    }
    let query = if has("sitting_ends")? {
        "SELECT s.sitting_id, s.started_ms, e.ended_ms, e.ended_by, e.shown_ms
         FROM sittings s LEFT JOIN sitting_ends e ON e.sitting_id = s.sitting_id
         ORDER BY s.sitting_no DESC LIMIT 1"
    } else {
        "SELECT sitting_id, started_ms, NULL, NULL, NULL FROM sittings ORDER BY sitting_no DESC LIMIT 1"
    };
    conn.query_row(query, [], |r| {
        Ok(SittingNow {
            id: r.get(0)?,
            started_ms: r.get(1)?,
            ended_ms: r.get(2)?,
            ended_by: r.get(3)?,
            shown_ms: r.get(4)?,
        })
    })
    .optional()
    .map_err(error)
}

fn error(error: impl std::fmt::Display) -> String {
    format!("sittings: {error}")
}

impl Sittings {
    pub(crate) fn open(workspace: &Workspace) -> Result<Self, String> {
        Self::open_with(workspace, true)?.ok_or_else(|| error("store missing"))
    }

    pub(crate) fn open_existing(workspace: &Workspace) -> Result<Option<Self>, String> {
        Self::open_with(workspace, false)
    }

    fn open_with(workspace: &Workspace, create: bool) -> Result<Option<Self>, String> {
        let path = workspace.control().join(STORE_FILE);
        for candidate in ["", "-wal", "-shm", "-journal"] {
            let candidate = PathBuf::from(format!("{}{candidate}", path.display()));
            if std::fs::symlink_metadata(&candidate).is_ok_and(|m| m.file_type().is_symlink()) {
                return Err(error("a symlinked sittings store is not allowed"));
            }
        }
        if create {
            create_private(&path)?;
        } else if !path.try_exists().map_err(error)? {
            return Ok(None);
        }
        let conn = Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE)
            .map_err(error)?;
        conn.busy_timeout(crate::locks::at_most(Duration::from_secs(2)))
            .map_err(error)?;
        conn.execute_batch("PRAGMA foreign_keys=ON;")
            .map_err(error)?;
        crate::workspace::apply_sync_policy(&conn).map_err(error)?;
        conn.execute_batch(SCHEMA).map_err(error)?;
        conn.execute(
            "INSERT OR IGNORE INTO meta(singleton,version) VALUES(1,?1)",
            [STORE_VERSION],
        )
        .map_err(error)?;
        let version: i64 = conn
            .query_row("SELECT version FROM meta", [], |r| r.get(0))
            .map_err(error)?;
        if !READ_VERSIONS.contains(&version) {
            return Err(error(format!(
                "store version {version} is not {STORE_VERSION}"
            )));
        }
        Ok(Some(Self { conn }))
    }

    fn write(&mut self) -> Result<Transaction<'_>, String> {
        self.conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(error)
    }

    pub(crate) fn note_learner_message(&mut self, now: i64) -> Result<bool, String> {
        let tx = self.write()?;
        let last: Option<i64> = tx
            .query_row("SELECT last_learner_ms FROM meta", [], |r| r.get(0))
            .map_err(error)?;
        tx.execute("UPDATE meta SET last_learner_ms=?1", [now])
            .map_err(error)?;
        let begins = last.is_none_or(|last| now - last >= SITTING_GAP_MS);
        if begins {
            tx.execute(
                "INSERT INTO sittings(sitting_id,started_ms,day) VALUES(?1,?2,?3)",
                params![
                    crate::ids::new_id("sitting")?,
                    now,
                    local_day(now).to_string()
                ],
            )
            .map_err(error)?;
        }
        tx.commit().map_err(error)?;
        Ok(begins)
    }

    fn current(&self) -> Result<Option<String>, String> {
        self.conn
            .query_row(
                "SELECT sitting_id FROM sittings ORDER BY sitting_no DESC LIMIT 1",
                [],
                |r| r.get(0),
            )
            .optional()
            .map_err(error)
    }

    pub(crate) fn end(&mut self, by: Option<&str>, now: i64) -> Result<Option<String>, String> {
        let Some(sitting) = self.current()? else {
            return Ok(None);
        };
        let tx = self.write()?;
        tx.execute(
            "INSERT INTO sitting_ends(sitting_id,ended_ms,ended_by) VALUES(?1,?2,?3)
             ON CONFLICT(sitting_id) DO UPDATE SET ended_ms=excluded.ended_ms, ended_by=excluded.ended_by",
            params![sitting, now, by],
        )
        .map_err(error)?;
        tx.commit().map_err(error)?;
        Ok(Some(sitting))
    }

    pub(crate) fn now_state(&self) -> Result<Option<SittingNow>, String> {
        self.conn
            .query_row(
                "SELECT s.sitting_id, s.started_ms, e.ended_ms, e.ended_by, e.shown_ms
                 FROM sittings s LEFT JOIN sitting_ends e ON e.sitting_id = s.sitting_id
                 ORDER BY s.sitting_no DESC LIMIT 1",
                [],
                |r| {
                    Ok(SittingNow {
                        id: r.get(0)?,
                        started_ms: r.get(1)?,
                        ended_ms: r.get(2)?,
                        ended_by: r.get(3)?,
                        shown_ms: r.get(4)?,
                    })
                },
            )
            .optional()
            .map_err(error)
    }

    pub(crate) fn reopen(&mut self) -> Result<(), String> {
        let Some(sitting) = self.current()? else {
            return Ok(());
        };
        let tx = self.write()?;
        tx.execute("DELETE FROM sitting_ends WHERE sitting_id=?1", [&sitting])
            .map_err(error)?;
        tx.commit().map_err(error)
    }

    pub(crate) fn claim_end_shown(&mut self, sitting: &str, now: i64) -> Result<bool, String> {
        let tx = self.write()?;
        let changed = tx
            .execute(
                "UPDATE sitting_ends SET shown_ms=?2 WHERE sitting_id=?1 AND (shown_ms IS NULL OR shown_ms < ended_ms)",
                params![sitting, now],
            )
            .map_err(error)?;
        tx.commit().map_err(error)?;
        Ok(changed > 0)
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
        Err(e) => Err(error(e)),
    }
}

#[cfg(test)]
mod tests;
