use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};

use rusqlite::{Transaction, params};
use sha2::{Digest, Sha256};

use super::chunking::{ChunkDraft, chunk_text, page_chunks};
use super::index::Index;
use super::policy::{Policy, SourceKind};
use super::ranking::{SearchWords, navigation_lines, plain_letters, search_words};
use super::refresh::{Stamp, exclude, forget_passages};
use super::secrets::{passages_have_secret, text_has_secret};
use super::text::decode_text;
use super::{SourceError, pdf};
use crate::request::OperationCancellation;
use crate::sql::Sql;
use crate::workspace::{hex, shown_path};

const WINDOW: usize = 64 * 1024;
const MAX_DIAGNOSTIC_CHARS: usize = 240;

pub(crate) enum Reading {
    Done,
    Changing,
    Failed(SourceError),
}

enum Outcome {
    Unchanged,
    Secret,
    Passages(Vec<Passage>),
}

struct OpenSource {
    file: File,
    path: PathBuf,
}

fn open_source(root: &Path, relative: &Path) -> Result<OpenSource, SourceError> {
    let path = root.join(relative);
    let refused = |why: &str| SourceError::Invalid(format!("source {} {why}", path.display()));
    let io = |error| SourceError::io("open source", &path, error);
    let root = fs::canonicalize(root).map_err(io)?;
    if !fs::symlink_metadata(&path).map_err(io)?.is_file() {
        return Err(refused("must be a regular non-symlink file"));
    }
    let file = File::open(&path).map_err(io)?;
    let real = fs::canonicalize(&path).map_err(io)?;
    if !real.starts_with(&root) {
        return Err(refused("leads out of the study folder"));
    }
    Ok(OpenSource { file, path: real })
}

struct Scan {
    sha256: String,
    text: Vec<u8>,
}

fn scan(
    source: &mut OpenSource,
    kind: SourceKind,
    cancellation: &OperationCancellation,
) -> Result<Scan, SourceError> {
    let mut hasher = Sha256::new();
    let mut text = Vec::new();
    let mut buffer = [0_u8; WINDOW];
    let mut total = 0;
    loop {
        cancellation.check()?;
        let read = source
            .file
            .read(&mut buffer)
            .map_err(|error| SourceError::io("read source", &source.path, error))?;
        if read == 0 {
            return Ok(Scan {
                sha256: hex(&hasher.finalize()),
                text,
            });
        }
        total += read;
        if total > kind.size_limit() {
            return Err(SourceError::Invalid(format!(
                "source {} exceeds the {}-byte limit",
                source.path.display(),
                kind.size_limit()
            )));
        }
        hasher.update(&buffer[..read]);
        if kind == SourceKind::Text {
            text.extend_from_slice(&buffer[..read]);
        }
    }
}

pub(crate) fn read_unchanged(
    root: &Path,
    relative: &Path,
    kind: SourceKind,
    sha256: &str,
) -> Result<Option<Vec<u8>>, SourceError> {
    let mut source = open_source(root, relative)?;
    let scan = scan(&mut source, kind, &OperationCancellation::none())?;
    Ok((scan.sha256 == sha256).then_some(scan.text))
}

#[derive(Eq, PartialEq)]
pub(super) struct Waiting {
    pub(super) relative: PathBuf,
    pub(super) size: i64,
    pub(super) given_up: bool,
    manifest_id: i64,
    modified: i64,
    kind: SourceKind,
    read_before: Option<String>,
}

pub(super) const WAITING_SQL: &str = "SELECT display_path, file_size, index_status = 'failed',
        manifest_id, modified_unix_ns, source_kind,
        CASE WHEN EXISTS(SELECT 1 FROM source_candidates candidate
             WHERE candidate.manifest_id = manifest.manifest_id) THEN content_sha256 END
    FROM source_manifest manifest";

impl TryFrom<&rusqlite::Row<'_>> for Waiting {
    type Error = rusqlite::Error;

    fn try_from(row: &rusqlite::Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            relative: PathBuf::from(row.get::<_, String>(0)?),
            size: row.get(1)?,
            given_up: row.get(2)?,
            manifest_id: row.get(3)?,
            modified: row.get(4)?,
            kind: SourceKind::parse(&row.get::<_, String>(5)?),
            read_before: row.get(6)?,
        })
    }
}

