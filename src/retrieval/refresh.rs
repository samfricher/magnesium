use std::collections::HashMap;
use std::fs::{self, Metadata};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError, mpsc};
use std::thread;
use std::time::{Duration, Instant, UNIX_EPOCH};

use rusqlite::{Connection, params};

use super::SourceError;
use super::facts::page_code_folder;
use super::index::Index;
use super::policy::{ExclusionReason, Policy, SourceKind, kind_to_read};
use super::read::{Reading, WAITING_SQL, Waiting, read, read_file, store_read};
use crate::request::OperationCancellation;
use crate::sql::Sql;
use crate::workspace::{shown_path, source_index_path};

const SECOND_TRY_LIMIT: Duration = Duration::from_millis(150);
const ONE_FILE_LIMIT: Duration = Duration::from_secs(5);
const MOST_READERS: usize = 5;
const LONGEST_WRITE: Duration = Duration::from_millis(100);

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) struct Stamp {
    pub(super) size: i64,
    pub(super) modified: i64,
}

impl Stamp {
    pub(super) fn of(metadata: &Metadata) -> Self {
        let modified = metadata.modified().unwrap_or(UNIX_EPOCH);
        let since = modified.duration_since(UNIX_EPOCH).unwrap_or_default();
        Self {
            size: i64::try_from(metadata.len()).unwrap_or(i64::MAX),
            modified: i64::try_from(since.as_nanos()).unwrap_or(i64::MAX),
        }
    }

    pub(super) fn at(path: &Path) -> Option<Self> {
        let metadata = fs::symlink_metadata(path).ok()?;
        metadata.is_file().then(|| Self::of(&metadata))
    }
}

struct Known {
    manifest_id: i64,
    stamp: Stamp,
    reason: Option<String>,
    seen: bool,
}

struct Found {
    path: String,
    stamp: Stamp,
    kind: Result<SourceKind, ExclusionReason>,
}

struct Look<'a> {
    policy: &'a Policy,
    known: HashMap<String, Known>,
    found: Vec<Found>,
}

impl<'a> Look<'a> {
    fn new(policy: &'a Policy, index: &Index, only: Option<&str>) -> rusqlite::Result<Self> {
        let rows = index.rows::<(String, i64, i64, i64, Option<String>)>(
            "SELECT display_path, manifest_id, file_size, modified_unix_ns, exclusion_reason
             FROM source_manifest
             WHERE index_status != 'deleted' AND (?1 IS NULL OR display_path = ?1)",
            [only],
        )?;
        let known = rows
            .into_iter()
            .map(|(path, manifest_id, size, modified, reason)| {
                let known = Known {
                    manifest_id,
                    stamp: Stamp { size, modified },
                    reason,
                    seen: false,
                };
                (path, known)
            })
            .collect();
        Ok(Self {
            policy,
            known,
            found: Vec::new(),
        })
    }

    fn walk(&mut self, cancellation: &OperationCancellation) -> Result<bool, SourceError> {
        let root = &self.policy.root;
        let mut folders = vec![PathBuf::new()];
        while let Some(folder) = folders.pop() {
            let children = match fs::read_dir(root.join(&folder)) {
                Ok(children) => children,
                Err(error) if folder.as_os_str().is_empty() => {
                    return Err(SourceError::io("list the study folder", root, error));
                }
                Err(_) => continue,
            };
            for child in children {
                if cancellation.is_cancelled() {
                    return Ok(false);
                }
                let Ok(child) = child else {
                    return Ok(false);
                };
                let relative = folder.join(child.file_name());
                match child.metadata() {
                    Err(_) => {}
                    Ok(metadata) if metadata.is_symlink() => {}
                    Ok(metadata) if !metadata.is_dir() => self.note(&relative, &metadata),
                    Ok(_) if self.policy.folder_exclusion(&relative).is_some() => {}
                    Ok(_) => folders.push(relative),
                }
            }
        }
        Ok(true)
    }

    fn note(&mut self, relative: &Path, metadata: &Metadata) {
        if relative.to_str().is_none() {
            return;
        }
        let shown = shown_path(relative);
        let stamp = Stamp::of(metadata);
        let path = self.policy.root.join(relative);
        let excluded = if metadata.is_file() {
            self.policy.file_exclusion(relative)
        } else {
            Some(ExclusionReason::Unsupported)
        };
        if let Some(known) = self.known.get_mut(&shown) {
            known.seen = true;
            let still_holds = match (excluded, known.reason.as_deref()) {
                (Some(reason), known) => known == Some(reason.as_str()),
                (None, Some("magnesiumignore" | "sensitive")) => false,
                (None, Some("unreadable")) => fs::File::open(&path).is_err(),
                (None, _) => true,
            };
            if known.stamp == stamp && still_holds {
                return;
            }
        }
        self.found.push(Found {
            path: shown,
            stamp,
            kind: match excluded {
                Some(reason) => Err(reason),
                None => kind_to_read(&path, metadata.len()),
            },
        });
    }

