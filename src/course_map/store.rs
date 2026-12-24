use std::ops::{Deref, DerefMut};
use std::path::PathBuf;
use std::time::Duration;

use rusqlite::types::{FromSql, FromSqlResult, ToSqlOutput, ValueRef};
use rusqlite::{Connection, Params, ToSql, Transaction, TransactionBehavior, params_from_iter};
use serde::{Serialize, de::DeserializeOwned};

use crate::sql::{Columns, Sql};
use crate::workspace::{Workspace, open_private_lock, reject_symlink_components};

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
        let text = value.as_str_or_null()?.unwrap_or_default();
        Ok(Self(serde_json::from_str(text).unwrap_or_default()))
    }
}

pub(crate) trait Table: Columns {
    const NAME: &'static str;
    const COLUMNS: &'static [&'static str];

    fn values(&self) -> Vec<&dyn ToSql>;

    fn columns() -> String {
        Self::COLUMNS.join(", ").replace("r#", "")
    }

    fn load(conn: &Connection, rest: &str, params: impl Params) -> Result<Vec<Self>, String> {
        let (table, columns) = (Self::NAME, Self::columns());
        conn.rows(&format!("SELECT {columns} FROM {table} {rest}"), params)
            .map_err(fail)
    }

    fn save<'a>(
        tx: &Transaction<'_>,
        rows: impl IntoIterator<Item = &'a Self>,
    ) -> Result<(), String>
    where
        Self: 'a,
    {
        let into = format!("{}({})", Self::NAME, Self::columns());
        let rows = rows.into_iter().map(|row| params_from_iter(row.values()));
        fill(tx, &into, rows)
    }
}

pub(crate) fn fill<P: Params>(
    tx: &Transaction<'_>,
    into: &str,
    rows: impl IntoIterator<Item = P>,
) -> Result<(), String> {
    let table = into.split('(').next().unwrap_or(into);
    let places = vec!["?"; into.split(',').count()].join(", ");
    let fill = || {
        tx.execute(&format!("DELETE FROM {table}"), [])?;
        let mut insert = tx.prepare(&format!("INSERT INTO {into} VALUES ({places})"))?;
        for row in rows {
            insert.execute(row)?;
        }
        Ok::<_, rusqlite::Error>(())
    };
    fill().map_err(fail)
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

pub(crate) struct MapStore {
    pub(crate) conn: Connection,
}

impl MapStore {
    fn path(workspace: &Workspace) -> Result<PathBuf, String> {
        for file in ["", "-wal", "-shm", "-journal"] {
            let path = workspace.control().join(format!("map.sqlite{file}"));
            reject_symlink_components(&path, workspace.control()).map_err(fail)?;
        }
        Ok(workspace.control().join("map.sqlite"))
    }

    pub(crate) fn open(workspace: &Workspace) -> Result<Self, String> {
        let path = Self::path(workspace)?;
        if !path.try_exists().map_err(fail)? {
            open_private_lock(&path).map_err(fail)?;
        }
        Self::open_existing(workspace)?.ok_or_else(|| fail("the store is gone"))
    }

    pub(crate) fn open_existing(workspace: &Workspace) -> Result<Option<Self>, String> {
        let path = Self::path(workspace)?;
        if !path.try_exists().map_err(fail)? {
            return Ok(None);
        }
        let open = || {
            let conn = Connection::open(&path)?;
            conn.busy_timeout(crate::locks::at_most(Duration::from_secs(5)))?;
            crate::workspace::apply_sync_policy(&conn)?;
            conn.execute_batch(include_str!("schema.sql"))?;
            Ok::<_, rusqlite::Error>(Some(Self { conn }))
        };
        open().map_err(fail)
    }

    pub(crate) fn write(&mut self) -> Result<Transaction<'_>, String> {
        self.conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(fail)
    }
}
