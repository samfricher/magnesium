use std::fs::File;
#[cfg(not(unix))]
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{
    Arc,
    atomic::{AtomicU8, Ordering},
};
use std::time::{Duration, Instant};

use rusqlite::{Connection, OpenFlags, Transaction, TransactionBehavior};

use super::{ManifestError, io_error, reject_managed_symlink, sqlite};
use crate::retrieval::coordinator::OperationCancellation;

pub(crate) const INDEX_APPLICATION_ID: i64 = 0x4d47_5349;
pub(crate) const INDEX_SCHEMA_VERSION: i64 = 10;
pub(crate) const INDEX_INITIALIZATION_BUDGET: Duration = Duration::from_secs(2);
pub(crate) const INDEX_DIAGNOSTIC_BUDGET: Duration = Duration::from_secs(5);

const RANKED_TABLE_UPGRADE_BUDGET: Duration = Duration::from_secs(60);

const READER_VERSION_UPGRADE: &str = "
ALTER TABLE source_manifest ADD COLUMN reader_version INTEGER
    CHECK (reader_version IS NULL OR reader_version >= 1);
ALTER TABLE source_manifest ADD COLUMN reader_content_sha256 TEXT;
";

pub(crate) const INDEX_SCHEMA: &str = r#"
CREATE TABLE source_index_metadata (
    singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
    generation INTEGER NOT NULL CHECK (generation >= 0)
) STRICT;
INSERT INTO source_index_metadata(singleton, generation) VALUES (1, 0);

