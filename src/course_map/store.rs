use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::{Connection, OpenFlags, OptionalExtension, Transaction, TransactionBehavior};

use crate::workspace::Workspace;

pub(crate) const STORE_FILE: &str = "map.sqlite";
const STORE_VERSION: i64 = 1;

const ITEM_COLUMNS: &str = r#"(
    id TEXT PRIMARY KEY,
    file TEXT REFERENCES files(code) ON DELETE CASCADE,
    parent TEXT REFERENCES items(id) ON DELETE CASCADE,
    kind TEXT NOT NULL CHECK (kind IN ('section', 'idea', 'form', 'bridge', 'exercise', 'question', 'example', 'reading', 'foundation', 'task')),
    origin TEXT NOT NULL CHECK (origin IN ('extracted', 'read', 'outline', 'written', 'lesson')),
    title TEXT NOT NULL CHECK (length(trim(title)) > 0),
    ref TEXT,
    knowledge_type TEXT CHECK (knowledge_type IS NULL OR knowledge_type IN ('fact', 'skill', 'causal')),
    note TEXT,
    anchor_start INTEGER CHECK (anchor_start IS NULL OR anchor_start >= 1),
    anchor_end INTEGER CHECK (anchor_end IS NULL OR anchor_end >= anchor_start),
    position INTEGER NOT NULL,
    content_sha256 TEXT,
    added_ms INTEGER NOT NULL,
    marks REAL CHECK (marks IS NULL OR marks >= 0)
) STRICT;
"#;

const ITEM_INDEXES: &str = r#"
CREATE INDEX IF NOT EXISTS items_by_file ON items(file, position);
CREATE INDEX IF NOT EXISTS items_by_parent ON items(parent, position);
"#;

const ITEMS_COPIED: &str = r#"
INSERT INTO items_rebuilt(id, file, parent, kind, origin, title, ref, knowledge_type, note,
                          anchor_start, anchor_end, position, content_sha256, added_ms, marks)
SELECT id, file, parent, kind, origin, title, ref, knowledge_type, note,
       anchor_start, anchor_end, position, content_sha256, added_ms, marks FROM items;