    fn is_still_there(&self, relative: &Path) -> bool {
        let path = self.policy.root.join(relative);
        path.is_file()
            && fs::canonicalize(&path).is_ok_and(|on_disk| on_disk == path)
            && matches!(self.policy.exclusion(relative), Ok(None))
    }

    fn gone(&self) -> Vec<i64> {
        self.known
            .iter()
            .filter(|(path, known)| !known.seen && !self.is_still_there(Path::new(path)))
            .map(|(_, known)| known.manifest_id)
            .collect()
    }

    fn record(&self, index: &Index, gone: &[i64], whole: bool) -> Result<(), SourceError> {
        let first = whole && index.generation()? == 0;
        if self.found.is_empty() && gone.is_empty() && !first {
            return Ok(());
        }
        let transaction = index.write()?;
        for found in &self.found {
            let changed: Option<(i64,)> = transaction.row(
                "INSERT INTO source_manifest(
                     display_path, source_kind, file_size, modified_unix_ns, index_status
                 ) VALUES (?1, ?2, ?3, ?4, 'pending')
                 ON CONFLICT(display_path) DO UPDATE SET
                     source_kind = excluded.source_kind, file_size = excluded.file_size,
                     modified_unix_ns = excluded.modified_unix_ns, exclusion_reason = NULL,
                     index_status = 'pending', last_error = NULL
                 WHERE index_status = 'deleted' OR exclusion_reason IS NOT NULL
                     OR file_size != excluded.file_size
                     OR modified_unix_ns != excluded.modified_unix_ns
                     OR source_kind != excluded.source_kind
                 RETURNING manifest_id",
                params![
                    found.path,
                    found.kind.map_or("excluded", SourceKind::as_str),
                    found.stamp.size,
                    found.stamp.modified,
                ],
            )?;
            if let (Err(reason), Some((manifest_id,))) = (found.kind, changed) {
                exclude(&transaction, manifest_id, reason.as_str(), None)?;
            }
        }
        for manifest_id in gone {
            forget_passages(&transaction, *manifest_id)?;
            transaction.execute(
                "UPDATE source_manifest SET index_status = 'deleted', last_error = NULL
                 WHERE manifest_id = ?1",
                [manifest_id],
            )?;
        }
        if whole {
            transaction.execute(
                "UPDATE source_index_metadata SET generation = generation + 1",
                [],
            )?;
        }
        transaction.commit()?;
        Ok(())
    }
}

pub(super) fn exclude(
    connection: &Connection,
    manifest_id: i64,
    reason: &str,
    error: Option<&str>,
) -> rusqlite::Result<()> {
    forget_passages(connection, manifest_id)?;
    connection.execute(
        "UPDATE source_manifest SET source_kind = 'excluded', index_status = 'excluded',
             content_sha256 = NULL, exclusion_reason = ?2, last_error = ?3
         WHERE manifest_id = ?1",
        params![manifest_id, reason, error],
    )?;
    Ok(())
}

pub(super) fn forget_passages(connection: &Connection, manifest_id: i64) -> rusqlite::Result<()> {
    for sql in [
        "DELETE FROM source_search WHERE rowid IN (
             SELECT candidate_no FROM source_candidates WHERE manifest_id = ?1)",
        "DELETE FROM source_search_ranked WHERE rowid IN (
             SELECT candidate_no FROM source_candidates WHERE manifest_id = ?1)",
        "DELETE FROM source_candidates WHERE manifest_id = ?1",
    ] {
        connection.prepare_cached(sql)?.execute([manifest_id])?;
    }
    Ok(())
}

pub(super) fn refresh_folder(
    policy: &Policy,
    index: &Index,
    cancellation: &OperationCancellation,
) -> Result<bool, SourceError> {
    let mut look = Look::new(policy, index, None)?;
    let whole = look.walk(cancellation)?;
    let gone = if whole { look.gone() } else { Vec::new() };
    look.record(index, &gone, whole)?;
    Ok(whole)
}

