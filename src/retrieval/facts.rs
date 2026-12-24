use std::collections::HashMap;
use std::path::Path;

use rusqlite::{OptionalExtension, params};

use super::SourceError;
use super::convert::Converter;
use super::index::Index;
use super::policy::{SourceKind, has_extension};
use crate::request::OperationCancellation;
use crate::sql::Sql;
use crate::workspace::native_path_key;

pub(crate) const SOURCES_EXCERPT_CHAR_CAP: usize = 65_536;
const MAX_LISTED_SECTIONS: usize = 2_000;

fn open(index_path: &Path) -> Result<Index, SourceError> {
    Index::open(index_path, &OperationCancellation::none())
}

pub(crate) struct ManifestRow {
    manifest_id: i64,
    pub(crate) display_path: String,
    pub(crate) source_kind: String,
    pub(crate) content_sha256: Option<String>,
    pub(crate) index_status: String,
    pub(crate) file_size: i64,
    pub(crate) exclusion_reason: Option<String>,
    pub(crate) last_error: Option<String>,
    pub(crate) converter: Option<Converter>,
}

impl ManifestRow {
    pub(crate) fn kind(&self) -> SourceKind {
        SourceKind::parse(&self.source_kind)
    }

    pub(crate) fn anchor_kind(&self) -> &'static str {
        match self.kind() {
            SourceKind::Text => "line",
            SourceKind::Pdf => "page",
        }
    }
}