DROP TABLE items;
ALTER TABLE items_rebuilt RENAME TO items;
"#;

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS meta(
    singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
    version INTEGER NOT NULL,
    revision INTEGER NOT NULL DEFAULT 0
) STRICT;
CREATE TABLE IF NOT EXISTS files(
    code TEXT PRIMARY KEY,
    path TEXT NOT NULL UNIQUE,
    content_sha256 TEXT,
    anchor_kind TEXT CHECK (anchor_kind IS NULL OR anchor_kind IN ('line', 'page')),
    readable INTEGER NOT NULL CHECK (readable IN (0, 1)),
    added_ms INTEGER NOT NULL
) STRICT;
CREATE TABLE IF NOT EXISTS uses(
    item TEXT NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    uses TEXT NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    origin TEXT NOT NULL CHECK (origin IN ('plan', 'task')),
    PRIMARY KEY(item, uses),
    CHECK (item <> uses)
) STRICT;
CREATE INDEX IF NOT EXISTS uses_backwards ON uses(uses);
CREATE TABLE IF NOT EXISTS confusable_with(
    a TEXT NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    b TEXT NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    PRIMARY KEY(a, b),
    CHECK (a < b)
) STRICT;
CREATE INDEX IF NOT EXISTS confusable_backwards ON confusable_with(b);
CREATE TABLE IF NOT EXISTS targets(
    slug TEXT PRIMARY KEY,
    label TEXT NOT NULL CHECK (length(trim(label)) > 0),
    at TEXT,
    hours REAL CHECK (hours IS NULL OR hours >= 0),
    length_minutes INTEGER CHECK (length_minutes IS NULL OR length_minutes >= 0),
    goal TEXT,
    aids TEXT,
    words TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(words) AND json_type(words) = 'array'),
    sessions TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(sessions) AND json_type(sessions) = 'array'),
    updated_ms INTEGER NOT NULL
) STRICT;
CREATE TABLE IF NOT EXISTS study_rules(
    rule_no INTEGER PRIMARY KEY,
    target TEXT NOT NULL REFERENCES targets(slug) ON DELETE CASCADE,
    rule TEXT NOT NULL CHECK (length(trim(rule)) > 0),
    at_ms INTEGER NOT NULL
) STRICT;
CREATE TABLE IF NOT EXISTS scope(
    target TEXT NOT NULL REFERENCES targets(slug) ON DELETE CASCADE,
    ref TEXT NOT NULL,
    state TEXT NOT NULL CHECK (state IN ('in', 'cut')),
    position INTEGER NOT NULL,
    reason TEXT,
    confirmed INTEGER NOT NULL DEFAULT 0 CHECK (confirmed IN (0, 1)),
    PRIMARY KEY(target, ref),
    CHECK (state = 'in' OR (reason IS NOT NULL AND length(trim(reason)) > 0))
) STRICT;
CREATE TABLE IF NOT EXISTS blocks(
    target TEXT NOT NULL REFERENCES targets(slug) ON DELETE CASCADE,
    n INTEGER NOT NULL CHECK (n >= 1),
    title TEXT NOT NULL CHECK (length(trim(title)) > 0),
    sections TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(sections) AND json_type(sections) = 'array'),
    tasks TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(tasks) AND json_type(tasks) = 'array'),
    minutes INTEGER CHECK (minutes IS NULL OR minutes >= 0),
    opens_with TEXT,
    note TEXT,
    done TEXT,
    spent INTEGER CHECK (spent IS NULL OR spent >= 0),
    PRIMARY KEY(target, n)
) STRICT;
CREATE TABLE IF NOT EXISTS takes(
    task TEXT PRIMARY KEY REFERENCES items(id) ON DELETE CASCADE,
    minutes INTEGER NOT NULL CHECK (minutes >= 1)
) STRICT;
CREATE TABLE IF NOT EXISTS carried(
    target TEXT NOT NULL REFERENCES targets(slug) ON DELETE CASCADE,
    idea TEXT NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    by_item TEXT NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    reserve TEXT REFERENCES items(id) ON DELETE SET NULL,
    PRIMARY KEY(target, idea),
    CHECK (idea <> by_item)
) STRICT;
CREATE TABLE IF NOT EXISTS traces(
    question TEXT NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    source TEXT NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    changed TEXT NOT NULL,
    PRIMARY KEY(question, source),
    CHECK (question <> source)
) STRICT;
CREATE TABLE IF NOT EXISTS retired(
    id TEXT PRIMARY KEY
) STRICT;
CREATE TABLE IF NOT EXISTS pages(
    path TEXT PRIMARY KEY,
    sha256 TEXT NOT NULL
) STRICT;
CREATE TABLE IF NOT EXISTS planned(
    target TEXT NOT NULL REFERENCES targets(slug) ON DELETE CASCADE,
    task TEXT NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    planned_ms INTEGER NOT NULL,
    PRIMARY KEY(target, task)
) STRICT;
CREATE TABLE IF NOT EXISTS schedules(
    target TEXT PRIMARY KEY REFERENCES targets(slug) ON DELETE CASCADE,
    written_ms INTEGER NOT NULL,
    replan_asked_ms INTEGER
) STRICT;
CREATE TABLE IF NOT EXISTS rolled(
    target TEXT NOT NULL REFERENCES targets(slug) ON DELETE CASCADE,
    task TEXT NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    from_block TEXT NOT NULL,
    closed TEXT NOT NULL,
    at_ms INTEGER NOT NULL,
    PRIMARY KEY(target, task)
) STRICT;
CREATE TABLE IF NOT EXISTS left_out(
    target TEXT NOT NULL REFERENCES targets(slug) ON DELETE CASCADE,
    item TEXT NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    what TEXT NOT NULL CHECK (what IN ('task', 'form', 'section')),
    from_block TEXT NOT NULL,
    at_ms INTEGER NOT NULL,
    PRIMARY KEY(target, item)
) STRICT;
CREATE TABLE IF NOT EXISTS earlier_placements(
    placement_no INTEGER PRIMARY KEY,
    answer TEXT NOT NULL CHECK (length(trim(answer)) > 0),
    item TEXT,
    made_by TEXT NOT NULL CHECK (made_by IN ('model')),
    at_ms INTEGER NOT NULL
) STRICT;
CREATE INDEX IF NOT EXISTS earlier_placements_by_answer ON earlier_placements(answer, placement_no);
CREATE TRIGGER IF NOT EXISTS earlier_placements_kept BEFORE DELETE ON earlier_placements
BEGIN SELECT RAISE(ABORT, 'the map keeps every placement of an earlier answer'); END;
CREATE TRIGGER IF NOT EXISTS earlier_placements_written_once BEFORE UPDATE ON earlier_placements
BEGIN SELECT RAISE(ABORT, 'a placement is written once; a later one is added beside it'); END;
"#;