pub(super) struct ReadFile {
    pub(super) waiting: Waiting,
    stamp: Option<Stamp>,
    sha256: Option<String>,
    outcome: Result<Outcome, SourceError>,
}

impl ReadFile {
    pub(super) fn was_cut_short(&self) -> bool {
        matches!(self.outcome, Err(SourceError::PdfTimeout))
    }
}

pub(super) fn read(
    policy: &Policy,
    waiting: Waiting,
    seconds: u32,
    cancellation: &OperationCancellation,
) -> Result<Option<ReadFile>, SourceError> {
    let relative = &waiting.relative;
    if policy.exclusion(relative)?.is_some() {
        return Ok(None);
    }
    let mut stamp = None;
    let mut sha256 = None;
    let outcome = open_source(&policy.root, relative).and_then(|mut source| {
        let metadata = source
            .file
            .metadata()
            .map_err(|error| SourceError::io("inspect source", &source.path, error))?;
        stamp = Some(Stamp::of(&metadata));
        let scan = scan(&mut source, waiting.kind, cancellation)?;
        sha256 = Some(scan.sha256.clone());
        catch_unwind(AssertUnwindSafe(|| {
            extract(&waiting, source.file, scan, seconds, cancellation)
        }))
        .unwrap_or_else(|_| {
            Err(SourceError::Invalid(format!(
                "{} could not be read: the reader for this kind of file failed on it",
                relative.display()
            )))
        })
    });
    match outcome {
        Err(SourceError::Cancelled) => Err(SourceError::Cancelled),
        Err(SourceError::NotStarted(_)) => Ok(None),
        Err(error) if error.is_missing_file() => Ok(None),
        outcome => Ok(Some(ReadFile {
            waiting,
            stamp,
            sha256,
            outcome,
        })),
    }
}

pub(super) fn store_read(
    policy: &Policy,
    transaction: &Transaction<'_>,
    read: ReadFile,
) -> Result<Reading, SourceError> {
    let manifest_id = read.waiting.manifest_id;
    let still_waiting: Option<Waiting> = transaction.row(
        &format!("{WAITING_SQL} WHERE manifest_id = ?1 AND index_status IN ('pending', 'failed')"),
        [manifest_id],
    )?;
    let Some(still_waiting) = still_waiting else {
        return Ok(Reading::Done);
    };
    if still_waiting != read.waiting {
        return Ok(Reading::Changing);
    }
    let relative = &read.waiting.relative;
    let now = Stamp::at(&policy.root.join(relative));
    let Some(stamp) = now.filter(|now| read.stamp.is_none_or(|read| read == *now)) else {
        return Ok(Reading::Changing);
    };
    transaction.execute(
        "UPDATE source_manifest SET file_size = ?2, modified_unix_ns = ?3 WHERE manifest_id = ?1",
        params![manifest_id, stamp.size, stamp.modified],
    )?;
    let path = shown_path(relative);
    let failure = publish(transaction, manifest_id, &path, read.sha256, read.outcome)?;
    Ok(failure.map_or(Reading::Done, Reading::Failed))
}

pub(super) fn read_file(
    policy: &Policy,
    index: &Index,
    relative: &Path,
    cancellation: &OperationCancellation,
) -> Result<Reading, SourceError> {
    let waiting: Option<Waiting> = index.row(
        &format!("{WAITING_SQL} WHERE display_path = ?1 AND index_status IN ('pending', 'failed')"),
        [shown_path(relative)],
    )?;
    let Some(waiting) = waiting else {
        return Ok(Reading::Done);
    };
    let Some(read) = read(policy, waiting, pdf::LAST_TRY, cancellation)? else {
        return Ok(Reading::Changing);
    };
    if read.was_cut_short() {
        return Err(SourceError::Cancelled);
    }
    cancellation.check()?;
    let transaction = index.write()?;
    let reading = store_read(policy, &transaction, read)?;
    transaction.commit()?;
    Ok(reading)
}