CREATE TABLE source_manifest (
    manifest_id INTEGER PRIMARY KEY,
    source_revision INTEGER NOT NULL DEFAULT 1 CHECK (source_revision >= 1),
    path_key BLOB NOT NULL UNIQUE,
    display_path TEXT NOT NULL,
    source_kind TEXT NOT NULL CHECK (source_kind IN ('text', 'pdf', 'excluded')),
    file_size INTEGER CHECK (file_size IS NULL OR file_size >= 0),
    modified_unix_ns INTEGER CHECK (modified_unix_ns IS NULL OR modified_unix_ns >= 0),
    content_sha256 TEXT CHECK (content_sha256 IS NULL OR length(content_sha256) = 64),
    sensitivity_class TEXT,
    exclusion_reason TEXT,
    index_status TEXT NOT NULL CHECK (
        index_status IN ('pending', 'indexed', 'stale', 'failed', 'excluded', 'deleted')
    ),
    present INTEGER NOT NULL CHECK (present IN (0, 1)),
    observed_generation INTEGER NOT NULL CHECK (observed_generation >= 1),
    last_error TEXT,
    -- Optional-converter provenance (#208): NULL means the native fast
    -- path produced the current generation. A worker-assisted generation
    -- records its method/version plus truthful coverage, so the source
    -- response never misattributes derived text to the native worker.
    extraction_method TEXT,
    extraction_method_version TEXT,
    extraction_coverage TEXT,
    extraction_missing_json TEXT,
    extraction_warnings_json TEXT,
    reader_version INTEGER CHECK (reader_version IS NULL OR reader_version >= 1),
    reader_content_sha256 TEXT
) STRICT;

-- This is the sole owner of source revisions. Material state changes invalidate
-- prepared extraction outcomes; identical assignments do not. Scan heartbeats
-- (observed_generation) and verified-content metadata refreshes (file_size and
-- modified_unix_ns) are deliberately excluded. Add future material fields here
-- and to the independent mutation tests. The inner revision-only update cannot
-- recurse, even with recursive_triggers enabled. It never changes projections.
CREATE TRIGGER source_manifest_revision
AFTER UPDATE OF
    path_key, display_path, source_kind, content_sha256, index_status,
    present, sensitivity_class, exclusion_reason, last_error,
    extraction_method, extraction_method_version, extraction_coverage,
    extraction_missing_json, extraction_warnings_json
ON source_manifest
WHEN
       NEW.path_key IS NOT OLD.path_key
    OR NEW.display_path IS NOT OLD.display_path
    OR NEW.source_kind IS NOT OLD.source_kind
    OR NEW.content_sha256 IS NOT OLD.content_sha256
    OR NEW.index_status IS NOT OLD.index_status
    OR NEW.present IS NOT OLD.present
    OR NEW.sensitivity_class IS NOT OLD.sensitivity_class
    OR NEW.exclusion_reason IS NOT OLD.exclusion_reason
    OR NEW.last_error IS NOT OLD.last_error
    OR NEW.extraction_method IS NOT OLD.extraction_method
    OR NEW.extraction_method_version IS NOT OLD.extraction_method_version
    OR NEW.extraction_coverage IS NOT OLD.extraction_coverage
    OR NEW.extraction_missing_json IS NOT OLD.extraction_missing_json
    OR NEW.extraction_warnings_json IS NOT OLD.extraction_warnings_json
BEGIN
    UPDATE source_manifest
    SET source_revision = OLD.source_revision + 1
    WHERE manifest_id = NEW.manifest_id;
END;

CREATE TABLE source_candidates (
    candidate_no INTEGER PRIMARY KEY,
    candidate_id TEXT NOT NULL UNIQUE CHECK (length(candidate_id) = 64),
    manifest_id INTEGER NOT NULL REFERENCES source_manifest(manifest_id) ON DELETE CASCADE,
    content_sha256 TEXT NOT NULL CHECK (length(content_sha256) = 64),
    anchor_kind TEXT NOT NULL CHECK (anchor_kind IN ('line', 'page')),
    anchor_start INTEGER NOT NULL CHECK (anchor_start >= 1),
    anchor_end INTEGER NOT NULL CHECK (anchor_end >= anchor_start),
    body TEXT,
    status TEXT NOT NULL CHECK (status IN ('current', 'stale')),
    chunk_kind TEXT NOT NULL DEFAULT 'fallback'
        CHECK (chunk_kind IN ('fallback', 'heading', 'page', 'module', 'symbol')),
    structural_path TEXT,
    language TEXT CHECK (
        language IS NULL OR language IN ('python', 'javascript', 'typescript', 'tsx')
    ),
    definitions_json TEXT NOT NULL DEFAULT '[]'
        CHECK (json_valid(definitions_json) AND json_type(definitions_json) = 'array'),
    imports_json TEXT NOT NULL DEFAULT '[]'
        CHECK (json_valid(imports_json) AND json_type(imports_json) = 'array'),
    references_json TEXT NOT NULL DEFAULT '[]'
        CHECK (json_valid(references_json) AND json_type(references_json) = 'array')
) STRICT;
CREATE INDEX source_candidates_current_by_manifest
    ON source_candidates(manifest_id, content_sha256, status, anchor_start, candidate_id);

CREATE TABLE source_reconciliation_state (
    singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
    scan_generation INTEGER NOT NULL CHECK (scan_generation >= 1),
    cursor_json TEXT NOT NULL
) STRICT;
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

const RANKED_TABLE_UPGRADE: &str = r#"
DROP TABLE IF EXISTS source_search_ranked;
CREATE VIRTUAL TABLE source_search_ranked USING fts5(
    path,
    structural_path,
    body,
    symbols,
    tokenize = "porter unicode61 tokenchars '_'"
);
"#;

pub(crate) fn open_index(path: &Path) -> Result<Connection, ManifestError> {
    open_index_with_budget(
        path,
        INDEX_INITIALIZATION_BUDGET,
        &OperationCancellation::none(),
    )
}

pub(crate) fn open_index_with_budget(
    path: &Path,
    duration: Duration,
    cancellation: &OperationCancellation,
) -> Result<Connection, ManifestError> {
    let budget = IndexBudget::new(duration, cancellation, "open");
    let connection = connect(path, OpenFlags::SQLITE_OPEN_READ_ONLY, &budget, false)?;
    let result = validate_identity(&connection, path);
    budget.finish(&connection, path, result)?;
    Ok(connection)
}

fn ranks_by_word_stem(connection: &Connection, path: &Path) -> Result<bool, ManifestError> {
    connection
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema
             WHERE name = 'source_search_ranked' AND sql LIKE '%porter%')",
            [],
            |row| row.get(0),
        )
        .map_err(|source| sqlite(path, "inspect the source-index ranking table", source))
}

