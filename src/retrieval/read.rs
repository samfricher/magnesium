use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Component, Path, PathBuf};

use rusqlite::{Transaction, params};
use same_file::Handle;
use sha2::{Digest, Sha256};

use super::chunking::{ChunkDraft, ChunkKind, chunk_text, page_chunk};
use super::convert::{Converter, convert};
use super::index::Index;
use super::policy::{Policy, SourceKind};
use super::ranking::{SearchWords, navigation_lines, search_words};
use super::refresh::{Stamp, exclude, forget_passages};
use super::secrets::{has_real_key, has_secret, passages_have_secret, text_has_secret};
use super::text::decode_text;
use super::{SourceError, pdf};
use crate::adapter::sha256_hex;
use crate::request::OperationCancellation;
use crate::sql::Sql;
use crate::workspace::native_path_key;

const WINDOW: usize = 64 * 1024;
const WINDOW_TAIL: usize = 128;
const MAX_DIAGNOSTIC_CHARS: usize = 240;

pub(crate) enum Reading {
    Done,
    Changing,
    Failed(SourceError),
}

enum Outcome {
    Unchanged,
    Secret(&'static str),
    Passages(Vec<Passage>, Option<Converter>),
}

struct OpenSource {
    file: File,
    path: PathBuf,
}

fn open_source(root: &Path, relative: &Path) -> Result<OpenSource, SourceError> {
    let path = root.join(relative);
    let refused = |why: &str| SourceError::Invalid(format!("source {} {why}", path.display()));
    if relative
        .components()
        .any(|component| !matches!(component, Component::Normal(_)))
    {
        return Err(refused("is not inside the study folder"));
    }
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
    let named = fs::symlink_metadata(&path).map_err(io)?;
    let opened = Handle::from_file(file.try_clone().map_err(io)?).map_err(io)?;
    if !named.is_file() || opened != Handle::from_path(&real).map_err(io)? {
        return Err(refused("changed while it was opened"));
    }
    Ok(OpenSource { file, path: real })
}

fn each_part(
    source: &mut OpenSource,
    kind: SourceKind,
    cancellation: &OperationCancellation,
    mut see: impl FnMut(&[u8]),
) -> Result<(), SourceError> {
    let mut buffer = [0_u8; WINDOW];
    let mut total = 0;
    loop {
        cancellation.check()?;
        let read = source
            .file
            .read(&mut buffer)
            .map_err(|error| SourceError::io("read source", &source.path, error))?;
        if read == 0 {
            return Ok(());
        }
        total += read;
        if total > kind.size_limit() {
            return Err(SourceError::Invalid(format!(
                "source {} exceeds the {}-byte limit",
                source.path.display(),
                kind.size_limit()
            )));
        }
        see(&buffer[..read]);
    }
}

struct Scan {
    sha256: String,
    has_secret: bool,
    text: Vec<u8>,
}

fn scan(
    source: &mut OpenSource,
    kind: SourceKind,
    cancellation: &OperationCancellation,
) -> Result<Scan, SourceError> {
    let mut hasher = Sha256::new();
    let mut text = Vec::new();
    let mut window = Vec::new();
    let mut found = false;
    each_part(source, kind, cancellation, |part| {
        hasher.update(part);
        if !found {
            window.drain(..window.len().saturating_sub(WINDOW_TAIL));
            window.extend_from_slice(part);
            found = has_secret(&window);
        }
        if kind == SourceKind::Text {
            text.extend_from_slice(part);
        }
    })?;
    Ok(Scan {
        sha256: hex(&hasher.finalize()),
        has_secret: found,
        text,
    })
}

pub(crate) fn read_unchanged(
    root: &Path,
    relative: &Path,
    kind: SourceKind,
    sha256: &str,
) -> Result<Option<Vec<u8>>, SourceError> {
    let mut hasher = Sha256::new();
    let mut text = Vec::new();
    let mut source = open_source(root, relative)?;
    each_part(&mut source, kind, &OperationCancellation::none(), |part| {
        hasher.update(part);
        if kind == SourceKind::Text {
            text.extend_from_slice(part);
        }
    })?;
    Ok((hex(&hasher.finalize()) == sha256).then_some(text))
}

fn hex(digest: &[u8]) -> String {
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

struct Row {
    manifest_id: i64,
    content_sha256: Option<String>,
    kind: SourceKind,
}

pub(crate) fn read_file(
    policy: &Policy,
    index: &Index,
    relative: &Path,
    cancellation: &OperationCancellation,
) -> Result<Reading, SourceError> {
    let row: Option<(i64, Option<String>, String)> = index.row(
        "SELECT manifest_id, content_sha256, source_kind FROM source_manifest
         WHERE path_key = ?1 AND index_status IN ('pending', 'failed')",
        [native_path_key(relative)],
    )?;
    let Some((manifest_id, content_sha256, kind)) = row else {
        return Ok(Reading::Done);
    };
    if policy.exclusion(relative)?.is_some() {
        return Ok(Reading::Changing);
    }
    let row = Row {
        manifest_id,
        content_sha256,
        kind: SourceKind::parse(&kind),
    };
    let mut stamp = None;
    let mut sha256 = None;
    let read = open_source(&policy.root, relative).and_then(|mut source| {
        let metadata = source
            .file
            .metadata()
            .map_err(|error| SourceError::io("inspect source", &source.path, error))?;
        stamp = Some(Stamp::of(&metadata));
        let scan = scan(&mut source, row.kind, cancellation)?;
        sha256 = Some(scan.sha256.clone());
        catch_unwind(AssertUnwindSafe(|| {
            extract(
                policy,
                index,
                relative,
                &row,
                source.file,
                scan,
                cancellation,
            )
        }))
        .unwrap_or_else(|_| {
            Err(SourceError::Invalid(format!(
                "{} could not be read: the reader for this kind of file failed on it",
                relative.display()
            )))
        })
    });
    let outcome = match read {
        Err(error @ (SourceError::Cancelled | SourceError::Index(_))) => return Err(error),
        Err(error) if error.is_missing_file() => return Ok(Reading::Changing),
        outcome => outcome,
    };
    cancellation.check()?;
    let transaction = index.write()?;
    let status: Option<(String,)> = transaction.row(
        "SELECT index_status FROM source_manifest WHERE manifest_id = ?1",
        [manifest_id],
    )?;
    if status.is_none_or(|(status,)| !matches!(status.as_str(), "pending" | "failed")) {
        return Ok(Reading::Done);
    }
    let now = Stamp::at(&policy.root.join(relative));
    let Some(stamp) = now.filter(|now| stamp.is_none_or(|read| read == *now)) else {
        return Ok(Reading::Changing);
    };
    transaction.execute(
        "UPDATE source_manifest SET file_size = ?2, modified_unix_ns = ?3 WHERE manifest_id = ?1",
        params![manifest_id, stamp.size, stamp.modified],
    )?;
    let shown = relative.to_string_lossy();
    let failure = publish(&transaction, manifest_id, &shown, sha256, outcome)?;
    transaction.commit()?;
    Ok(failure.map_or(Reading::Done, Reading::Failed))
}

fn extract(
    policy: &Policy,
    index: &Index,
    relative: &Path,
    row: &Row,
    mut file: File,
    scan: Scan,
    cancellation: &OperationCancellation,
) -> Result<Outcome, SourceError> {
    if scan.has_secret {
        return Ok(Outcome::Secret("sensitive_content"));
    }
    let has_passages: bool = index.value(
        "SELECT EXISTS(SELECT 1 FROM source_candidates WHERE manifest_id = ?1)",
        [row.manifest_id],
    )?;
    if has_passages && row.content_sha256.as_ref() == Some(&scan.sha256) {
        return Ok(Outcome::Unchanged);
    }
    let mut converter = None;
    let drafts = match row.kind {
        SourceKind::Text => {
            let text = decode_text(scan.text).ok_or_else(|| {
                SourceError::Invalid(format!("{} is not valid UTF-8 text", relative.display()))
            })?;
            if has_real_key(relative, &text) {
                return Ok(Outcome::Secret("sensitive_content"));
            }
            let drafts = chunk_text(relative, &text);
            if text_has_secret(relative, &text, &drafts) {
                return Ok(Outcome::Secret("sensitive_extracted"));
            }
            drafts
        }
        SourceKind::Pdf => {
            let io = |error| SourceError::io("read source", relative, error);
            file.seek(SeekFrom::Start(0)).map_err(io)?;
            let pages = pdf::extract(file.try_clone().map_err(io)?, cancellation)?;
            let converted = if pages.iter().all(|page| page.text.trim().is_empty()) {
                convert(
                    &policy.root,
                    &mut file,
                    &scan.sha256,
                    pages.len(),
                    cancellation,
                )?
            } else {
                None
            };
            let drafts = match converted {
                Some((provenance, blocks)) => {
                    converter = Some(provenance);
                    blocks
                        .into_iter()
                        .map(|block| page_chunk(block.anchor_start, block.text, None))
                        .collect()
                }
                None => pages
                    .into_iter()
                    .zip(1..)
                    .map(|(page, number)| page_chunk(number, page.text, page.title))
                    .collect::<Vec<_>>(),
            };
            if passages_have_secret(&drafts) {
                return Ok(Outcome::Secret("sensitive_extracted"));
            }
            drafts
        }
    };
    let shown = relative.to_string_lossy();
    Ok(Outcome::Passages(
        passages(row.manifest_id, &shown, drafts),
        converter,
    ))
}

fn publish(
    transaction: &Transaction<'_>,
    manifest_id: i64,
    shown: &str,
    sha256: Option<String>,
    outcome: Result<Outcome, SourceError>,
) -> Result<Option<SourceError>, SourceError> {
    let settle = |status: &str, error: Option<&str>, converter: Option<&Converter>| {
        forget_passages(transaction, manifest_id)?;
        let converter =
            converter.map(|converter| serde_json::to_string(converter).expect("plain JSON"));
        transaction.execute(
            "UPDATE source_manifest SET index_status = ?2, content_sha256 = ?3, last_error = ?4,
                 converter_json = ?5
             WHERE manifest_id = ?1",
            params![manifest_id, status, sha256, error, converter],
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
        Ok(Outcome::Secret(reason)) => {
            exclude(transaction, manifest_id, reason, None)?;
            None
        }
        Ok(Outcome::Passages(passages, converter)) => {
            settle("indexed", None, converter.as_ref())?;
            for passage in &passages {
                store(transaction, manifest_id, shown, passage)?;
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
                settle("failed", Some(&why), None)?;
            }
            Some(error)
        }
    };
    Ok(failure)
}

struct Passage {
    id: String,
    draft: ChunkDraft,
    words: SearchWords,
}

fn passages(manifest_id: i64, shown: &str, drafts: Vec<ChunkDraft>) -> Vec<Passage> {
    let mut seen = HashSet::new();
    let drafts = drafts
        .into_iter()
        .map(|draft| (passage_id(manifest_id, &draft), draft))
        .filter(|(id, _)| seen.insert(id.clone()))
        .collect::<Vec<_>>();
    let bodies = drafts
        .iter()
        .map(|(_, draft)| draft.body.as_str())
        .collect::<Vec<_>>();
    let navigation = navigation_lines(&bodies);
    drafts
        .into_iter()
        .map(|(id, draft)| Passage {
            id,
            words: search_words(shown, &draft, &navigation),
            draft,
        })
        .collect()
}

fn anchor_kind(draft: &ChunkDraft) -> &'static str {
    match draft.kind {
        ChunkKind::Page => "page",
        _ => "line",
    }
}

fn passage_id(manifest_id: i64, draft: &ChunkDraft) -> String {
    let identity = format!(
        "source-candidate\0{manifest_id}\0{}\0{}\0{}\0{}\0{}\0{}",
        anchor_kind(draft),
        draft.line_start,
        draft.line_end,
        draft.kind.as_str(),
        draft.structural_path.as_deref().unwrap_or_default(),
        sha256_hex(draft.body.as_bytes())
    );
    sha256_hex(identity.as_bytes())
}

fn store(
    transaction: &Transaction<'_>,
    manifest_id: i64,
    shown: &str,
    passage: &Passage,
) -> rusqlite::Result<()> {
    let draft = &passage.draft;
    let words = &passage.words;
    let number: i64 = transaction.value(
        "INSERT INTO source_candidates(
             candidate_id, manifest_id, anchor_kind, anchor_start, anchor_end, body, chunk_kind,
             structural_path, defined_names_json
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9) RETURNING candidate_no",
        params![
            passage.id,
            manifest_id,
            anchor_kind(draft),
            draft.line_start,
            draft.line_end,
            draft.body,
            draft.kind.as_str(),
            draft.structural_path,
            serde_json::to_string(&draft.defines).expect("names are plain JSON"),
        ],
    )?;
    transaction
        .prepare_cached(
            "INSERT INTO source_search(rowid, path, structural_path, body, symbols)
             VALUES (?1, ?2, ?3, ?4, ?5)",
        )?
        .execute(params![
            number,
            shown,
            draft.structural_path,
            words.plain_body,
            words.names,
        ])?;
    transaction
        .prepare_cached(
            "INSERT INTO source_search_ranked(rowid, path, structural_path, body, symbols)
             VALUES (?1, ?2, ?3, ?4, ?5)",
        )?
        .execute(params![
            number,
            words.path,
            words.title,
            words.body,
            words.symbols,
        ])?;
    Ok(())
}
