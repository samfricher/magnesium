use std::ops::{Deref, DerefMut};
use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::types::{FromSql, FromSqlError, FromSqlResult, ToSqlOutput, ValueRef};
use rusqlite::{Connection, Params, ToSql, Transaction, TransactionBehavior, params_from_iter};
use serde::{Serialize, de::DeserializeOwned};

use super::map::Map;
use crate::sql::{Columns, Sql};
use crate::workspace::{Workspace, private_database};

pub(crate) fn fail(error: impl std::fmt::Display) -> String {
    format!("course map: {error}")
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Json<T>(pub(crate) T);

impl<T> Deref for Json<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T> DerefMut for Json<T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.0
    }
}

impl<T: Serialize> ToSql for Json<T> {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        serde_json::to_string(&self.0)
            .map(ToSqlOutput::from)
            .map_err(|e| rusqlite::Error::ToSqlConversionFailure(e.into()))
    }
}

impl<T: DeserializeOwned + Default> FromSql for Json<T> {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        let Some(text) = value.as_str_or_null()? else {
            return Ok(Self::default());
        };
        let read = serde_json::from_str(text).map(Self);
        read.map_err(|error| FromSqlError::Other(error.into()))
    }
}

pub(crate) trait Table: Columns {
    const NAME: &'static str;
    const COLUMNS: &'static [&'static str];

    fn values(&self) -> Vec<&dyn ToSql>;

    fn columns() -> String {
        Self::COLUMNS.join(", ").replace("r#", "")
    }

    fn load(conn: &Connection, rest: &str, params: impl Params) -> rusqlite::Result<Vec<Self>> {
        let (table, columns) = (Self::NAME, Self::columns());
        conn.rows(&format!("SELECT {columns} FROM {table} {rest}"), params)
    }

    fn save<'a>(conn: &Connection, rows: impl IntoIterator<Item = &'a Self>) -> rusqlite::Result<()>
    where
        Self: 'a,
    {
        let into = format!("{}({})", Self::NAME, Self::columns());
        let rows = rows.into_iter().map(|row| params_from_iter(row.values()));
        fill(conn, &into, rows)
    }
}

pub(crate) fn fill<P: Params>(
    conn: &Connection,
    into: &str,
    rows: impl IntoIterator<Item = P>,
) -> rusqlite::Result<()> {
    let table = into.split('(').next().unwrap_or(into);
    let places = vec!["?"; into.split(',').count()].join(", ");
    let made_new = format!("DROP TABLE IF EXISTS {table}; CREATE TABLE {into};");
    conn.execute_batch(&made_new)?;
    let mut insert = conn.prepare(&format!("INSERT INTO {into} VALUES ({places})"))?;
    for row in rows {
        insert.execute(row)?;
    }
    Ok(())
}

macro_rules! table {
    ($table:literal $name:ident {
        $($column:ident: $kind:ty),* $(,)?
    } $(with { $($held:ident: $what:ty),* $(,)? })?) => {
        #[derive(Clone, Debug, Default)]
        pub(crate) struct $name {
            $(pub(crate) $column: $kind,)*
            $($(pub(crate) $held: $what,)*)?
        }

        impl TryFrom<&rusqlite::Row<'_>> for $name {
            type Error = rusqlite::Error;

            fn try_from(row: &rusqlite::Row<'_>) -> rusqlite::Result<Self> {
                let mut at = 0..;
                let mut next = || at.next().unwrap_or_default();
                Ok(Self {
                    $($column: row.get(next())?,)*
                    $($($held: Default::default(),)*)?
                })
            }
        }

        impl $crate::course_map::store::Table for $name {
            const NAME: &'static str = $table;
            const COLUMNS: &'static [&'static str] = &[$(stringify!($column)),*];

            fn values(&self) -> Vec<&dyn rusqlite::ToSql> {
                vec![$(&self.$column),*]
            }
        }
    };
}
pub(crate) use table;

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
            tx.execute_batch(include_str!("schema.sql"))
                .and_then(|()| Map::default().save(&tx))
                .map_err(fail)?;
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
    Map::load(conn).map_err(|error| {
        let why = match error {
            rusqlite::Error::SqlInputError { msg, .. } => msg,
            error => error.to_string(),
        };
        format!(
            "this folder's course map cannot be read by this Magnesium, so it was left as it is ({why}). Another version wrote it, or it is damaged. To start a new map, move .magnesium/map.sqlite out of the folder and plan the course again."
        )
    })
}

pub(crate) fn load(workspace: &Workspace) -> Result<Option<(Connection, Map)>, String> {
    let Some(conn) = existing(workspace)? else {
        return Ok(None);
    };
    let map = read(&conn)?;
    Ok(Some((conn, map)))
}