const SCHEDULES_UNSTAMPED: &str = r#"
SELECT EXISTS(SELECT 1 FROM blocks b
               WHERE NOT EXISTS(SELECT 1 FROM schedules s WHERE s.target = b.target))
    OR EXISTS(SELECT 1 FROM blocks b, json_each(b.tasks) t JOIN items i ON i.id = t.value
               WHERE NOT EXISTS(SELECT 1 FROM planned p WHERE p.target = b.target AND p.task = i.id))
"#;

const SCHEDULES_FROM_BEFORE: &str = r#"
INSERT OR IGNORE INTO planned(target, task, planned_ms)
SELECT b.target, i.id, i.added_ms
  FROM blocks b, json_each(b.tasks) t JOIN items i ON i.id = t.value;
INSERT OR IGNORE INTO schedules(target, written_ms)
SELECT DISTINCT target, CAST(strftime('%s', 'now') AS INTEGER) * 1000 FROM blocks;
"#;

pub(crate) struct MapStore {
    pub(crate) conn: Connection,
}

fn error(error: impl std::fmt::Display) -> String {
    format!("course map: {error}")
}

pub(crate) fn store_path(workspace: &Workspace) -> PathBuf {
    workspace.control().join(STORE_FILE)
}

fn refuse_links(path: &Path) -> Result<(), String> {
    for suffix in ["", "-wal", "-shm", "-journal"] {
        let candidate = PathBuf::from(format!("{}{suffix}", path.display()));
        if std::fs::symlink_metadata(&candidate).is_ok_and(|m| m.file_type().is_symlink()) {
            return Err(error("a symlinked course map store is not allowed"));
        }
    }
    Ok(())
}

fn create_private(path: &Path) -> Result<(), String> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    match options.open(path) {
        Ok(_) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(e) => Err(error(e)),
    }
}

fn admits_forms(conn: &Connection) -> Result<bool, String> {
    conn.query_row(
        "SELECT instr(sql, '''bridge''') > 0 FROM sqlite_master WHERE type = 'table' AND name = 'items'",
        [],
        |r| r.get(0),
    )
    .map_err(error)
}

fn admit_forms(conn: &Connection) -> Result<(), String> {
    conn.execute_batch("PRAGMA foreign_keys=OFF;")
        .map_err(error)?;
    let rebuilt = (|| {
        let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate).map_err(error)?;
        if admits_forms(&tx)? {
            return Ok(());
        }
        tx.execute_batch(&format!("CREATE TABLE items_rebuilt{ITEM_COLUMNS}"))
            .map_err(error)?;
        tx.execute_batch(ITEMS_COPIED).map_err(error)?;
        tx.execute_batch(ITEM_INDEXES).map_err(error)?;
        super::headings::become_items(&tx, None, None)?;
        tx.commit().map_err(error)
    })();
    conn.execute_batch("PRAGMA foreign_keys=ON;")
        .map_err(error)?;
    rebuilt
}

