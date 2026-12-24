use rusqlite::types::FromSql;
use rusqlite::{Connection, Error, OptionalExtension, Params, Result, Row};

pub(crate) trait Columns: for<'r> TryFrom<&'r Row<'r>, Error = Error> {}

impl<T> Columns for T where T: for<'r> TryFrom<&'r Row<'r>, Error = Error> {}

pub(crate) trait Sql {
    fn rows<T: Columns>(&self, sql: &str, params: impl Params) -> Result<Vec<T>>;
    fn row<T: Columns>(&self, sql: &str, params: impl Params) -> Result<Option<T>>;
    fn values<T: FromSql>(&self, sql: &str, params: impl Params) -> Result<Vec<T>>;
    fn value<T: FromSql>(&self, sql: &str, params: impl Params) -> Result<T>;
    fn each<T>(
        &self,
        sql: &str,
        params: impl Params,
        read: impl FnMut(&Row<'_>) -> Result<T>,
    ) -> Result<Vec<T>>;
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

    fn each<T>(
        &self,
        sql: &str,
        params: impl Params,
        read: impl FnMut(&Row<'_>) -> Result<T>,
    ) -> Result<Vec<T>> {
        self.prepare_cached(sql)?.query_map(params, read)?.collect()
    }
}
