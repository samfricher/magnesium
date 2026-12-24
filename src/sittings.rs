use rusqlite::{Connection, OpenFlags, params};

use crate::sql::Sql;
pub(crate) use crate::study_day::local_day;
use crate::workspace::{Workspace, apply_sync_policy, open_private_lock};

const GAP_MS: i64 = 3 * 60 * 60 * 1000;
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
    pub(crate) shown_ms: Option<i64>,
}

fn error(error: impl std::fmt::Display) -> String {
    format!("sittings: {error}")
}

fn open(workspace: &Workspace) -> Result<Connection, String> {
    let path = workspace.private_file("sittings.sqlite").map_err(error)?;
    if !path.exists() {
        open_private_lock(&path).map_err(error)?;
    }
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
    let goes_on = conn
        .execute(
            &format!(
                "UPDATE sitting SET last_message_ms=?1, ended_ms=NULL, ended_by=NULL, shown_ms=NULL
                 WHERE {LATEST} AND ?1 - last_message_ms < ?2"
            ),
            [now_ms, GAP_MS],
        )
        .map_err(error)?;
    if goes_on == 0 {
        conn.execute(
            "INSERT INTO sitting(started_ms, last_message_ms) VALUES(?1, ?1)",
            [now_ms],
        )
        .map_err(error)?;
    }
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
            &format!("SELECT started_ms, ended_ms, ended_by, shown_ms FROM sitting WHERE {LATEST}"),
            [],
        )
        .map_err(error)?;
    Ok(
        found.map(|(started_ms, ended_ms, ended_by, shown_ms)| Sitting {
            started_ms,
            ended_ms,
            ended_by,
            shown_ms,
        }),
    )
}

pub(crate) fn claim_end_shown(workspace: &Workspace, now_ms: i64) -> Result<bool, String> {
    open(workspace)?
        .execute(
            &format!(
                "UPDATE sitting SET shown_ms=?1
                 WHERE {LATEST} AND (shown_ms IS NULL OR shown_ms < ended_ms)"
            ),
            [now_ms],
        )
        .map(|changed| changed > 0)
        .map_err(error)
}