impl MapStore {
    pub(crate) fn open(workspace: &Workspace) -> Result<Self, String> {
        let path = store_path(workspace);
        crate::workspace::reject_symlink_components(&path, workspace.control()).map_err(error)?;
        refuse_links(&path)?;
        create_private(&path)?;
        let conn =
            Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_WRITE).map_err(error)?;
        Self::prepare(conn)
    }

    pub(crate) fn open_existing(workspace: &Workspace) -> Result<Option<Self>, String> {
        let path = store_path(workspace);
        crate::workspace::reject_symlink_components(&path, workspace.control()).map_err(error)?;
        refuse_links(&path)?;
        if !path.try_exists().map_err(error)? {
            return Ok(None);
        }
        let conn =
            Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_WRITE).map_err(error)?;
        Self::prepare(conn).map(Some)
    }

    #[cfg(test)]
    pub(crate) fn in_memory() -> Result<Self, String> {
        Self::prepare(Connection::open_in_memory().map_err(error)?)
    }

    fn prepare(conn: Connection) -> Result<Self, String> {
        conn.busy_timeout(crate::locks::at_most(Duration::from_secs(5)))
            .map_err(error)?;
        conn.execute_batch("PRAGMA foreign_keys=ON;")
            .map_err(error)?;
        crate::workspace::apply_sync_policy(&conn).map_err(error)?;
        conn.execute_batch(&format!("CREATE TABLE IF NOT EXISTS items{ITEM_COLUMNS}"))
            .map_err(error)?;
        conn.execute_batch(ITEM_INDEXES).map_err(error)?;
        conn.execute_batch(SCHEMA).map_err(error)?;
        conn.execute_batch(super::history::SCHEMA).map_err(error)?;
        for (column, definition) in [
            ("ref", "ref TEXT"),
            (
                "knowledge_type",
                "knowledge_type TEXT CHECK (knowledge_type IS NULL OR knowledge_type IN ('fact', 'skill', 'causal'))",
            ),
            ("marks", "marks REAL CHECK (marks IS NULL OR marks >= 0)"),
        ] {
            let present: bool = conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM pragma_table_info('items') WHERE name = ?1)",
                    [column],
                    |r| r.get(0),
                )
                .map_err(error)?;
            if !present {
                conn.execute_batch(&format!("ALTER TABLE items ADD COLUMN {definition};"))
                    .map_err(error)?;
            }
        }
        let forecasts: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM pragma_table_info('targets') WHERE name = 'forecast')",
                [],
                |r| r.get(0),
            )
            .map_err(error)?;
        if !forecasts {
            conn.execute_batch(
                "ALTER TABLE targets ADD COLUMN forecast TEXT CHECK (forecast IS NULL OR json_valid(forecast));",
            )
            .map_err(error)?;
        }
        conn.execute(
            "INSERT OR IGNORE INTO meta(singleton, version, revision) VALUES (1, ?1, 0)",
            [STORE_VERSION],
        )
        .map_err(error)?;
        let version: i64 = conn
            .query_row("SELECT version FROM meta", [], |r| r.get(0))
            .map_err(error)?;
        if version != STORE_VERSION {
            return Err(error(format!(
                "store version {version} is not {STORE_VERSION}"
            )));
        }
        if !admits_forms(&conn)? {
            admit_forms(&conn)?;
        }
        let unstamped: bool = conn
            .query_row(SCHEDULES_UNSTAMPED, [], |r| r.get(0))
            .map_err(error)?;
        if unstamped {
            conn.execute_batch(SCHEDULES_FROM_BEFORE).map_err(error)?;
        }
        Ok(Self { conn })
    }

    pub(crate) fn write(&mut self) -> Result<Transaction<'_>, String> {
        self.conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(error)
    }

    pub(crate) fn page_hash(&self, path: &str) -> Result<Option<String>, String> {
        self.conn
            .query_row("SELECT sha256 FROM pages WHERE path = ?1", [path], |r| {
                r.get(0)
            })
            .optional()
            .map_err(error)
    }

    pub(crate) fn remember_page(&self, path: &str, sha: &str) -> Result<(), String> {
        self.conn
            .execute(
                "INSERT INTO pages(path, sha256) VALUES (?1, ?2)
                 ON CONFLICT(path) DO UPDATE SET sha256 = excluded.sha256",
                [path, sha],
            )
            .map(|_| ())
            .map_err(error)
    }
}

pub(crate) fn bump(tx: &Transaction<'_>) -> Result<i64, String> {
    tx.execute("UPDATE meta SET revision = revision + 1", [])
        .map_err(error)?;
    tx.query_row("SELECT revision FROM meta", [], |r| r.get(0))
        .map_err(error)
}

pub(crate) fn fail(e: impl std::fmt::Display) -> String {
    error(e)
}