fn upgrade_ranked_table(
    path: &Path,
    to_check: Duration,
    cancellation: &OperationCancellation,
) -> Result<(), ManifestError> {
    let budget = IndexBudget::new(to_check, cancellation, "ranking check");
    let checked = connect(path, OpenFlags::SQLITE_OPEN_READ_ONLY, &budget, true)?;
    let due = identity(&checked, path)
        .map(|found| found == (INDEX_APPLICATION_ID, INDEX_SCHEMA_VERSION))
        .and_then(|ours| Ok(ours && !ranks_by_word_stem(&checked, path)?));
    if !budget.finish(&checked, path, due)? {
        return Ok(());
    }
    drop(checked);
    let budget = IndexBudget::new(RANKED_TABLE_UPGRADE_BUDGET, cancellation, "ranking upgrade");
    let connection = connect(path, OpenFlags::SQLITE_OPEN_READ_WRITE, &budget, false)?;
    let result = (|| {
        let transaction = begin_write(
            &connection,
            path,
            "start source-index ranking upgrade",
            budget.deadline,
            &budget.cancellation,
        )?;
        if ranks_by_word_stem(&transaction, path)? {
            return Ok(());
        }
        transaction
            .execute_batch(RANKED_TABLE_UPGRADE)
            .map_err(|source| sqlite(path, "replace the source-index ranking table", source))?;
        super::ranking::fill_ranked_table(&transaction, path)?;
        transaction
            .commit()
            .map_err(|source| sqlite(path, "commit source-index ranking upgrade", source))
    })();
    budget.finish(&connection, path, result)
}

pub(crate) fn open_index_for_write(path: &Path) -> Result<Connection, ManifestError> {
    upgrade_ranked_table(
        path,
        INDEX_INITIALIZATION_BUDGET,
        &OperationCancellation::none(),
    )?;
    let budget = IndexBudget::new(
        INDEX_INITIALIZATION_BUDGET,
        &OperationCancellation::none(),
        "open",
    );
    let checked = connect(path, OpenFlags::SQLITE_OPEN_READ_ONLY, &budget, false)?;
    budget.finish(&checked, path, validate_identity(&checked, path))?;
    let connection = connect(path, OpenFlags::SQLITE_OPEN_READ_WRITE, &budget, false)?;
    let result = validate_identity(&connection, path).and_then(|()| {
        if has_reader_version(&connection, path)? {
            return Ok(());
        }
        let transaction = begin_write(
            &connection,
            path,
            "start source-index reader-version upgrade",
            budget.deadline,
            &budget.cancellation,
        )?;
        add_reader_version(&transaction, path)?;
        transaction
            .commit()
            .map_err(|source| sqlite(path, "commit source-index reader-version upgrade", source))
    });
    budget.finish(&connection, path, result)?;
    Ok(connection)
}

fn has_reader_version(connection: &Connection, path: &Path) -> Result<bool, ManifestError> {
    connection
        .query_row(
            "SELECT count(*) FROM pragma_table_info('source_manifest')
             WHERE name IN ('reader_version', 'reader_content_sha256')",
            [],
            |row| row.get::<_, i64>(0),
        )
        .map(|columns| columns == 2)
        .map_err(|source| sqlite(path, "inspect source-index reader version", source))
}

fn add_reader_version(connection: &Connection, path: &Path) -> Result<(), ManifestError> {
    if has_reader_version(connection, path)? {
        return Ok(());
    }
    connection
        .execute_batch(READER_VERSION_UPGRADE)
        .map_err(|source| sqlite(path, "add source-index reader version", source))
}

