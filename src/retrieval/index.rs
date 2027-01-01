use std::collections::HashMap;
use std::fs::{self, File, Metadata};
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use rusqlite::config::DbConfig;
use rusqlite::types::{FromSql, FromSqlError, FromSqlResult, ToSql, ToSqlOutput, ValueRef};
use rusqlite::{Connection, ErrorCode, TransactionBehavior, params};
use serde::{Deserialize, Serialize};

use super::Result;
use super::policy::{LeftOut, Policy, by_kind, is_pdf};
use super::read::{Reading, read};
use super::text::{lists_pages, path_words, plain_letters, searched_words};
use super::worker::wake;
use crate::sql::{Sql, rows_of};
use crate::workspace::{
    apply_sync_policy, open_private_lock, private_database, reject_symlink_components, shown_path,
};

const APPLICATION: i64 = 0x4d47_5358;
const VERSION: i64 = 101;
const LOCK_WAIT: Duration = Duration::from_secs(10);

const SCHEMA: &str = "
PRAGMA journal_mode = WAL;
CREATE TABLE files (
    id INTEGER PRIMARY KEY,
    path TEXT NOT NULL UNIQUE,
    size INTEGER NOT NULL,
    modified INTEGER NOT NULL,
    state TEXT NOT NULL
) STRICT;
CREATE TABLE passages (
    id INTEGER PRIMARY KEY,
    file INTEGER NOT NULL,
    first INTEGER NOT NULL,
    last INTEGER NOT NULL,
    title TEXT,
    body TEXT NOT NULL,
    lists_pages INTEGER NOT NULL
) STRICT;
CREATE INDEX passages_by_file ON passages(file, first);
CREATE VIRTUAL TABLE words USING fts5(
    path, title, body, content = '', contentless_delete = 1, tokenize = 'porter unicode61'
);
";

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum State {
    Waiting,
    Read { sha256: String },
    Failed(String),
    LeftOut(LeftOut),
}

impl ToSql for State {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        Ok(serde_json::to_string(self)
            .expect("a state is plain JSON")
            .into())
    }
}

impl FromSql for State {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        serde_json::from_str(value.as_str()?).map_err(|error| FromSqlError::Other(error.into()))
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) struct Stamp {
    size: i64,
    modified: i64,
}

impl Stamp {
    pub(super) fn of(metadata: &Metadata) -> Self {
        let modified = metadata.modified().unwrap_or(UNIX_EPOCH);
        let since = modified.duration_since(UNIX_EPOCH).unwrap_or_default();
        Self {
            size: metadata.len() as i64,
            modified: since.as_nanos() as i64,
        }
    }
}

rows_of! {
    struct Unread {
        path: String,
        size: i64,
        modified: i64,
    }
}

pub(crate) struct Index(Connection);

impl Deref for Index {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        &self.0
    }
}

impl Index {
    pub(crate) fn initialize(path: &Path) -> Result<()> {
        Self::with(path, |_| Ok(()))
    }

    pub(super) fn with<T>(path: &Path, work: impl Fn(&Self) -> Result<T>) -> Result<T> {
        let attempt = || Self::open(path).and_then(|index| work(&index));
        attempt().or_else(|error| {
            let code = error
                .downcast_ref::<rusqlite::Error>()
                .and_then(rusqlite::Error::sqlite_error_code);
            match code {
                Some(ErrorCode::NotADatabase | ErrorCode::DatabaseCorrupt) => {
                    match Self::start_again(path, &work)? {
                        Some(done) => Ok(done),
                        None => attempt(),
                    }
                }
                _ => Err(error),
            }
        })
    }

    fn start_again<T>(path: &Path, work: impl Fn(&Self) -> Result<T>) -> Result<Option<T>> {
        let _one_at_a_time = Self::lock(path)?;
        let index = Self::connect(path)?;
        let made = index.version().is_ok_and(|version| version == VERSION);
        if let Some(done) = made.then(|| work(&index).ok()).flatten() {
            return Ok(Some(done));
        }
        index.create()?;
        let root = path.ancestors().nth(3).unwrap_or(path);
        index.look(&Policy::read(root)?)?;
        wake(root);
        Ok(None)
    }

    fn lock(path: &Path) -> Result<File> {
        let lock = path.with_file_name("create.lock");
        reject_symlink_components(&lock, path.parent().unwrap_or(path))?;
        let lock = open_private_lock(&lock)?;
        lock.lock()?;
        Ok(lock)
    }

