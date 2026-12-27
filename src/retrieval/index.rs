use std::fs::{self, File};
use std::ops::Deref;
use std::path::Path;
use std::time::{Duration, Instant};

use rusqlite::config::DbConfig;
use rusqlite::{Connection, ErrorCode, Transaction, TransactionBehavior};

use super::SourceError;
use crate::request::OperationCancellation;
use crate::sql::Sql;
use crate::workspace::{apply_sync_policy, private_database};

const CURRENT: (i64, i64) = (0x4d47_5358, 14);
const CHECKED: &str = "checked";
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
    display_path TEXT NOT NULL UNIQUE,
    source_kind TEXT NOT NULL CHECK (source_kind IN ('text', 'pdf', 'excluded')),
    file_size INTEGER NOT NULL,
    modified_unix_ns INTEGER NOT NULL,
    content_sha256 TEXT,
    exclusion_reason TEXT,
    index_status TEXT NOT NULL CHECK (
        index_status IN ('pending', 'indexed', 'failed', 'excluded', 'deleted')
    ),
    last_error TEXT
) STRICT;

CREATE TABLE source_candidates (
    candidate_no INTEGER PRIMARY KEY,
    manifest_id INTEGER NOT NULL,
    anchor_start INTEGER NOT NULL CHECK (anchor_start >= 1),
    anchor_end INTEGER NOT NULL CHECK (anchor_end >= anchor_start),
    chunk_kind TEXT NOT NULL,
    structural_path TEXT,
    defined_names_json TEXT NOT NULL,
    body TEXT NOT NULL,
    names TEXT NOT NULL,
    ranked_path TEXT NOT NULL,
    ranked_title TEXT,
    ranked_body TEXT,
    ranked_symbols TEXT NOT NULL
) STRICT;
CREATE INDEX source_candidates_by_file ON source_candidates(manifest_id, anchor_start);

CREATE VIEW source_words AS
SELECT candidate_no, display_path AS path, structural_path,
    replace(replace(replace(replace(replace(replace(replace(body,
        char(0xfb00), 'ff'), char(0xfb01), 'fi'), char(0xfb02), 'fl'), char(0xfb03), 'ffi'),
        char(0xfb04), 'ffl'), char(0xfb05), 'st'), char(0xfb06), 'st') AS body,
    names AS symbols
FROM source_candidates JOIN source_manifest USING (manifest_id);
CREATE VIEW source_words_ranked AS
SELECT candidate_no, ranked_path AS path, ranked_title AS structural_path,
    coalesce(ranked_body, source_words.body) AS body, ranked_symbols AS symbols
FROM source_candidates JOIN source_words USING (candidate_no);

CREATE VIRTUAL TABLE source_search USING fts5(
    path,
    structural_path,
    body,
    symbols,
    content = 'source_words',
    content_rowid = 'candidate_no',
    tokenize = "unicode61 tokenchars '_'"
);
CREATE VIRTUAL TABLE source_search_ranked USING fts5(
    path,
    structural_path,
    body,
    symbols,
    content = 'source_words_ranked',
    content_rowid = 'candidate_no',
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
        let boundary = path.parent().and_then(Path::parent).unwrap_or(path);
        private_database(path, boundary)
            .map_err(|error| SourceError::io("open the source index", path, error))?;
        let connection = Connection::open(path)?;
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
        let checked = path.with_file_name(CHECKED);
        let removed =
            fs::remove_file(&checked).map_err(|error| SourceError::io("remove", &checked, error));
        if let Err(error) = removed
            && !error.is_missing_file()
        {
            return Err(error);
        }
        match Self::open(path, &OperationCancellation::none()) {
            Err(SourceError::Index(error)) if is_damaged(&error) => Self::start_over(path),
            opened => opened.map(drop),
        }
    }

    pub(super) fn check_once(
        path: &Path,
        cancellation: &OperationCancellation,
    ) -> Result<(), SourceError> {
        let checked = path.with_file_name(CHECKED);
        if checked.is_file() {
            return Ok(());
        }
        let found = Self::open(path, cancellation)
            .and_then(|index| Ok(index.value::<String>("PRAGMA quick_check(1)", [])?));
        match found {
            Ok(found) if found == "ok" => {}
            Err(SourceError::Index(error)) if !is_damaged(&error) => return Err(error.into()),
            Ok(_) | Err(SourceError::Index(_)) => {
                cancellation.check()?;
                Self::start_over(path)?;
            }
            Err(error) => return Err(error),
        }
        File::create_new(&checked)
            .map(drop)
            .map_err(|error| SourceError::io("create", &checked, error))
    }

    fn start_over(path: &Path) -> Result<(), SourceError> {
        let connection = Connection::open(path)?;
        connection.busy_timeout(LOCK_WAIT)?;
        connection.set_db_config(DbConfig::SQLITE_DBCONFIG_RESET_DATABASE, true)?;
        connection.execute_batch("VACUUM")?;
        drop(connection);
        Self::open(path, &OperationCancellation::none()).map(drop)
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
        let old: Vec<(String, String)> = transaction.rows(
            "SELECT type, name FROM sqlite_schema
             WHERE type IN ('table', 'view') AND name NOT LIKE 'sqlite_%'
             ORDER BY sql LIKE 'CREATE VIRTUAL%' DESC, rowid DESC",
            [],
        )?;
        for (kind, name) in &old {
            transaction.execute_batch(&format!("DROP {kind} IF EXISTS \"{name}\""))?;
        }
        transaction.execute_batch(SCHEMA)?;
        transaction.pragma_update(None, "application_id", CURRENT.0)?;
        transaction.pragma_update(None, "user_version", CURRENT.1)?;
        transaction.commit()?;
        if !old.is_empty() {
            let _ = self.execute_batch("VACUUM");
        }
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
