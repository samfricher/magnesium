use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::{Connection, Transaction, TransactionBehavior};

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

fn is_blank(conn: &Connection) -> Result<bool, String> {
    conn.value("SELECT NOT EXISTS(SELECT 1 FROM sqlite_master)", [])
        .map_err(fail)
}

pub(crate) fn begin(conn: &mut Connection) -> Result<Transaction<'_>, String> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate);
    tx.map_err(fail)
}

pub(crate) fn open(workspace: &Workspace) -> Result<Connection, String> {
    let path = path(workspace);
    private_database(&path, workspace.control()).map_err(fail)?;
    let mut conn = connect(&path).map_err(fail)?;
    if is_blank(&conn)? {
        let tx = begin(&mut conn)?;
        if is_blank(&tx)? {
            tx.execute_batch(include_str!("schema.sql")).map_err(fail)?;
            save(&tx, &Map::default())?;
        }
        tx.commit().map_err(fail)?;
    }
    Ok(conn)
}

pub(crate) fn existing(workspace: &Workspace) -> Result<Option<Connection>, String> {
    let there = path(workspace).try_exists().map_err(fail)?;
    there.then(|| open(workspace)).transpose()
}

pub(crate) fn read(conn: &Connection) -> Result<Map, String> {
    let document = conn.value::<String>("SELECT document FROM map", []);
    let read = document
        .map_err(|error| match error {
            rusqlite::Error::SqlInputError { msg, .. } => msg,
            error => error.to_string(),
        })
        .and_then(|document| serde_json::from_str::<Map>(&document).map_err(|e| e.to_string()));
    let mut map = read.map_err(|why| format!(
        "this folder's course map cannot be read by this Magnesium, so it was left as it is ({why}). Another version wrote it, or it is damaged. To start a new map, move .magnesium/map.sqlite out of the folder and plan the course again."
    ))?;
    map.arrange();
    Ok(map)
}

pub(crate) fn save(conn: &Connection, map: &Map) -> Result<(), String> {
    let document = serde_json::to_string(map).map_err(fail)?;
    conn.execute("DELETE FROM map", []).map_err(fail)?;
    let kept = conn.execute("INSERT INTO map(document) VALUES (?1)", [document]);
    kept.map(drop).map_err(fail)
}

pub(crate) fn load(workspace: &Workspace) -> Result<Option<(Connection, Map)>, String> {
    let Some(conn) = existing(workspace)? else {
        return Ok(None);
    };
    let map = read(&conn)?;
    Ok(Some((conn, map)))
}
