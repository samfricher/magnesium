use std::path::Path;

use super::Result;
use super::index::{Index, State};
use super::policy::LeftOut;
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

impl ListedFile {
    pub(crate) fn is_private(&self) -> bool {
        matches!(self.state, State::LeftOut(reason) if reason.is_by_name() || reason == LeftOut::SecretText)
    }

    pub(crate) fn readable(&self) -> bool {
        self.sha256().is_some() && self.has_text
    }

    pub(crate) fn sha256(&self) -> Option<&str> {
        match &self.state {
            State::Read { sha256 } => Some(sha256),
            _ => None,
        }
    }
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

pub(crate) fn file_at(index: &Path, relative: &Path) -> Result<Option<ListedFile>> {
    Index::with(index, |index| {
        Ok(list(index, Some(&shown_path(relative)))?.pop())
    })
}

pub(crate) fn sections_at(
    index: &Path,
    relative: &Path,
) -> Result<Option<(ListedFile, Vec<SectionFact>)>> {
    let Some(file) = file_at(index, relative)? else {
        return Ok(None);
    };
    let sections = sections_of(index, &file)?;
    Ok(Some((file, sections)))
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
