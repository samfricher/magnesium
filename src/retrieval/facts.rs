use std::path::Path;

use super::Result;
use super::index::{Index, State};
use super::policy::is_pdf;
use crate::sql::{Sql, rows_of};
use crate::workspace::shown_path;

rows_of! {
    struct ListedFile {
        id: i64,
        path: String,
        state: State,
        titled: u32,
        last_anchor: u32,
        has_text: bool,
    }
    struct PassageFact {
        first: u32,
        title: Option<String>,
        body: String,
    }
    struct SectionFact {
        heading: String,
        start: u32,
        end: u32,
    }
}

#[derive(Clone, Debug)]
pub(crate) struct IndexedFile {
    pub(crate) path: String,
    pub(crate) source_kind: String,
    pub(crate) index_status: String,
    pub(crate) exclusion_reason: Option<String>,
    pub(crate) content_sha256: Option<String>,
    pub(crate) titled: u32,
    pub(crate) has_text: bool,
}

pub(crate) type ManifestRow = IndexedFile;

impl From<ListedFile> for IndexedFile {
    fn from(file: ListedFile) -> Self {
        let kind = if is_pdf(Path::new(&file.path)) {
            "pdf"
        } else {
            "text"
        };
        let (source_kind, index_status, exclusion_reason, content_sha256) = match file.state {
            State::Waiting => (kind, "pending", None, None),
            State::Read { sha256 } => (kind, "indexed", None, Some(sha256)),
            State::Failed(_) => (kind, "failed", None, None),
            State::LeftOut(reason) => {
                let reason = serde_json::to_value(reason).expect("a reason is plain JSON");
                (
                    "excluded",
                    "excluded",
                    reason.as_str().map(str::to_owned),
                    None,
                )
            }
        };
        Self {
            path: file.path,
            source_kind: source_kind.to_owned(),
            index_status: index_status.to_owned(),
            exclusion_reason,
            content_sha256,
            titled: file.titled,
            has_text: file.has_text,
        }
    }
}

pub(crate) struct FileSections {
    pub(crate) sections: Vec<SectionFact>,
}

pub(crate) struct FolderFiles {
    pub(crate) indexed: usize,
    pub(crate) readable: usize,
    pub(crate) first_scan_done: bool,
}

pub(crate) fn parent(path: &str) -> String {
    match path.rsplit_once('/') {
        Some((parent, _)) => parent.to_owned(),
        None => ".".to_owned(),
    }
}

fn list(index: &Index, path: Option<&str>) -> rusqlite::Result<Vec<ListedFile>> {
    index.rows(
        "SELECT id, path, state,
                (SELECT count(DISTINCT title) FROM passages WHERE file = files.id) AS titled,
                (SELECT coalesce(max(last), 0) FROM passages WHERE file = files.id) AS last_anchor,
                EXISTS(SELECT 1 FROM passages
                       WHERE file = files.id AND trim(body, char(9, 10, 13, 32)) != '') AS has_text
         FROM files WHERE path = coalesce(?1, path) ORDER BY path",
        [path],
    )
}

pub(crate) fn list_files(index: &Path) -> Result<Vec<ListedFile>> {
    Index::with(index, |index| Ok(list(index, None)?))
}

pub(crate) fn indexed_files(index: &Path) -> Result<Vec<IndexedFile>> {
    Ok(list_files(index)?.into_iter().map(Into::into).collect())
}

pub(crate) fn folder_files(index: &Path) -> Result<FolderFiles> {
    let files = list_files(index)?;
    let count =
        |wanted: fn(&State) -> bool| files.iter().filter(|file| wanted(&file.state)).count();
    Ok(FolderFiles {
        indexed: count(|state| matches!(state, State::Read { .. })),
        readable: count(|state| !matches!(state, State::LeftOut(_))),
        first_scan_done: !files.is_empty(),
    })
}

pub(crate) fn file_at(index: &Path, relative: &Path) -> Result<Option<ListedFile>> {
    Index::with(index, |index| {
        Ok(list(index, Some(&shown_path(relative)))?.pop())
    })
}

pub(crate) fn sections_at(
    index: &Path,
    relative: &Path,
) -> Result<Option<(ManifestRow, FileSections)>> {
    let Some(file) = file_at(index, relative)? else {
        return Ok(None);
    };
    let sections = sections_of(index, &file)?;
    Ok(Some((file.into(), FileSections { sections })))
}

pub(crate) fn sections_of(index: &Path, file: &ListedFile) -> Result<Vec<SectionFact>> {
    let passages: Vec<SectionFact> = Index::with(index, |index| {
        Ok(index.rows(
            "SELECT title AS heading, first AS start, last AS end FROM passages
             WHERE file = ?1 AND title IS NOT NULL ORDER BY id",
            [file.id],
        )?)
    })?;
    let mut sections: Vec<SectionFact> = Vec::new();
    for passage in passages {
        match sections.last_mut() {
            Some(last) if last.heading == passage.heading && passage.start <= last.end + 1 => {
                last.end = passage.end;
            }
            _ => sections.push(passage),
        }
    }
    Ok(sections)
}

pub(crate) fn passages_of(
    index: &Path,
    file: &ListedFile,
    from: u32,
    to: u32,
) -> Result<Vec<PassageFact>> {
    Index::with(index, |index| {
        Ok(index.rows(
            "SELECT first, title, body FROM passages
             WHERE file = ?1 AND last >= ?2 AND first <= ?3 ORDER BY id",
            (file.id, from, to),
        )?)
    })
}
