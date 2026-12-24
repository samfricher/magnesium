use std::collections::BTreeMap;
use std::path::Path;

use rusqlite::{Connection, OpenFlags};

pub const RECORD_TABLES: &[&str] = &["threads", "messages", "turns", "answers", "answer_items"];

#[derive(Debug, Eq, PartialEq)]
pub struct DatabaseSnapshot(BTreeMap<String, Vec<String>>);

impl DatabaseSnapshot {
    pub fn capture(database: &Path, tables: &[&str]) -> rusqlite::Result<Self> {
        let conn = Connection::open_with_flags(database, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let mut kept = BTreeMap::new();
        for table in tables {
            let mut statement = conn.prepare(&format!("SELECT * FROM \"{table}\""))?;
            let width = statement.column_count();
            let mut rows: Vec<String> = statement
                .query_map([], |row| {
                    let values: rusqlite::Result<Vec<_>> =
                        (0..width).map(|at| row.get_ref(at)).collect();
                    Ok(format!("{:?}", values?))
                })?
                .collect::<Result<_, _>>()?;
            rows.sort();
            kept.insert((*table).to_owned(), rows);
        }
        Ok(Self(kept))
    }
}