fn extract(
    waiting: &Waiting,
    mut file: File,
    scan: Scan,
    seconds: u32,
    cancellation: &OperationCancellation,
) -> Result<Outcome, SourceError> {
    if waiting.read_before.as_ref() == Some(&scan.sha256) {
        return Ok(Outcome::Unchanged);
    }
    let relative = &waiting.relative;
    let drafts = match waiting.kind {
        SourceKind::Text => {
            let text = decode_text(scan.text).ok_or_else(|| {
                SourceError::Invalid(format!("{} is not valid UTF-8 text", relative.display()))
            })?;
            let drafts = chunk_text(relative, &text);
            if text_has_secret(relative, &text, &drafts) {
                return Ok(Outcome::Secret);
            }
            drafts
        }
        SourceKind::Pdf => {
            let io = |error| SourceError::io("read source", relative, error);
            file.seek(SeekFrom::Start(0)).map_err(io)?;
            let drafts = page_chunks(pdf::extract(file, seconds, cancellation)?);
            if passages_have_secret(&drafts) {
                return Ok(Outcome::Secret);
            }
            drafts
        }
    };
    let shown = relative.to_string_lossy();
    Ok(Outcome::Passages(passages(&shown, drafts)))
}

fn publish(
    transaction: &Transaction<'_>,
    manifest_id: i64,
    path: &str,
    sha256: Option<String>,
    outcome: Result<Outcome, SourceError>,
) -> Result<Option<SourceError>, SourceError> {
    let settle = |status: &str, error: Option<&str>| {
        forget_passages(transaction, manifest_id)?;
        transaction.execute(
            "UPDATE source_manifest SET index_status = ?2, content_sha256 = ?3, last_error = ?4
             WHERE manifest_id = ?1",
            params![manifest_id, status, sha256, error],
        )
    };
    let failure = match outcome {
        Ok(Outcome::Unchanged) => {
            transaction.execute(
                "UPDATE source_manifest SET index_status = 'indexed', last_error = NULL
                 WHERE manifest_id = ?1",
                [manifest_id],
            )?;
            None
        }
        Ok(Outcome::Secret) => {
            exclude(transaction, manifest_id, "sensitive_content", None)?;
            None
        }
        Ok(Outcome::Passages(passages)) => {
            settle("indexed", None)?;
            for passage in &passages {
                store(transaction, manifest_id, path, passage)?;
            }
            None
        }
        Err(error) => {
            if let SourceError::Io { source, .. } = &error {
                let why = format!("could not be read: {source}");
                exclude(transaction, manifest_id, "unreadable", Some(&why))?;
            } else {
                let why = error.to_string();
                let why = why.chars().take(MAX_DIAGNOSTIC_CHARS).collect::<String>();
                settle("failed", Some(&why))?;
            }
            Some(error)
        }
    };
    Ok(failure)
}

struct Passage {
    draft: ChunkDraft,
    words: SearchWords,
}

fn passages(shown: &str, drafts: Vec<ChunkDraft>) -> Vec<Passage> {
    let navigation = navigation_lines(&drafts);
    drafts
        .into_iter()
        .map(|draft| Passage {
            words: search_words(shown, &draft, &navigation),
            draft,
        })
        .collect()
}

fn store(
    transaction: &Transaction<'_>,
    manifest_id: i64,
    path: &str,
    passage: &Passage,
) -> rusqlite::Result<()> {
    let Passage { draft, words } = passage;
    transaction
        .prepare_cached(
            "INSERT INTO source_candidates(
                 manifest_id, anchor_start, anchor_end, body, chunk_kind, structural_path,
                 defined_names_json, names, ranked_path, ranked_title, ranked_body, ranked_symbols
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
        )?
        .execute(params![
            manifest_id,
            draft.line_start,
            draft.line_end,
            draft.body,
            draft.kind.as_str(),
            draft.structural_path,
            serde_json::to_string(&draft.defines).expect("names are plain JSON"),
            words.names,
            words.path,
            words.title,
            words.body,
            words.symbols,
        ])?;
    let number = transaction.last_insert_rowid();
    let body = plain_letters(&draft.body);
    transaction
        .prepare_cached(
            "INSERT INTO source_search(rowid, path, structural_path, body, symbols)
             VALUES (?1, ?2, ?3, ?4, ?5)",
        )?
        .execute(params![
            number,
            path,
            draft.structural_path,
            body,
            words.names
        ])?;
    let ranked_body = words.body.as_deref().unwrap_or(&body);
    transaction
        .prepare_cached(
            "INSERT INTO source_search_ranked(rowid, path, structural_path, body, symbols)
             VALUES (?1, ?2, ?3, ?4, ?5)",
        )?
        .execute(params![
            number,
            words.path,
            words.title,
            ranked_body,
            words.symbols
        ])?;
    Ok(())
}