pub(crate) fn initialize_index(
    path: &Path,
    duration: Duration,
    cancellation: &OperationCancellation,
) -> Result<Connection, ManifestError> {
    cancellation.check()?;
    validate_path(path)?;
    let exists = path
        .try_exists()
        .map_err(|source| io_error("inspect source index", path, source))?;
    if exists {
        upgrade_ranked_table(path, duration, cancellation)?;
    }
    let budget = IndexBudget::new(duration, cancellation, "initialization");
    budget.check(path)?;
    if exists {
        let checked = connect(path, OpenFlags::SQLITE_OPEN_READ_ONLY, &budget, true)?;
        let snapshot = checked
            .unchecked_transaction()
            .map_err(|source| sqlite(path, "begin source-index ownership snapshot", source))?;
        let result = validate_initializable(&snapshot, path);
        drop(snapshot);
        budget.finish(&checked, path, result)?;
    }
    let connection = connect(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE,
        &budget,
        true,
    )?;
    let result = (|| {
        let transaction = begin_write(
            &connection,
            path,
            "start source-index initialization",
            budget.deadline,
            &budget.cancellation,
        )?;
        let fresh = validate_initializable(&transaction, path)?;
        if fresh {
            budget.check(path)?;
            transaction
                .execute_batch(INDEX_SCHEMA)
                .map_err(|source| sqlite(path, "initialize source-index schema", source))?;
            transaction
                .pragma_update(None, "application_id", INDEX_APPLICATION_ID)
                .map_err(|source| sqlite(path, "set source-index application ID", source))?;
            transaction
                .pragma_update(None, "user_version", INDEX_SCHEMA_VERSION)
                .map_err(|source| sqlite(path, "set source-index schema version", source))?;
        } else {
            add_reader_version(&transaction, path)?;
        }
        budget.check(path)?;
        transaction
            .commit()
            .map_err(|source| sqlite(path, "commit source-index initialization", source))?;
        if fresh {
            loop {
                budget.check(path)?;
                match connection.pragma_update(None, "journal_mode", "WAL") {
                    Ok(()) => break,
                    Err(source)
                        if matches!(
                            source.sqlite_error_code(),
                            Some(
                                rusqlite::ErrorCode::DatabaseBusy
                                    | rusqlite::ErrorCode::DatabaseLocked
                            )
                        ) =>
                    {
                        std::thread::sleep(
                            budget
                                .deadline
                                .saturating_duration_since(Instant::now())
                                .min(Duration::from_millis(2)),
                        );
                    }
                    Err(source) => return Err(sqlite(path, "enable source-index WAL", source)),
                }
            }
        }
        Ok(())
    })();
    budget.finish(&connection, path, result)?;
    Ok(connection)
}

pub(crate) fn begin_write<'c>(
    connection: &'c Connection,
    index_path: &Path,
    action: &'static str,
    deadline: Instant,
    cancellation: &OperationCancellation,
) -> Result<Transaction<'c>, ManifestError> {
    connection
        .busy_timeout(Duration::from_millis(10))
        .map_err(|error| sqlite(index_path, "configure source-index lock wait", error))?;
    let result = loop {
        if let Err(error) = cancellation.check() {
            break Err(error);
        }
        match Transaction::new_unchecked(connection, TransactionBehavior::Immediate) {
            Ok(transaction) => break Ok(transaction),
            Err(error)
                if matches!(
                    error.sqlite_error_code(),
                    Some(rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked)
                ) =>
            {
                #[cfg(test)]
                crate::request::test_checkpoint("source_index_waiting_for_lock");
                if let Err(cancelled) = cancellation.check() {
                    break Err(cancelled);
                }
                if Instant::now() >= deadline {
                    break Err(sqlite(index_path, action, error));
                }
            }
            Err(error) => break Err(sqlite(index_path, action, error)),
        }
    };
    connection
        .busy_timeout(INDEX_INITIALIZATION_BUDGET)
        .map_err(|error| sqlite(index_path, "restore source-index lock wait", error))?;
    result
}

pub(crate) fn validate_index_integrity(
    path: &Path,
    duration: Duration,
    cancellation: &OperationCancellation,
) -> Result<(), ManifestError> {
    let budget = IndexBudget::new(duration, cancellation, "integrity diagnostic");
    let connection = connect(path, OpenFlags::SQLITE_OPEN_READ_ONLY, &budget, false)?;
    let result = (|| {
        validate_identity(&connection, path)?;
        budget.check(path)?;
        let integrity: String = connection
            .query_row("PRAGMA quick_check(1)", [], |row| row.get(0))
            .map_err(|source| sqlite(path, "validate source index", source))?;
        if integrity != "ok" {
            return Err(incompatible(
                path,
                &format!("failed integrity validation: {integrity}"),
            ));
        }
        Ok(())
    })();
    budget.finish(&connection, path, result)
}

