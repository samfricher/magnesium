use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::{Connection, Error, ErrorCode, Transaction, TransactionBehavior};

use super::map::Map;
use crate::sql::Sql;
use crate::workspace::{Workspace, private_database};

pub(crate) fn fail(error: impl std::fmt::Display) -> String {
    format!("course map: {error}")
}

fn path(workspace: &Workspace) -> PathBuf {
    workspace.control().join("map.sqlite")
}

fn connect(path: &Path) -> rusqlite::Result<Connection> {
    let conn = Connection::open(path)?;
    conn.busy_timeout(crate::locks::at_most(Duration::from_secs(5)))?;
    crate::workspace::apply_sync_policy(&conn)?;
    conn.pragma_update(None, "foreign_keys", false)?;
    Ok(conn)
}

fn unreadable(why: impl std::fmt::Display) -> String {
    format!(
        "this folder's course map cannot be read by this Magnesium, so it was left as it is ({why}). Another version wrote it, or it is damaged. To start a new map, move map.sqlite out of the hidden .magnesium folder and plan the course again."
    )
}

fn not_opened(error: Error) -> String {
    match error {
        error if error.sqlite_error_code() == Some(ErrorCode::DatabaseBusy) => fail(error),
        Error::SqlInputError { msg, .. } => unreadable(msg),
        error => unreadable(error),
    }
}

fn never_written(conn: &Connection) -> rusqlite::Result<bool> {
    let tables = "SELECT name FROM sqlite_master WHERE type = 'table' AND name <> 'meta'";
    for table in conn.values::<String>(tables, [])? {
        if conn.value(&format!("SELECT EXISTS(SELECT 1 FROM \"{table}\")"), [])? {
            return Ok(false);
        }
    }
    Ok(true)
}

fn read(conn: &Connection) -> Result<Option<Map>, String> {
    if never_written(conn).map_err(not_opened)? {
        return Ok(None);
    }
    let document = conn.value::<String>("SELECT document FROM map", []);
    let mut map: Map = serde_json::from_str(&document.map_err(not_opened)?).map_err(unreadable)?;
    map.arrange();
    Ok(Some(map))
}

pub(crate) fn open(workspace: &Workspace) -> Result<Connection, String> {
    let path = path(workspace);
    private_database(&path, workspace.control()).map_err(fail)?;
    connect(&path).map_err(not_opened)
}

pub(crate) fn begin(conn: &mut Connection) -> Result<(Transaction<'_>, Map), String> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate);
    let tx = tx.map_err(not_opened)?;
    if let Some(map) = read(&tx)? {
        return Ok((tx, map));
    }
    let old = "SELECT type, name FROM sqlite_master
                WHERE type IN ('table', 'view') AND name NOT LIKE 'sqlite_%'";
    for (kind, name) in tx.rows::<(String, String)>(old, []).map_err(fail)? {
        let gone = tx.execute_batch(&format!("DROP {kind} \"{name}\""));
        gone.map_err(fail)?;
    }
    tx.execute_batch(include_str!("schema.sql")).map_err(fail)?;
    Ok((tx, Map::default()))
}

pub(crate) fn save(conn: &Connection, map: &Map) -> Result<(), String> {
    let document = serde_json::to_string(map).map_err(fail)?;
    conn.execute("DELETE FROM map", []).map_err(fail)?;
    let kept = conn.execute("INSERT INTO map(document) VALUES (?1)", [document]);
    kept.map(drop).map_err(fail)
}

pub(crate) fn load(workspace: &Workspace) -> Result<Option<(Connection, Map)>, String> {
    if !path(workspace).try_exists().map_err(fail)? {
        return Ok(None);
    }
    let conn = open(workspace)?;
    Ok(read(&conn)?.map(|map| (conn, map)))
}