pub(crate) fn manifest_row(
    index: &Index,
    relative: &Path,
) -> Result<Option<ManifestRow>, SourceError> {
    Ok(index
        .prepare_cached(
            "SELECT manifest_id, display_path, source_kind,
                    CASE WHEN index_status != 'pending' THEN content_sha256 END, index_status,
                    file_size, exclusion_reason, last_error, converter_json
             FROM source_manifest WHERE path_key = ?1",
        )?
        .query_row([native_path_key(relative)], |row| {
            let converter: Option<String> = row.get(8)?;
            Ok(ManifestRow {
                manifest_id: row.get(0)?,
                display_path: row.get(1)?,
                source_kind: row.get(2)?,
                content_sha256: row.get(3)?,
                index_status: row.get(4)?,
                file_size: row.get(5)?,
                exclusion_reason: row.get(6)?,
                last_error: row.get(7)?,
                converter: converter.and_then(|json| serde_json::from_str(&json).ok()),
            })
        })
        .optional()?)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SectionFact {
    pub(crate) heading: String,
    pub(crate) start: u32,
    pub(crate) end: u32,
}

#[derive(Default)]
pub(crate) struct FileSections {
    pub(crate) sections: Vec<SectionFact>,
    pub(crate) untitled_anchors: usize,
    pub(crate) truncated: bool,
}

pub(crate) fn sections_at(
    index_path: &Path,
    relative: &Path,
) -> Result<Option<(ManifestRow, FileSections)>, SourceError> {
    let index = open(index_path)?;
    let Some(row) = manifest_row(&index, relative)? else {
        return Ok(None);
    };
    let sections = read_sections(&index, &row)?;
    Ok(Some((row, sections)))
}

pub(crate) fn read_sections(index: &Index, row: &ManifestRow) -> Result<FileSections, SourceError> {
    let mut listed = FileSections::default();
    if row.index_status != "indexed" {
        return Ok(listed);
    }
    let passages: Vec<(u32, u32, Option<String>, String)> = index.rows(
        "SELECT anchor_start, anchor_end, structural_path, chunk_kind FROM source_candidates
         WHERE manifest_id = ?1 ORDER BY anchor_start, anchor_end, candidate_no",
        [row.manifest_id],
    )?;
    for (start, end, title, kind) in passages {
        let Some(heading) = title.filter(|title| *title != format!("page {start}")) else {
            listed.untitled_anchors += 1;
            continue;
        };
        let full = listed.sections.len() == MAX_LISTED_SECTIONS;
        match listed.sections.last_mut() {
            Some(last)
                if last.heading == heading
                    && kind != "heading"
                    && (kind != "page" || start <= last.end.saturating_add(1)) =>
            {
                last.end = last.end.max(end);
            }
            _ if full => listed.truncated = true,
            _ => listed.sections.push(SectionFact {
                heading,
                start,
                end,
            }),
        }
    }
    Ok(listed)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Interval {
    pub(crate) start: u32,
    pub(crate) end: u32,
}

#[derive(Default)]
pub(crate) struct RangeFacts {
    pub(crate) covered: Vec<Interval>,
    pub(crate) readable: Vec<Interval>,
    pub(crate) last_anchor: u32,
    pub(crate) heading: Option<String>,
    pub(crate) excerpt: String,
    pub(crate) excerpt_ranges: Vec<Interval>,
    pub(crate) excerpt_truncated: bool,
}

pub(crate) fn read_range(
    index: &Index,
    row: &ManifestRow,
    start: u32,
    end: Option<u32>,
) -> Result<RangeFacts, SourceError> {
    let mut facts = RangeFacts::default();
    if row.index_status != "indexed" {
        return Ok(facts);
    }
    facts.last_anchor = index.value(
        "SELECT coalesce(max(anchor_end), 0) FROM source_candidates WHERE manifest_id = ?1",
        [row.manifest_id],
    )?;
    let mut statement = index.prepare_cached(
        "SELECT anchor_start, anchor_end, structural_path, body FROM source_candidates
         WHERE manifest_id = ?1 AND anchor_end >= ?2 AND (?3 IS NULL OR anchor_start <= ?3)
         ORDER BY anchor_start, candidate_no",
    )?;
    let mut rows = statement.query(params![row.manifest_id, start, end])?;
    let mut room = SOURCES_EXCERPT_CHAR_CAP;
    while let Some(row) = rows.next()? {
        let anchors = Interval {
            start: row.get(0)?,
            end: row.get(1)?,
        };
        let title: Option<String> = row.get(2)?;
        let body: String = row.get(3)?;
        facts.covered.push(anchors);
        if !body.trim().is_empty() {
            facts.readable.push(anchors);
        }
        facts.heading = facts.heading.take().or(title);
        if !facts.excerpt.is_empty() && room > 0 {
            facts.excerpt.push('\n');
            room -= 1;
        }
        let shown = body
            .char_indices()
            .nth(room)
            .map_or(body.as_str(), |(cut, _)| &body[..cut]);
        if !shown.is_empty() {
            facts.excerpt.push_str(shown);
            facts.excerpt_ranges.push(anchors);
            room -= shown.chars().count();
        }
        facts.excerpt_truncated |= shown.len() < body.len();
    }
    Ok(facts)
}

#[derive(Clone, Debug)]
pub(crate) struct IndexedFile {
    pub(crate) path: String,
    pub(crate) source_kind: String,
    pub(crate) index_status: String,
    pub(crate) exclusion_reason: Option<String>,
    pub(crate) content_sha256: Option<String>,
    pub(crate) titled: usize,
    pub(crate) has_text: bool,
}

pub(crate) fn indexed_files(index_path: &Path) -> Result<Vec<IndexedFile>, SourceError> {
    list_files(&open(index_path)?)
}

fn list_files(index: &Index) -> Result<Vec<IndexedFile>, SourceError> {
    let files = index
        .prepare_cached(
            "SELECT display_path, source_kind, index_status, exclusion_reason,
                    CASE WHEN index_status != 'pending' THEN content_sha256 END,
                    (SELECT count(DISTINCT structural_path) FROM source_candidates candidate
                     WHERE candidate.manifest_id = manifest.manifest_id
                       AND structural_path NOT LIKE 'page %'),
                    EXISTS(SELECT 1 FROM source_candidates candidate
                     WHERE candidate.manifest_id = manifest.manifest_id
                       AND length(trim(body)) > 0)
             FROM source_manifest manifest WHERE present = 1 ORDER BY display_path",
        )?
        .query_map([], |row| {
            Ok(IndexedFile {
                path: row.get(0)?,
                source_kind: row.get(1)?,
                index_status: row.get(2)?,
                exclusion_reason: row.get(3)?,
                content_sha256: row.get(4)?,
                titled: row.get::<_, u32>(5)? as usize,
                has_text: row.get(6)?,
            })
        })?
        .collect::<Result<_, _>>()?;
    Ok(files)
}

#[derive(Clone, Debug, Default)]
pub(crate) struct FolderFiles {
    pub(crate) indexed: usize,
    pub(crate) readable: usize,
    pub(crate) waiting: usize,
    pub(crate) first_scan_done: bool,
    pub(crate) ignored: usize,
    pub(crate) unreadable: Vec<UnreadableGroup>,
    pub(crate) page_code: Vec<(String, usize)>,
}

#[derive(Clone, Debug)]
pub(crate) struct UnreadableGroup {
    pub(crate) kind: &'static str,
    pub(crate) count: usize,
    pub(crate) folders: Vec<(String, usize)>,
    pub(crate) examples: Vec<String>,
}

const IMAGE_EXTENSIONS: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "webp", "heic", "heif", "tif", "tiff", "bmp", "svg", "eps",
];
const DOCUMENT_EXTENSIONS: &[&str] = &[
    "doc", "docx", "ppt", "pptx", "key", "pages", "xls", "xlsx", "numbers", "odt", "odp", "ods",
    "rtf", "epub", "djvu",
];
const PAGE_CODE_EXTENSIONS: &[&str] = &["css", "scss", "less", "js", "mjs", "cjs", "map"];
const PAGE_CODE_FOLDERS: &[&str] = &["_assets", "site_libs", "libs", "assets", "static", "vendor"];
const PRIVATE_GROUPS: &[&str] = &["name_word", "password_like"];
const LISTED_FOLDERS: usize = 3;
const LISTED_EXAMPLES: usize = 3;
const LISTED_PAGE_CODE: usize = 5;
const PAGE_CODE_FLOOR: usize = 5;

fn parent(path: &str) -> String {
    Path::new(path)
        .parent()
        .map(|parent| parent.to_string_lossy().into_owned())
        .filter(|parent| !parent.is_empty())
        .unwrap_or_else(|| ".".to_owned())
}

pub(crate) fn page_code_folder(path: &str) -> Option<String> {
    let parts = path.split('/').collect::<Vec<_>>();
    parts
        .iter()
        .take(parts.len().saturating_sub(1))
        .position(|part| PAGE_CODE_FOLDERS.contains(part) || part.ends_with("_files"))
        .map(|at| parts[..=at].join("/"))
}

fn most_common(counts: HashMap<String, usize>, listed: usize) -> Vec<(String, usize)> {
    let mut counts = counts.into_iter().collect::<Vec<_>>();
    counts.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    counts.truncate(listed);
    counts
}

fn unreadable_group(file: &IndexedFile) -> Option<&'static str> {
    let path = Path::new(&file.path);
    if file.source_kind != "excluded" {
        let pdf = file.source_kind == SourceKind::Pdf.as_str();
        return match file.index_status.as_str() {
            "failed" => Some("failed"),
            "indexed" if pdf && !file.has_text => Some("scan"),
            "indexed" if pdf && file.titled == 0 => Some("no_titles"),
            _ => None,
        };
    }
    match file.exclusion_reason.as_deref()? {
        "unsupported" if has_extension(path, IMAGE_EXTENSIONS) => Some("image"),
        "unsupported" if has_extension(path, DOCUMENT_EXTENSIONS) => Some("document"),
        "unsupported" => Some("other"),
        "sensitive" => Some("name_word"),
        "sensitive_content" | "sensitive_extracted" => Some("password_like"),
        "too_large" => Some("too_large"),
        "unreadable" => Some("unreadable"),
        _ => None,
    }
}

