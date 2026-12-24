use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rusqlite::config::DbConfig;
use rusqlite::{Connection, ErrorCode, Transaction, TransactionBehavior};

use super::SourceError;
use crate::request::OperationCancellation;
use crate::sql::Sql;
use crate::workspace::{apply_sync_policy, reject_symlink_components};

const CURRENT: (i64, i64) = (0x4d47_5349, 11);
const LOCK_WAIT: Duration = Duration::from_secs(2);
const LOCK_TICK: Duration = Duration::from_millis(10);

const SCHEMA: &str = r#"
CREATE TABLE source_index_metadata (
    singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
    generation INTEGER NOT NULL
) STRICT;
INSERT INTO source_index_metadata(singleton, generation) VALUES (1, 0);

CREATE TABLE source_manifest (
    manifest_id INTEGER PRIMARY KEY,
    path_key BLOB NOT NULL UNIQUE,
    display_path TEXT NOT NULL,
    source_kind TEXT NOT NULL CHECK (source_kind IN ('text', 'pdf', 'excluded')),
    file_size INTEGER NOT NULL,
    modified_unix_ns INTEGER NOT NULL,
    content_sha256 TEXT,
    exclusion_reason TEXT,
    index_status TEXT NOT NULL CHECK (
        index_status IN ('pending', 'indexed', 'failed', 'excluded', 'deleted')
    ),
    present INTEGER NOT NULL CHECK (present IN (0, 1)),
    last_error TEXT,
    converter_json TEXT
) STRICT;

CREATE TABLE source_candidates (
    candidate_no INTEGER PRIMARY KEY,
    candidate_id TEXT NOT NULL UNIQUE,
    manifest_id INTEGER NOT NULL,
    anchor_kind TEXT NOT NULL CHECK (anchor_kind IN ('line', 'page')),
    anchor_start INTEGER NOT NULL CHECK (anchor_start >= 1),
    anchor_end INTEGER NOT NULL CHECK (anchor_end >= anchor_start),
    chunk_kind TEXT NOT NULL,
    structural_path TEXT,
    defined_names_json TEXT NOT NULL,
    body TEXT NOT NULL
) STRICT;
CREATE INDEX source_candidates_by_file ON source_candidates(manifest_id, anchor_start);

CREATE VIRTUAL TABLE source_search USING fts5(
    path,
    structural_path,
    body,
    symbols,
    tokenize = "unicode61 tokenchars '_'"
);
CREATE VIRTUAL TABLE source_search_ranked USING fts5(
    path,
    structural_path,
    body,
    symbols,
    tokenize = "porter unicode61 tokenchars '_'"
);
"#;

pub(crate) struct Index {
    connection: Connection,
    cancellation: OperationCancellation,
}

impl Deref for Index {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        &self.connection
    }
}

impl Index {
    pub(crate) fn open(
        path: &Path,
        cancellation: &OperationCancellation,
    ) -> Result<Self, SourceError> {
        cancellation.check()?;
        reject_links(path)?;
        #[cfg(unix)]
        let created = !path
            .try_exists()
            .map_err(|error| SourceError::io("inspect the source index", path, error))?;
        let connection = Connection::open(path)?;
        #[cfg(unix)]
        if created {
            let private = std::os::unix::fs::PermissionsExt::from_mode(0o600);
            std::fs::set_permissions(path, private)
                .map_err(|error| SourceError::io("restrict the source index", path, error))?;
        }
        apply_sync_policy(&connection)?;
        connection.busy_timeout(LOCK_WAIT)?;
        let index = Self {
            connection,
            cancellation: cancellation.clone(),
        };
        if index.identity()? != CURRENT {
            index.create()?;
        }
        match index.pragma_update(None, "journal_mode", "WAL") {
            Err(error) if error.sqlite_error_code() == Some(ErrorCode::DatabaseBusy) => {}
            other => other?,
        }
        let cancelled = cancellation.clone();
        index.progress_handler(1000, Some(move || cancelled.is_cancelled()))?;
        Ok(index)
    }

    pub(crate) fn initialize(path: &Path) -> Result<(), SourceError> {
        let none = OperationCancellation::none();
        let checked = Self::open(path, &none).and_then(|index| {
            let found: String = index.value("PRAGMA quick_check(1)", [])?;
            Ok(found == "ok")
        });
        match checked {
            Ok(true) => return Ok(()),
            Err(SourceError::Index(error)) if !is_damaged(&error) => return Err(error.into()),
            Ok(false) | Err(SourceError::Index(_)) => {}
            Err(error) => return Err(error),
        }
        let connection = Connection::open(path)?;
        connection.busy_timeout(LOCK_WAIT)?;
        connection.set_db_config(DbConfig::SQLITE_DBCONFIG_RESET_DATABASE, true)?;
        connection.execute_batch("VACUUM")?;
        drop(connection);
        Self::open(path, &none).map(drop)
    }

    fn identity(&self) -> rusqlite::Result<(i64, i64)> {
        Ok((
            self.value("PRAGMA application_id", [])?,
            self.value("PRAGMA user_version", [])?,
        ))
    }

    fn create(&self) -> Result<(), SourceError> {
        let transaction = self.write()?;
        let found = self.identity()?;
        if found == CURRENT {
            return Ok(());
        }
        if found.0 == CURRENT.0 && found.1 > CURRENT.1 {
            return Err(SourceError::Invalid(
                "a newer Magnesium made this folder's source index; restart this session to use it"
                    .to_owned(),
            ));
        }
        let tables: Vec<String> = transaction.values(
            "SELECT name FROM sqlite_schema WHERE type = 'table' AND name NOT LIKE 'sqlite_%'
             ORDER BY sql LIKE 'CREATE VIRTUAL%' DESC, rowid DESC",
            [],
        )?;
        for table in tables {
            transaction.execute_batch(&format!("DROP TABLE IF EXISTS \"{table}\""))?;
        }
        transaction.execute_batch(SCHEMA)?;
        transaction.pragma_update(None, "application_id", CURRENT.0)?;
        transaction.pragma_update(None, "user_version", CURRENT.1)?;
        transaction.commit()?;
        Ok(())
    }

    pub(super) fn write(&self) -> Result<Transaction<'_>, SourceError> {
        let deadline = Instant::now() + LOCK_WAIT;
        self.busy_timeout(LOCK_TICK)?;
        let transaction = loop {
            self.cancellation.check()?;
            match Transaction::new_unchecked(&self.connection, TransactionBehavior::Immediate) {
                Err(error)
                    if error.sqlite_error_code() == Some(ErrorCode::DatabaseBusy)
                        && Instant::now() < deadline => {}
                other => break other?,
            }
        };
        self.busy_timeout(LOCK_WAIT)?;
        Ok(transaction)
    }

    pub(super) fn generation(&self) -> rusqlite::Result<i64> {
        self.value("SELECT generation FROM source_index_metadata", [])
    }
}

pub(super) fn is_damaged(error: &rusqlite::Error) -> bool {
    matches!(
        error.sqlite_error_code(),
        Some(ErrorCode::NotADatabase | ErrorCode::DatabaseCorrupt)
    )
}

fn reject_links(path: &Path) -> Result<(), SourceError> {
    let boundary = path.parent().and_then(Path::parent).unwrap_or(path);
    for suffix in ["", "-wal", "-shm", "-journal"] {
        let mut file = path.as_os_str().to_os_string();
        file.push(suffix);
        let file = PathBuf::from(file);
        reject_symlink_components(&file, boundary)
            .map_err(|error| SourceError::io("open the source index", &file, error))?;
    }
    Ok(())
}