fn validate_path(path: &Path) -> Result<(), ManifestError> {
    if path
        .file_name()
        .is_none_or(|name| name != "source-search.sqlite")
        || path
            .parent()
            .and_then(Path::file_name)
            .is_none_or(|name| name != "index")
        || path
            .parent()
            .and_then(Path::parent)
            .and_then(Path::file_name)
            .is_none_or(|name| name != crate::workspace::CONTROL_DIR)
    {
        return Err(ManifestError::Invalid(format!(
            "source index {} must be the workspace {}/index/source-search.sqlite",
            path.display(),
            crate::workspace::CONTROL_DIR
        )));
    }
    reject_managed_symlink(path)?;
    for suffix in ["-wal", "-shm", "-journal"] {
        reject_managed_symlink(&sidecar_path(path, suffix))?;
    }
    Ok(())
}

fn sidecar_path(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(suffix);
    PathBuf::from(name)
}

fn validate_header_ownership(
    path: &Path,
    allow_empty: bool,
    budget: &IndexBudget,
) -> Result<(), ManifestError> {
    loop {
        budget.cancellation.check()?;
        let header = match read_header(path) {
            Ok(header) => header,
            Err(error) if allow_empty && error.kind() == std::io::ErrorKind::NotFound => {
                if has_sidecars(path)? {
                    return Err(incompatible(
                        path,
                        "is missing but has preexisting SQLite sidecars",
                    ));
                }
                return Ok(());
            }
            Err(source) => return Err(io_error("inspect source-index header", path, source)),
        };
        let bytes = header.len();
        if bytes != 0 {
            if bytes != 72 {
                return Err(incompatible(path, "has an incomplete SQLite header"));
            }
            if &header[..16] != b"SQLite format 3\0" {
                return Err(incompatible(path, "is not a SQLite source cache"));
            }
            let application = i64::from(u32::from_be_bytes(header[68..72].try_into().unwrap()));
            let version = i64::from(u32::from_be_bytes(header[60..64].try_into().unwrap()));
            if (application, version) == (INDEX_APPLICATION_ID, INDEX_SCHEMA_VERSION) {
                return Ok(());
            }
            if !allow_empty || (application, version) != (0, 0) {
                return Err(wrong_identity(path, (application, version)));
            }
        } else if !allow_empty {
            return Err(wrong_identity(path, (0, 0)));
        }
        if !has_sidecars(path)? {
            return Ok(());
        }
        let remaining = budget.deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(incompatible(
                path,
                "has no committed Magnesium identity and has preexisting SQLite sidecars; initialization ownership wait budget exhausted",
            ));
        }
        std::thread::sleep(remaining.min(Duration::from_millis(2)));
    }
}

#[cfg(not(unix))]
fn read_header(path: &Path) -> std::io::Result<Vec<u8>> {
    let mut file = File::open(path)?;
    let mut header = Vec::with_capacity(72);
    file.by_ref().take(72).read_to_end(&mut header)?;
    Ok(header)
}