fn describe_group(kind: &'static str, paths: Vec<String>) -> UnreadableGroup {
    let count = paths.len();
    if PRIVATE_GROUPS.contains(&kind) {
        return UnreadableGroup {
            kind,
            count,
            folders: Vec::new(),
            examples: Vec::new(),
        };
    }
    let mut folders: HashMap<String, usize> = HashMap::new();
    for path in &paths {
        *folders.entry(parent(path)).or_insert(0) += 1;
    }
    let (page_code, mut examples): (Vec<_>, Vec<_>) = paths
        .into_iter()
        .partition(|path| page_code_folder(path).is_some());
    if examples.is_empty() {
        examples = page_code;
    }
    examples.sort_by_cached_key(|path| (path.matches('/').count(), path.clone()));
    examples.truncate(LISTED_EXAMPLES);
    UnreadableGroup {
        kind,
        count,
        folders: most_common(folders, LISTED_FOLDERS),
        examples,
    }
}

pub(crate) fn folder_files(index_path: &Path) -> Result<FolderFiles, SourceError> {
    let index = open(index_path)?;
    let mut files = FolderFiles {
        first_scan_done: index.generation()? > 0,
        ..FolderFiles::default()
    };
    let mut groups: HashMap<&'static str, Vec<String>> = HashMap::new();
    let mut page_code: HashMap<String, usize> = HashMap::new();
    for file in list_files(&index)? {
        if file.source_kind != "excluded" {
            files.readable += 1;
            files.waiting += usize::from(file.index_status == "pending");
        }
        files.ignored += usize::from(file.exclusion_reason.as_deref() == Some("magnesiumignore"));
        if file.index_status == "indexed" {
            files.indexed += 1;
            if has_extension(Path::new(&file.path), PAGE_CODE_EXTENSIONS) {
                let folder = page_code_folder(&file.path).unwrap_or_else(|| parent(&file.path));
                *page_code.entry(folder).or_insert(0) += 1;
            }
        }
        if let Some(group) = unreadable_group(&file) {
            groups.entry(group).or_default().push(file.path);
        }
    }
    files.unreadable = groups
        .into_iter()
        .map(|(kind, paths)| describe_group(kind, paths))
        .collect();
    files
        .unreadable
        .sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.kind.cmp(b.kind)));
    page_code.retain(|_, count| *count >= PAGE_CODE_FLOOR);
    files.page_code = most_common(page_code, LISTED_PAGE_CODE);
    Ok(files)
}
