use rusqlite::types::FromSql;
use rusqlite::{Connection, Error, OptionalExtension, Params, Result, Row};
use serde::Serialize;

pub(crate) trait Columns: for<'r> TryFrom<&'r Row<'r>, Error = Error> {}

impl<T> Columns for T where T: for<'r> TryFrom<&'r Row<'r>, Error = Error> {}

pub(crate) trait Sql {
    fn rows<T: Columns>(&self, sql: &str, params: impl Params) -> Result<Vec<T>>;
    fn row<T: Columns>(&self, sql: &str, params: impl Params) -> Result<Option<T>>;
    fn values<T: FromSql>(&self, sql: &str, params: impl Params) -> Result<Vec<T>>;
    fn value<T: FromSql>(&self, sql: &str, params: impl Params) -> Result<T>;
}

impl Sql for Connection {
    fn rows<T: Columns>(&self, sql: &str, params: impl Params) -> Result<Vec<T>> {
        self.prepare_cached(sql)?
            .query_map(params, |row| T::try_from(row))?
            .collect()
    }

    fn row<T: Columns>(&self, sql: &str, params: impl Params) -> Result<Option<T>> {
        self.prepare_cached(sql)?
            .query_row(params, |row| T::try_from(row))
            .optional()
    }

    fn values<T: FromSql>(&self, sql: &str, params: impl Params) -> Result<Vec<T>> {
        self.prepare_cached(sql)?
            .query_map(params, |row| row.get(0))?
            .collect()
    }

    fn value<T: FromSql>(&self, sql: &str, params: impl Params) -> Result<T> {
        self.prepare_cached(sql)?
            .query_row(params, |row| row.get(0))
    }
}

macro_rules! rows_of {
    ($($(#[$with:meta])* struct $name:ident { $($column:ident: $kind:ty,)* } $(and { $($later:ident: $more:ty,)* })?)*) => {$(
        #[derive(Clone, Debug)]
        $(#[$with])*
        pub(crate) struct $name {
            $(pub(crate) $column: $kind,)*
            $($(pub(crate) $later: $more,)*)?
        }

        impl TryFrom<&rusqlite::Row<'_>> for $name {
            type Error = rusqlite::Error;

            fn try_from(row: &rusqlite::Row<'_>) -> rusqlite::Result<Self> {
                Ok(Self {
                    $($column: row.get(stringify!($column).trim_start_matches("r#"))?,)*
                    $($($later: Default::default(),)*)?
                })
            }
        }
    )*};
}

pub(crate) use rows_of;

pub(crate) fn wire(named: impl Serialize) -> String {
    let word = serde_json::to_value(named).unwrap_or_default();
    word.as_str().unwrap_or_default().to_owned()
}

macro_rules! stored_as_its_name {
    ($($kind:ty),* $(,)?) => {$(
        impl rusqlite::ToSql for $kind {
            fn to_sql(&self) -> rusqlite::Result<rusqlite::types::ToSqlOutput<'_>> {
                Ok($crate::sql::wire(self).into())
            }
        }

        impl rusqlite::types::FromSql for $kind {
            fn column_result(
                value: rusqlite::types::ValueRef<'_>,
            ) -> rusqlite::types::FromSqlResult<Self> {
                serde_json::from_value(value.as_str()?.into())
                    .map_err(|error| rusqlite::types::FromSqlError::Other(error.into()))
            }
        }
    )*};
}

pub(crate) use stored_as_its_name;