pub(super) fn refresh_file(
    policy: &Policy,
    index: &Index,
    relative: &Path,
) -> Result<(), SourceError> {
    let mut look = Look::new(policy, index, Some(&shown_path(relative)))?;
    let path = policy.root.join(relative);
    match fs::symlink_metadata(&path).map_err(|error| SourceError::io("inspect", &path, error)) {
        Ok(metadata) if metadata.is_dir() => {
            return Err(SourceError::Invalid(format!(
                "allowlisted source path {} must identify one source file",
                relative.display()
            )));
        }
        Ok(metadata) if !metadata.is_symlink() => {
            look.note(relative, &metadata);
        }
        Err(error) if !error.is_missing_file() => return Err(error),
        _ => {}
    }
    look.record(index, &look.gone(), false)
}

fn pending(index: &Index, wanted: &[PathBuf]) -> Result<Vec<PathBuf>, SourceError> {
    let paths: Vec<String> = index.values(
        "SELECT display_path FROM source_manifest
         WHERE index_status = 'pending' AND last_error IS NULL ORDER BY display_path",
        [],
    )?;
    let mut paths = paths.into_iter().map(PathBuf::from).collect::<Vec<_>>();
    paths.sort_by_key(|path| !wanted.iter().any(|wanted| path.starts_with(wanted)));
    Ok(paths)
}

pub(super) fn read_pending(
    policy: &Policy,
    index: &Index,
    wanted: &[PathBuf],
    cancellation: &OperationCancellation,
    may_start: impl Fn(usize) -> bool,
) -> Result<bool, SourceError> {
    let mut settled = true;
    for (read, relative) in pending(index, wanted)?.iter().enumerate() {
        if !may_start(read) {
            return Ok(false);
        }
        cancellation.check()?;
        settled &= !matches!(
            read_file(policy, index, relative, cancellation)?,
            Reading::Changing | Reading::SetAside
        );
    }
    Ok(settled)
}

pub(super) fn read_all_pending(
    policy: &Policy,
    index: &Index,
    cancellation: &OperationCancellation,
) -> Result<bool, SourceError> {
    let mut waiting: Vec<Waiting> = index.rows(
        &format!("{WAITING_SQL} WHERE index_status = 'pending' ORDER BY file_size DESC"),
        [],
    )?;
    waiting.sort_by_key(|file| {
        let is_page_code = page_code_folder(&file.relative.to_string_lossy()).is_some();
        (file.set_aside, is_page_code)
    });
    let cores = thread::available_parallelism().map_or(1, usize::from);
    let readers = (cores / 2).clamp(1, MOST_READERS).min(waiting.len());
    let queue = Mutex::new(waiting.into_iter());
    let next = || queue.lock().unwrap_or_else(PoisonError::into_inner).next();
    let (sender, receiver) = mpsc::sync_channel(readers);
    thread::scope(|scope| {
        let receiver = receiver;
        for _ in 0..readers {
            let (sender, next) = (sender.clone(), &next);
            scope.spawn(move || {
                while let Some(file) = next()
                    && sender.send(read(policy, file, cancellation)).is_ok()
                {}
            });
        }
        drop(sender);
        let mut settled = true;
        while let Ok(first) = receiver.recv() {
            let transaction = index.write()?;
            let ends = Instant::now() + LONGEST_WRITE;
            let mut ready = Some(first);
            while let Some(read) = ready {
                settled &= match read? {
                    None => false,
                    Some(read) => !matches!(
                        store_read(policy, &transaction, read)?,
                        Reading::Changing | Reading::SetAside
                    ),
                };
                let more = Instant::now() < ends;
                ready = more.then(|| receiver.try_recv().ok()).flatten();
            }
            transaction.commit()?;
        }
        Ok(settled)
    })
}

pub(crate) fn read_now(root: &Path, relative: &Path) -> Result<(Index, &'static str), SourceError> {
    let caller = OperationCancellation::none();
    let policy = Policy::read(root)?;
    let index = Index::open(&source_index_path(&policy.root), &caller)?;
    refresh_file(&policy, &index, relative)?;
    let failed_before: bool = index.value(
        "SELECT EXISTS(SELECT 1 FROM source_manifest
             WHERE display_path = ?1 AND index_status = 'failed')",
        [shown_path(relative)],
    )?;
    let limit = if failed_before {
        SECOND_TRY_LIMIT
    } else {
        ONE_FILE_LIMIT
    };
    let within = OperationCancellation::until(Instant::now() + limit);
    let preparation = match read_file(&policy, &index, relative, &within) {
        Ok(Reading::Done) => "complete",
        Ok(Reading::Changing) => "deferred_concurrent_update",
        Ok(Reading::SetAside) => "deferred_budget",
        Ok(Reading::Failed(SourceError::MalformedPdf(_))) => "pdf_content_failure",
        Ok(Reading::Failed(error)) => return Err(error),
        Err(SourceError::Cancelled) if !caller.is_cancelled() => "deferred_budget",
        Err(error) => return Err(error),
    };
    Ok((index, preparation))
}