    pub(super) fn open(path: &Path) -> Result<Self> {
        let index = Self::connect(path)?;
        if index.version()? < VERSION {
            let _one_at_a_time = Self::lock(path)?;
            if index.version()? < VERSION {
                index.create()?;
            }
        }
        if index.version()? > VERSION {
            return Err(
                "a newer Magnesium made this folder's search index; restart this session to use it"
                    .into(),
            );
        }
        Ok(index)
    }

    fn connect(path: &Path) -> Result<Self> {
        let boundary = path.parent().and_then(Path::parent).unwrap_or(path);
        private_database(path, boundary)?;
        let connection = Connection::open(path)?;
        connection.busy_timeout(LOCK_WAIT)?;
        apply_sync_policy(&connection)?;
        Ok(Self(connection))
    }

    fn version(&self) -> rusqlite::Result<i64> {
        self.value("PRAGMA user_version", [])
    }

    fn create(&self) -> Result<()> {
        self.set_db_config(DbConfig::SQLITE_DBCONFIG_RESET_DATABASE, true)?;
        self.execute_batch("VACUUM")?;
        self.set_db_config(DbConfig::SQLITE_DBCONFIG_RESET_DATABASE, false)?;
        self.execute_batch(SCHEMA)?;
        self.pragma_update(None, "application_id", APPLICATION)?;
        Ok(self.pragma_update(None, "user_version", VERSION)?)
    }

    fn write(&self) -> rusqlite::Result<rusqlite::Transaction<'_>> {
        rusqlite::Transaction::new_unchecked(self, TransactionBehavior::Immediate)
    }

    pub(super) fn look(&self, policy: &Policy) -> Result<()> {
        let known: Vec<(String, i64, i64, State)> =
            self.rows("SELECT path, size, modified, state FROM files", [])?;
        let known = known
            .into_iter()
            .map(|(path, size, modified, state)| (path, (Stamp { size, modified }, state)));
        let mut known: HashMap<_, _> = known.collect();
        let mut changed = Vec::new();
        for (relative, metadata) in walk(policy)? {
            let stamp = Stamp::of(&metadata);
            let left_out = policy
                .by_name(&relative, false)
                .or_else(|| by_kind(&relative, metadata.len()));
            let holds = |state: &State| match (state, left_out) {
                (State::LeftOut(LeftOut::Unreadable), None) => {
                    File::open(policy.root.join(&relative)).is_err()
                }
                (State::LeftOut(known), None) => !known.is_by_name(),
                (State::LeftOut(known), Some(now)) => *known == now,
                (_, now) => now.is_none(),
            };
            let path = shown_path(&relative);
            let before = known.remove(&path);
            if !before.is_some_and(|(then, state)| then == stamp && holds(&state)) {
                changed.push((path, stamp, left_out.map_or(State::Waiting, State::LeftOut)));
            }
        }
        if changed.is_empty() && known.is_empty() {
            return Ok(());
        }
        let transaction = self.write()?;
        for path in known.keys().chain(changed.iter().map(|(path, ..)| path)) {
            self.forget(path)?;
        }
        for (path, stamp, state) in &changed {
            self.prepare_cached(
                "INSERT INTO files(path, size, modified, state) VALUES (?1, ?2, ?3, ?4)",
            )?
            .execute(params![path, stamp.size, stamp.modified, state])?;
        }
        Ok(transaction.commit()?)
    }

    fn forget(&self, path: &str) -> rusqlite::Result<()> {
        const ITS: &str = "(SELECT id FROM files WHERE path = ?1)";
        for sql in [
            format!(
                "DELETE FROM words WHERE rowid IN (SELECT id FROM passages WHERE file = {ITS})"
            ),
            format!("DELETE FROM passages WHERE file = {ITS}"),
            "DELETE FROM files WHERE path = ?1".to_owned(),
        ] {
            self.prepare_cached(&sql)?.execute([path])?;
        }
        Ok(())
    }

    pub(super) fn read_file(&self, policy: &Policy, unread: &Unread) -> rusqlite::Result<()> {
        if let Some(reading) = read(policy, Path::new(&unread.path)) {
            return self.keep(unread, &reading);
        }
        let transaction = self.write()?;
        let is_the_same = self.value(
            "SELECT EXISTS(SELECT 1 FROM files
             WHERE path = ?1 AND size = ?2 AND modified = ?3 AND state = ?4)",
            params![unread.path, unread.size, unread.modified, State::Waiting],
        )?;
        if is_the_same {
            self.forget(&unread.path)?;
        }
        transaction.commit()
    }

    fn keep(&self, unread: &Unread, reading: &Reading) -> rusqlite::Result<()> {
        let path = &unread.path;
        let transaction = self.write()?;
        let still_waiting: Vec<i64> = self.values(
            "UPDATE files SET size = ?4, modified = ?5, state = ?6
             WHERE path = ?1 AND size = ?2 AND modified = ?3 AND state = ?7 RETURNING id",
            params![
                path,
                unread.size,
                unread.modified,
                reading.stamp.size,
                reading.stamp.modified,
                reading.state,
                State::Waiting
            ],
        )?;
        let kept = still_waiting
            .iter()
            .flat_map(|id| reading.passages.iter().map(move |passage| (id, passage)));
        for (id, passage) in kept {
            self.prepare_cached(
                "INSERT INTO passages(file, first, last, title, body, lists_pages)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            )?
            .execute(params![
                id,
                passage.first,
                passage.last,
                passage.title,
                passage.body,
                is_pdf(Path::new(path)) && lists_pages(&passage.body)
            ])?;
            let title = passage.title.as_deref().map(plain_letters);
            self.prepare_cached(
                "INSERT INTO words(rowid, path, title, body) VALUES (?1, ?2, ?3, ?4)",
            )?
            .execute(params![
                self.last_insert_rowid(),
                path_words(path),
                title,
                searched_words(&passage.body)
            ])?;
        }
        transaction.commit()
    }
}

