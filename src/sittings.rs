use rusqlite::{Connection, OpenFlags, Transaction, TransactionBehavior, params};

use crate::sql::Sql;
use crate::study_day::SITTING_GAP_MS;
use crate::workspace::{Workspace, apply_sync_policy, private_database};

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS sitting(
  sitting_no INTEGER PRIMARY KEY,
  started_ms INTEGER NOT NULL,
  last_message_ms INTEGER NOT NULL,
  ended_ms INTEGER,
  ended_by TEXT,
  shown_ms INTEGER
)";
const LATEST: &str = "sitting_no = (SELECT max(sitting_no) FROM sitting)";

pub(crate) struct Sitting {
    pub(crate) started_ms: i64,
    pub(crate) ended_ms: Option<i64>,
    pub(crate) ended_by: Option<String>,
}

fn error(error: impl std::fmt::Display) -> String {
    format!("sittings: {error}")
}

fn open(workspace: &Workspace) -> Result<Connection, String> {
    let path = workspace.control().join("sittings.sqlite");
    private_database(&path, workspace.control()).map_err(error)?;
    let conn =
        Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_WRITE).map_err(error)?;
    conn.busy_timeout(crate::locks::at_most(std::time::Duration::from_secs(2)))
        .and_then(|()| apply_sync_policy(&conn))
        .and_then(|()| conn.execute_batch(SCHEMA))
        .map_err(error)?;
    Ok(conn)
}

pub(crate) fn learner_wrote(workspace: &Workspace, now_ms: i64) -> Result<bool, String> {
    let conn = open(workspace)?;
    let tx = Transaction::new_unchecked(&conn, TransactionBehavior::Immediate).map_err(error)?;
    let goes_on = tx
        .execute(
            &format!(
                "UPDATE sitting SET last_message_ms=?1, ended_ms=NULL, ended_by=NULL, shown_ms=NULL
                 WHERE {LATEST} AND ?1 - last_message_ms < ?2"
            ),
            [now_ms, SITTING_GAP_MS],
        )
        .map_err(error)?;
    if goes_on == 0 {
        tx.execute(
            "INSERT INTO sitting(started_ms, last_message_ms) VALUES(?1, ?1)",
            [now_ms],
        )
        .map_err(error)?;
    }
    tx.commit().map_err(error)?;
    Ok(goes_on == 0)
}

pub(crate) fn end(workspace: &Workspace, by: &str, now_ms: i64) -> Result<(), String> {
    open(workspace)?
        .execute(
            &format!("UPDATE sitting SET ended_ms=?1, ended_by=?2 WHERE {LATEST}"),
            params![now_ms, by],
        )
        .map(|_| ())
        .map_err(error)
}

pub(crate) fn latest(workspace: &Workspace) -> Result<Option<Sitting>, String> {
    if !workspace.control().join("sittings.sqlite").exists() {
        return Ok(None);
    }
    let found = open(workspace)?
        .row(
            &format!("SELECT started_ms, ended_ms, ended_by FROM sitting WHERE {LATEST}"),
            [],
        )
        .map_err(error)?;
    Ok(found.map(|(started_ms, ended_ms, ended_by)| Sitting {
        started_ms,
        ended_ms,
        ended_by,
    }))
}

pub(crate) fn claim_end_shown(workspace: &Workspace, now_ms: i64) -> Result<bool, String> {
    open(workspace)?
        .execute(
            &format!(
                "UPDATE sitting SET shown_ms=?1
                 WHERE {LATEST} AND coalesce(shown_ms, 0) < ended_ms"
            ),
            [now_ms],
        )
        .map(|changed| changed > 0)
        .map_err(error)
}