#[cfg(unix)]
fn read_header(path: &Path) -> std::io::Result<Vec<u8>> {
    use std::collections::HashMap;
    use std::os::unix::fs::{FileExt, MetadataExt};
    use std::sync::{Mutex, OnceLock};

    type Handles = Mutex<HashMap<(u64, u64), Arc<File>>>;
    static HANDLES: OnceLock<Handles> = OnceLock::new();
    let handles = HANDLES.get_or_init(Mutex::default);
    let key = |metadata: std::fs::Metadata| (metadata.dev(), metadata.ino());
    let file = {
        let mut handles = handles
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        match handles.get(&key(std::fs::metadata(path)?)) {
            Some(file) => Arc::clone(file),
            None => {
                let opened = File::open(path)?;
                match handles.entry(key(opened.metadata()?)) {
                    std::collections::hash_map::Entry::Vacant(entry) => {
                        Arc::clone(entry.insert(Arc::new(opened)))
                    }
                    std::collections::hash_map::Entry::Occupied(entry) => {
                        std::mem::forget(opened);
                        Arc::clone(entry.get())
                    }
                }
            }
        }
    };
    let mut header = vec![0; 72];
    let mut filled = 0;
    while filled < header.len() {
        match file.read_at(&mut header[filled..], filled as u64) {
            Ok(0) => break,
            Ok(read) => filled += read,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    header.truncate(filled);
    Ok(header)
}

fn has_sidecars(path: &Path) -> Result<bool, ManifestError> {
    for suffix in ["-wal", "-shm", "-journal"] {
        let sidecar = sidecar_path(path, suffix);
        if sidecar
            .try_exists()
            .map_err(|source| io_error("inspect source-index sidecar", &sidecar, source))?
        {
            return Ok(true);
        }
    }
    Ok(false)
}

fn connect(
    path: &Path,
    flags: OpenFlags,
    budget: &IndexBudget,
    allow_empty: bool,
) -> Result<Connection, ManifestError> {
    budget.check(path)?;
    validate_path(path)?;
    validate_header_ownership(path, allow_empty, budget)?;
    let connection = Connection::open_with_flags(path, flags)
        .map_err(|source| sqlite(path, "open source index", source))?;
    crate::workspace::apply_sync_policy(&connection)
        .map_err(|source| sqlite(path, "apply the source-index sync policy", source))?;
    #[cfg(test)]
    sql_trace::attach(&connection);
    connection
        .busy_timeout(budget.deadline.saturating_duration_since(Instant::now()))
        .map_err(|source| sqlite(path, "configure source index timeout", source))?;
    let cancellation = budget.cancellation.clone();
    let deadline = budget.deadline;
    let reason = Arc::clone(&budget.reason);
    connection
        .progress_handler(
            1000,
            Some(move || {
                let cause = if cancellation.is_cancelled() {
                    1
                } else if Instant::now() >= deadline {
                    2
                } else {
                    0
                };
                if cause != 0 {
                    reason.store(cause, Ordering::Relaxed);
                }
                cause != 0
            }),
        )
        .map_err(|source| sqlite(path, "install source-index budget handler", source))?;
    connection
        .pragma_update(None, "foreign_keys", "ON")
        .map_err(|source| sqlite(path, "enable source-index foreign keys", source))?;
    Ok(connection)
}

fn identity(connection: &Connection, path: &Path) -> Result<(i64, i64), ManifestError> {
    let application_id = connection
        .pragma_query_value(None, "application_id", |row| row.get(0))
        .map_err(|source| sqlite(path, "read source-index application ID", source))?;
    let schema_version = connection
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .map_err(|source| sqlite(path, "read source-index schema version", source))?;
    Ok((application_id, schema_version))
}

fn validate_identity(connection: &Connection, path: &Path) -> Result<(), ManifestError> {
    let found = identity(connection, path)?;
    if found != (INDEX_APPLICATION_ID, INDEX_SCHEMA_VERSION) {
        return Err(wrong_identity(path, found));
    }
    Ok(())
}

fn validate_initializable(connection: &Connection, path: &Path) -> Result<bool, ManifestError> {
    let found = identity(connection, path)?;
    if found == (INDEX_APPLICATION_ID, INDEX_SCHEMA_VERSION) {
        return Ok(false);
    }
    if found == (0, 0) {
        let objects: i64 = connection
            .query_row(
                "SELECT count(*) FROM sqlite_schema WHERE name NOT LIKE 'sqlite_%'",
                [],
                |row| row.get(0),
            )
            .map_err(|source| sqlite(path, "inspect empty source-index schema", source))?;
        if objects == 0 {
            return Ok(true);
        }
    }
    Err(wrong_identity(path, found))
}

fn wrong_identity(path: &Path, (application_id, schema_version): (i64, i64)) -> ManifestError {
    incompatible(
        path,
        &format!(
            "has application ID {application_id} and schema version {schema_version}; expected {INDEX_APPLICATION_ID} and {INDEX_SCHEMA_VERSION}"
        ),
    )
}

fn incompatible(path: &Path, detail: &str) -> ManifestError {
    ManifestError::Invalid(format!(
        "source index {} {detail}. The file was not rebuilt. To rebuild the derived source cache, stop Magnesium processes, preserve and move this file and any matching -wal/-shm/-journal sidecars out of {control}/index together, then run magnesium init and retry the source query. Do not move or delete {control}/record.sqlite; preserve foreign databases for their owner.",
        path.display(),
        control = crate::workspace::CONTROL_DIR
    ))
}

struct IndexBudget {
    deadline: Instant,
    cancellation: OperationCancellation,
    reason: Arc<AtomicU8>,
    operation: &'static str,
}

impl IndexBudget {
    fn new(
        duration: Duration,
        cancellation: &OperationCancellation,
        operation: &'static str,
    ) -> Self {
        Self {
            deadline: Instant::now() + duration,
            cancellation: cancellation.clone(),
            reason: Arc::new(AtomicU8::new(0)),
            operation,
        }
    }

    fn check(&self, path: &Path) -> Result<(), ManifestError> {
        self.cancellation.check()?;
        if Instant::now() >= self.deadline {
            return Err(ManifestError::Invalid(format!(
                "source index {} {} budget exhausted; the operation is incomplete, retry with a larger explicit budget",
                path.display(),
                self.operation
            )));
        }
        Ok(())
    }

    fn finish<T>(
        &self,
        connection: &Connection,
        path: &Path,
        result: Result<T, ManifestError>,
    ) -> Result<T, ManifestError> {
        connection
            .progress_handler(0, None::<fn() -> bool>)
            .map_err(|source| sqlite(path, "remove source-index budget handler", source))?;
        if self.reason.load(Ordering::Relaxed) == 1 {
            return Err(ManifestError::Cancelled);
        }
        self.check(path)?;
        result
    }
}

#[cfg(test)]
pub(crate) mod sql_trace {
    use rusqlite::Connection;
    use std::cell::RefCell;

    type StatementHook = Box<dyn FnMut(&str)>;

    thread_local! {
        static STATEMENTS: RefCell<Option<Vec<String>>> = const { RefCell::new(None) };
        static HOOK: RefCell<Option<StatementHook>> = const { RefCell::new(None) };
    }

    pub(crate) fn attach(connection: &Connection) {
        if STATEMENTS.with(|slot| slot.borrow().is_some()) {
            connection.trace_v2(
                rusqlite::trace::TraceEventCodes::SQLITE_TRACE_STMT
                    | rusqlite::trace::TraceEventCodes::SQLITE_TRACE_ROW,
                Some(|event| {
                    if let rusqlite::trace::TraceEvent::Row(statement) = &event
                        && statement.sql().starts_with("SELECT rowid, -bm25(")
                    {
                        HOOK.with(|slot| {
                            if let Some(hook) = slot.borrow_mut().as_mut() {
                                hook("ranked row");
                            }
                        });
                    }
                    if let rusqlite::trace::TraceEvent::Stmt(_, sql) = event {
                        HOOK.with(|slot| {
                            if let Some(hook) = slot.borrow_mut().as_mut() {
                                hook(sql);
                            }
                        });
                        STATEMENTS.with(|slot| {
                            if let Some(statements) = slot.borrow_mut().as_mut() {
                                statements.push(sql.to_owned());
                            }
                        });
                    }
                }),
            );
        }
    }

    pub(crate) fn record<T>(operation: impl FnOnce() -> T) -> (T, Vec<String>) {
        STATEMENTS.with(|slot| assert!(slot.replace(Some(Vec::new())).is_none()));
        let result = operation();
        HOOK.with(|slot| slot.take());
        let statements = STATEMENTS.with(|slot| slot.take().unwrap());
        (result, statements)
    }
    pub(crate) fn record_with_hook<T>(
        hook: impl FnMut(&str) + 'static,
        operation: impl FnOnce() -> T,
    ) -> (T, Vec<String>) {
        HOOK.with(|slot| assert!(slot.replace(Some(Box::new(hook))).is_none()));
        record(operation)
    }
}