fn walk(policy: &Policy) -> Result<Vec<(PathBuf, Metadata)>> {
    let mut files = Vec::new();
    let mut folders = vec![PathBuf::new()];
    fs::read_dir(&policy.root)?;
    while let Some(folder) = folders.pop() {
        let children = fs::read_dir(policy.root.join(&folder));
        for child in children.into_iter().flatten().flatten() {
            let relative = folder.join(child.file_name());
            let Ok(metadata) = child.metadata() else {
                continue;
            };
            if metadata.is_dir() && policy.by_name(&relative, true).is_none() {
                folders.push(relative);
            } else if metadata.is_file() && relative.to_str().is_some() {
                files.push((relative, metadata));
            }
        }
    }
    Ok(files)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use super::{Index, State, Unread};
    use crate::retrieval::policy::Policy;
    use crate::retrieval::read::read;
    use crate::sql::Sql;
    use crate::workspace::source_index_path;

    #[test]
    fn what_was_read_is_kept_only_on_the_file_and_the_edit_it_was_read_from() {
        let root = std::env::temp_dir().join(crate::ids::new_id("index-test").unwrap());
        fs::create_dir_all(root.join(".magnesium/index")).unwrap();
        let write = |name: &str, text: &str| fs::write(root.join(name), text).unwrap();
        let policy = Policy::read(&root).unwrap();
        let index = Index::open(&source_index_path(&policy.root)).unwrap();
        let waiting = || -> Unread {
            index.look(&policy).unwrap();
            let sql = "SELECT path, size, modified FROM files WHERE state = ?1";
            index.row(sql, [State::Waiting]).unwrap().unwrap()
        };
        let bodies = || -> Vec<String> { index.values("SELECT body FROM passages", []).unwrap() };

        write("old.md", "an old otter\n");
        let old = waiting();
        let old_text = read(&policy, Path::new("old.md")).unwrap();
        fs::remove_file(root.join("old.md")).unwrap();
        write("new.md", "a new newt\n");
        let new = waiting();
        index.keep(&old, &old_text).unwrap();
        assert_eq!(bodies(), [""; 0], "another file's words");

        let new_text = read(&policy, Path::new("new.md")).unwrap();
        write("new.md", "an edited newt\n");
        let edited = waiting();
        index.keep(&new, &new_text).unwrap();
        assert_eq!(bodies(), [""; 0], "words from before the edit");

        index.read_file(&policy, &edited).unwrap();
        assert_eq!(bodies(), ["an edited newt\n"]);
        fs::remove_dir_all(root).unwrap();
    }
}
