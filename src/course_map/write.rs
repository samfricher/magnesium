use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use rusqlite::{OptionalExtension, Transaction, params};
use serde_json::{Value, json};

use super::facts::{self, LeftOut, Map};
use super::request::{
    BlockWrite, CarryWrite, CourseMapRequest, ForecastWrite, ItemKind, ItemWrite, LinkWrite,
    ScopeState, ScopeWrite, SlotWrite, TargetFacts, TraceWrite,
};
use super::store::{bump, fail};
use crate::ids::TargetSlug;

pub(crate) const MAX_TITLE: usize = 200;
pub(crate) const MAX_NOTE: usize = 600;
const MAX_ITEMS_PER_WRITE: usize = 800;
const PAGE_CODE_EXTENSIONS: &[&str] = &["css", "scss", "less", "js", "mjs", "cjs", "map"];
const PAGE_CODE_FOLDERS: &[&str] = &["_assets", "site_libs", "libs", "assets", "static", "vendor"];

pub(crate) struct Source<'a> {
    pub(crate) root: &'a Path,
    pub(crate) index: &'a Path,
    pub(crate) now_ms: i64,
    pub(crate) marks: crate::record::PlanEvidence,
}

#[derive(Default)]
pub(crate) struct Report {
    pub(crate) files_added: Vec<Value>,
    pub(crate) items_added: Vec<Value>,
    pub(crate) items_changed: usize,
    pub(crate) items_removed: usize,
    pub(crate) links_added: usize,
    pub(crate) links_removed: usize,
    pub(crate) confusable_added: usize,
    pub(crate) confusable_removed: usize,
    pub(crate) scope_rows: usize,
    pub(crate) blocks: Option<usize>,
    pub(crate) carried: Option<usize>,
    pub(crate) traces: usize,
    pub(crate) slots: Option<usize>,
    pub(crate) warnings: Vec<String>,
    pub(crate) targets: BTreeSet<TargetSlug>,
    pub(crate) removed: Vec<(String, String)>,
    pub(crate) moved: Vec<(String, String)>,
    pub(crate) rolled: Vec<Value>,
    pub(crate) owed_and_removed: Vec<LeftOut>,
}

impl Report {
    pub(crate) fn to_json(&self, revision: i64) -> Value {
        let mut value = json!({"revision": revision});
        if !self.files_added.is_empty() {
            value["files_added"] = json!(self.files_added);
        }
        if !self.items_added.is_empty() {
            value["items_added"] = json!(self.items_added);
        }
        for (key, count) in [
            ("items_changed", self.items_changed),
            ("items_removed", self.items_removed),
            ("links_added", self.links_added),
            ("links_removed", self.links_removed),
            ("confusable_added", self.confusable_added),
            ("confusable_removed", self.confusable_removed),
            ("scope_rows", self.scope_rows),
            ("traces", self.traces),
        ] {
            if count > 0 {
                value[key] = json!(count);
            }
        }
        if let Some(slots) = self.slots {
            value["forecast_slots"] = json!(slots);
        }
        if let Some(blocks) = self.blocks {
            value["blocks"] = json!(blocks);
        }
        if let Some(carried) = self.carried {
            value["carried"] = json!(carried);
        }
        if !self.rolled.is_empty() {
            value["rolled_forward"] = json!({
                "tasks": self.rolled,
                "note": "These tasks were in a block that is now closed and were never answered, so they moved, with their minutes, to the front of the block named here. Set them there first. If one was answered under another name, say so with move_items: {that name: the task}, and its answers count for the task.",
            });
        }
        if !self.warnings.is_empty() {
            value["warnings"] = json!(self.warnings);
        }
        value
    }
}

pub(crate) fn clean_text(text: &str, limit: usize) -> String {
    let one = text.split_whitespace().collect::<Vec<_>>().join(" ");
    one.chars().take(limit).collect()
}

pub(crate) fn valid_slug(slug: &str) -> Result<TargetSlug, String> {
    TargetSlug::parse(slug)
}

fn valid_code(code: &str) -> Option<String> {
    let code = code.trim().to_lowercase();
    (!code.is_empty()
        && code.len() <= 16
        && code
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !code.starts_with('-')
        && !matches!(
            code.as_str(),
            "found" | "outline" | "task" | "lesson" | "bridge"
        ))
    .then_some(code)
}

fn valid_ref(text: &str) -> Result<String, String> {
    let cleaned = text.trim().to_lowercase().replace(' ', "");
    if cleaned.is_empty()
        || cleaned.len() > 24
        || !cleaned
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '-')
        || cleaned.starts_with('.')
        || cleaned.ends_with('.')
    {
        return Err(format!(
            "ref {text:?} must be up to 24 letters, digits, dots or hyphens, such as 6.63 or q2"
        ));
    }
    Ok(cleaned)
}

pub(crate) fn code_from_path(path: &str) -> String {
    let stem = Path::new(path)
        .file_stem()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let words = stem
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>();
    let joined = words.join("-");
    let code = if joined.len() <= 16 || words.len() < 2 {
        joined.chars().take(16).collect::<String>()
    } else {
        let last = words[words.len() - 1];
        let first = words[0];
        let room = 16usize.saturating_sub(last.len() + 1).max(3);
        format!("{}-{last}", first.chars().take(room).collect::<String>())
            .chars()
            .take(16)
            .collect()
    };
    let code = code.trim_matches('-').to_owned();
    if code.is_empty() || valid_code(&code).is_none() {
        "file".to_owned()
    } else {
        code
    }
}

fn free_code(tx: &Transaction<'_>, wanted: &str) -> Result<String, String> {
    let taken = |code: &str| -> Result<bool, String> {
        tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM files WHERE code = ?1)",
            [code],
            |r| r.get(0),
        )
        .map_err(fail)
    };
    if !taken(wanted)? {
        return Ok(wanted.to_owned());
    }
    for n in 2.. {
        let candidate = format!("{wanted}-{n}");
        if !taken(&candidate)? {
            return Ok(candidate);
        }
    }
    unreachable!()
}

pub(crate) fn file_code(tx: &Transaction<'_>, reference: &str) -> Result<Option<String>, String> {
    let reference = reference.trim().trim_start_matches("./");
    tx.query_row(
        "SELECT code FROM files WHERE code = ?1 OR path = ?2",
        params![reference.to_lowercase(), reference],
        |r| r.get(0),
    )
    .optional()
    .map_err(fail)
}

fn id_taken(tx: &Transaction<'_>, id: &str) -> Result<bool, String> {
    tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM items WHERE id = ?1) OR EXISTS(SELECT 1 FROM retired WHERE id = ?1)",
        [id],
        |r| r.get(0),
    )
    .map_err(fail)
}

fn item_exists(tx: &Transaction<'_>, id: &str) -> Result<bool, String> {
    tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM items WHERE id = ?1)",
        [id],
        |r| r.get(0),
    )
    .map_err(fail)
}

fn need_item(tx: &Transaction<'_>, id: &str) -> Result<String, String> {
    let id = id.trim().to_lowercase();
    if item_exists(tx, &id)? {
        Ok(id)
    } else {
        Err(format!("no item {id:?} on the map"))
    }
}

fn page_code(path: &str) -> bool {
    let extension = Path::new(path)
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    PAGE_CODE_EXTENSIONS.contains(&extension.as_str())
        || path.split('/').rev().skip(1).any(|part| {
            PAGE_CODE_FOLDERS.contains(&part) || part.ends_with("_files") || part == ".magnesium"
        })
}

fn relative_path(path: &str) -> Option<std::path::PathBuf> {
    if path.is_empty() || path.chars().count() > 256 || path.chars().any(char::is_control) {
        return None;
    }
    let relative = std::path::PathBuf::from(path);
    (!relative.is_absolute()
        && relative
            .components()
            .all(|component| matches!(component, std::path::Component::Normal(_))))
    .then_some(relative)
}

fn heading_parts(heading: &str) -> Vec<String> {
    heading
        .split(" > ")
        .map(|part| clean_text(part, MAX_TITLE))
        .filter(|part| !part.is_empty())
        .collect()
}

fn refresh_file(
    tx: &Transaction<'_>,
    source: &Source<'_>,
    code: &str,
    path: &str,
    report: &mut Report,
) -> Result<(), String> {
    let mapped: Option<String> = tx
        .query_row(
            "SELECT content_sha256 FROM files WHERE code = ?1",
            [code],
            |r| r.get(0),
        )
        .map_err(fail)?;
    if !source.index.is_file() {
        return Ok(());
    }
    let Some(relative) = relative_path(path) else {
        return Ok(());
    };
    let Some((row, sections)) =
        crate::retrieval::sections_at(source.index, &relative).map_err(fail)?
    else {
        return Ok(());
    };
    let now_readable =
        row.index_status == "indexed" && matches!(row.source_kind.as_str(), "text" | "pdf");
    if !now_readable || row.content_sha256.is_none() || row.content_sha256 == mapped {
        return Ok(());
    }
    let kind = if row.source_kind == "pdf" {
        "page"
    } else {
        "line"
    };
    tx.execute(
        "UPDATE files SET readable = 1, content_sha256 = ?2, anchor_kind = ?3 WHERE code = ?1",
        params![code, row.content_sha256, kind],
    )
    .map_err(fail)?;
    let earlier = extracted_paths(tx, code)?;
    let before: BTreeSet<String> = earlier.values().flatten().cloned().collect();
    let (made, kept) = sync_sections(
        tx,
        code,
        row.content_sha256.as_deref(),
        &sections.sections,
        source.now_ms,
        earlier,
    )?;
    renumber_file(tx, code)?;
    let kept: BTreeSet<String> = kept.into_iter().collect();
    let gone = before.difference(&kept).cloned().collect::<Vec<_>>();
    let note = if mapped.is_none() {
        "indexed since it was added: sections from the file's own headings".to_owned()
    } else {
        format!(
            "the file changed since it was mapped: {} sections kept their ids, {made} are new, {} are no longer in it. Read the items you added to it by eye again.",
            kept.len(),
            gone.len()
        )
    };
    let mut value = json!({"path": path, "code": code, "sections": made, "note": note});
    if !gone.is_empty() {
        value["no_longer_in_file"] = json!(gone);
    }
    report.files_added.push(value);
    Ok(())
}

pub(crate) fn add_file(
    tx: &Transaction<'_>,
    source: &Source<'_>,
    path: &str,
    code: Option<&str>,
    report: &mut Report,
) -> Result<String, String> {
    let path = path.trim().trim_start_matches("./").to_owned();
    if let Some(existing) = file_code(tx, &path)? {
        refresh_file(tx, source, &existing, &path, report)?;
        return Ok(existing);
    }
    let relative = relative_path(&path)
        .ok_or_else(|| format!("{path:?} is not a path inside this study folder"))?;
    let absolute = source.root.join(&relative);
    crate::workspace::reject_symlink_components(&absolute, source.root).map_err(fail)?;
    let found = if source.index.is_file() {
        crate::retrieval::sections_at(source.index, &relative).map_err(fail)?
    } else {
        None
    };
    if found.is_none() && !absolute.is_file() {
        return Err(format!("no file {path:?} in this study folder"));
    }
    let private = match &found {
        Some((row, _)) => matches!(
            row.exclusion_reason.as_deref(),
            Some(
                "sensitive"
                    | "sensitive_content"
                    | "sensitive_extracted"
                    | "magnesiumignore"
                    | "symlink"
                    | "private_export"
            )
        ),
        None => crate::retrieval::source_exclusion(source.root, &relative)
            .map_err(fail)?
            .is_some_and(|reason| {
                use crate::retrieval::ExclusionReason as Why;
                matches!(
                    reason,
                    Why::Sensitive(_)
                        | Why::Magnesiumignore
                        | Why::PrivateExport
                        | Why::Symlink
                        | Why::EscapesWorkspace
                        | Why::BuiltIn
                        | Why::NestedRepository
                )
            }),
    };
    if private {
        return Err(format!(
            "{path:?} is left out of reading for privacy or by the folder's ignore list, so Magnesium does not put it on the map"
        ));
    }
    let wanted = match code {
        Some(code) => valid_code(code).ok_or_else(|| {
            format!("code {code:?} must be up to 16 lowercase letters, digits or hyphens")
        })?,
        None => code_from_path(&path),
    };
    let code = free_code(tx, &wanted)?;
    let (sha, kind, readable, sections) = match &found {
        Some((row, sections)) => (
            row.content_sha256.clone(),
            (row.source_kind == "pdf")
                .then_some("page")
                .or((row.source_kind == "text").then_some("line")),
            row.index_status == "indexed" && matches!(row.source_kind.as_str(), "text" | "pdf"),
            sections.sections.clone(),
        ),
        None => (None, None, false, Vec::new()),
    };
    tx.execute(
        "INSERT INTO files(code, path, content_sha256, anchor_kind, readable, added_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![code, path, sha, kind, readable as i64, source.now_ms],
    )
    .map_err(fail)?;
    let count = insert_sections(tx, &code, sha.as_deref(), &sections, source.now_ms)?;
    let note = if !readable {
        "the runtime cannot read this file as text: read it by eye and add its items"
    } else if sections.is_empty() {
        "the runtime found no section titles: read it by eye and add its items"
    } else {
        "sections from the file's own headings"
    };
    report.files_added.push(json!({
        "path": path,
        "code": code,
        "sections": count,
        "note": note,
    }));
    Ok(code)
}

fn section_paths(sections: &[crate::retrieval::SectionFact]) -> Vec<Vec<String>> {
    let mut paths: Vec<Vec<String>> = sections.iter().map(|s| heading_parts(&s.heading)).collect();
    let shared_root = paths.len() > 1
        && paths.iter().all(|p| p.len() > 1)
        && paths.windows(2).all(|pair| pair[0][0] == pair[1][0]);
    if shared_root {
        for parts in &mut paths {
            parts.remove(0);
        }
    }
    paths
}

pub(crate) fn insert_sections(
    tx: &Transaction<'_>,
    code: &str,
    sha: Option<&str>,
    sections: &[crate::retrieval::SectionFact],
    now_ms: i64,
) -> Result<usize, String> {
    let (made, _) = sync_sections(tx, code, sha, sections, now_ms, BTreeMap::new())?;
    Ok(made)
}

fn sync_sections(
    tx: &Transaction<'_>,
    code: &str,
    sha: Option<&str>,
    sections: &[crate::retrieval::SectionFact],
    now_ms: i64,
    mut reuse: BTreeMap<Vec<String>, Vec<String>>,
) -> Result<(usize, Vec<String>), String> {
    let paths = section_paths(sections);
    let mut open: Vec<(String, String)> = Vec::new();
    let mut spans: BTreeMap<String, (u32, u32)> = BTreeMap::new();
    let mut position = 0i64;
    let mut next = 0u32;
    let mut made = BTreeSet::new();
    let mut kept = Vec::new();
    for (section, parts) in sections.iter().zip(&paths) {
        let shared = open
            .iter()
            .zip(parts)
            .take_while(|((title, _), part)| title == *part)
            .count();
        open.truncate(shared);
        for part in &parts[shared..] {
            position += 1;
            let parent = open.last().map(|(_, id)| id.clone());
            let mut key: Vec<String> = open.iter().map(|(title, _)| title.clone()).collect();
            key.push(part.clone());
            let earlier = reuse.get_mut(&key).and_then(|ids| {
                if ids.is_empty() {
                    None
                } else {
                    Some(ids.remove(0))
                }
            });
            let id = match earlier {
                Some(id) => {
                    tx.execute(
                        "UPDATE items SET parent = ?2, position = ?3, content_sha256 = ?4 WHERE id = ?1",
                        params![id, parent, position, sha],
                    )
                    .map_err(fail)?;
                    kept.push(id.clone());
                    id
                }
                None => {
                    let id = loop {
                        next += 1;
                        let candidate = format!("{code}.{next}");
                        if !id_taken(tx, &candidate)? {
                            break candidate;
                        }
                    };
                    tx.execute(
                        "INSERT INTO items(id, file, parent, kind, origin, title, anchor_start, anchor_end, position, content_sha256, added_ms)
                         VALUES (?1, ?2, ?3, 'section', 'extracted', ?4, ?5, ?6, ?7, ?8, ?9)",
                        params![id, code, parent, part, section.start, section.end, position, sha, now_ms],
                    )
                    .map_err(fail)?;
                    made.insert(id.clone());
                    id
                }
            };
            open.push((part.clone(), id));
        }
        for (_, id) in &open {
            let span = spans
                .entry(id.clone())
                .or_insert((section.start, section.end));
            span.0 = span.0.min(section.start);
            span.1 = span.1.max(section.end);
        }
    }
    for (id, (start, end)) in &spans {
        tx.execute(
            "UPDATE items SET anchor_start = ?2, anchor_end = ?3 WHERE id = ?1",
            params![id, start, end],
        )
        .map_err(fail)?;
    }
    for id in reuse.values().flatten() {
        position += 1;
        tx.execute(
            "UPDATE items SET position = ?2 WHERE id = ?1",
            params![id, position],
        )
        .map_err(fail)?;
    }
    super::headings::become_items(tx, Some(code), Some(&made))?;
    Ok((made.len(), kept))
}

fn extracted_paths(
    tx: &Transaction<'_>,
    code: &str,
) -> Result<BTreeMap<Vec<String>, Vec<String>>, String> {
    let rows = {
        let mut statement = tx
            .prepare("SELECT id, parent, title FROM items WHERE file = ?1 AND origin = 'extracted' ORDER BY position, id")
            .map_err(fail)?;
        statement
            .query_map([code], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })
            .map_err(fail)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(fail)?
    };
    let by_id: BTreeMap<&str, (&Option<String>, &str)> = rows
        .iter()
        .map(|(id, parent, title)| (id.as_str(), (parent, title.as_str())))
        .collect();
    let mut paths: BTreeMap<Vec<String>, Vec<String>> = BTreeMap::new();
    for (id, _, _) in &rows {
        let mut chain = Vec::new();
        let mut at = Some(id.as_str());
        while let Some(current) = at {
            let Some((parent, title)) = by_id.get(current) else {
                break;
            };
            chain.push((*title).to_owned());
            at = parent.as_deref();
            if chain.len() > 32 {
                break;
            }
        }
        chain.reverse();
        paths.entry(chain).or_default().push(id.clone());
    }
    Ok(paths)
}

fn renumber_file(tx: &Transaction<'_>, code: &str) -> Result<(), String> {
    let rows = {
        let mut statement = tx
            .prepare("SELECT id, parent, origin = 'extracted', position FROM items WHERE file = ?1")
            .map_err(fail)?;
        statement
            .query_map([code], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, bool>(2)?,
                    r.get::<_, i64>(3)?,
                ))
            })
            .map_err(fail)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(fail)?
    };
    let ids: BTreeSet<&str> = rows.iter().map(|(id, ..)| id.as_str()).collect();
    let mut children: BTreeMap<Option<&str>, Vec<(bool, i64, &str)>> = BTreeMap::new();
    for (id, parent, extracted, position) in &rows {
        let parent = parent.as_deref().filter(|p| ids.contains(p));
        children
            .entry(parent)
            .or_default()
            .push((!*extracted, *position, id.as_str()));
    }
    for list in children.values_mut() {
        list.sort();
    }
    let mut order = Vec::new();
    let mut stack: Vec<&str> = children
        .get(&None)
        .map(|l| l.iter().rev().map(|(_, _, id)| *id).collect())
        .unwrap_or_default();
    while let Some(id) = stack.pop() {
        order.push(id.to_owned());
        if let Some(list) = children.get(&Some(id)) {
            stack.extend(list.iter().rev().map(|(_, _, id)| *id));
        }
    }
    for (n, id) in order.iter().enumerate() {
        tx.execute(
            "UPDATE items SET position = ?2 WHERE id = ?1",
            params![id, (n + 1) as i64],
        )
        .map_err(fail)?;
    }
    Ok(())
}

pub(crate) fn add_folder(
    tx: &Transaction<'_>,
    source: &Source<'_>,
    folder: &str,
    report: &mut Report,
) -> Result<Vec<String>, String> {
    let prefix = folder
        .trim()
        .trim_start_matches("./")
        .trim_end_matches('/')
        .to_owned()
        + "/";
    let files = if source.index.is_file() {
        crate::retrieval::indexed_files(source.index).map_err(fail)?
    } else {
        Vec::new()
    };
    let mut codes = Vec::new();
    for file in files.iter().filter(|f| f.path.starts_with(&prefix)) {
        if page_code(&file.path)
            || matches!(
                file.exclusion_reason.as_deref(),
                Some(
                    "sensitive"
                        | "sensitive_content"
                        | "sensitive_extracted"
                        | "magnesiumignore"
                        | "symlink"
                )
            )
        {
            continue;
        }
        codes.push(add_file(tx, source, &file.path, None, report)?);
    }
    if codes.is_empty() {
        report
            .warnings
            .push(format!("no files under {prefix} in the index yet"));
    }
    Ok(codes)
}

fn next_child(tx: &Transaction<'_>, base: &str) -> Result<String, String> {
    let prefix = format!("{base}.");
    let mut statement = tx
        .prepare("SELECT id FROM items WHERE id LIKE ?1 || '%' UNION SELECT id FROM retired WHERE id LIKE ?1 || '%'")
        .map_err(fail)?;
    let highest = statement
        .query_map([&prefix], |r| r.get::<_, String>(0))
        .map_err(fail)?
        .filter_map(Result::ok)
        .filter_map(|id| {
            id.strip_prefix(&prefix)
                .and_then(|rest| rest.parse::<u32>().ok())
        })
        .max()
        .unwrap_or(0);
    let mut n = highest + 1;
    loop {
        let id = format!("{base}.{n}");
        if !id_taken(tx, &id)? {
            return Ok(id);
        }
        n += 1;
    }
}

fn next_position(
    tx: &Transaction<'_>,
    file: Option<&str>,
    parent: Option<&str>,
) -> Result<i64, String> {
    let after_parent: Option<i64> = match parent {
        Some(parent) => {
            let (own, last_child): (i64, Option<i64>) = tx
                .query_row(
                    "WITH RECURSIVE under(id) AS (SELECT id FROM items WHERE parent = ?1
                       UNION SELECT items.id FROM items JOIN under ON items.parent = under.id)
                     SELECT (SELECT position FROM items WHERE id = ?1),
                            (SELECT max(position) FROM items WHERE id IN (SELECT id FROM under))",
                    [parent],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .map_err(fail)?;
            Some(last_child.unwrap_or(own))
        }
        None => None,
    };
    match (after_parent, file) {
        (Some(after), Some(file)) => {
            tx.execute(
                "UPDATE items SET position = position + 1 WHERE file = ?1 AND position > ?2",
                params![file, after],
            )
            .map_err(fail)?;
            Ok(after + 1)
        }
        (Some(after), None) => {
            tx.execute(
                "UPDATE items SET position = position + 1 WHERE file IS NULL AND position > ?1",
                [after],
            )
            .map_err(fail)?;
            Ok(after + 1)
        }
        (None, Some(file)) => tx
            .query_row(
                "SELECT coalesce(max(position), 0) + 1 FROM items WHERE file = ?1",
                [file],
                |r| r.get(0),
            )
            .map_err(fail),
        (None, None) => tx
            .query_row(
                "SELECT coalesce(max(position), 0) + 1 FROM items WHERE file IS NULL",
                [],
                |r| r.get(0),
            )
            .map_err(fail),
    }
}

fn origin_for(item: &ItemWrite, kind: ItemKind, has_file: bool) -> Result<&'static str, String> {
    match item.origin.as_deref().map(str::trim) {
        Some("read") => Ok("read"),
        Some("outline") => Ok("outline"),
        Some("written") => Ok("written"),
        Some("lesson") => Ok("lesson"),
        Some("foundation") => Ok(if has_file { "read" } else { "lesson" }),
        Some(other) => Err(format!(
            "origin {other:?} is not one of read, outline, written, lesson"
        )),
        None if kind == ItemKind::Task => Ok("written"),
        None if has_file => Ok("read"),
        None if kind == ItemKind::Foundation => Ok("lesson"),
        None => Ok("outline"),
    }
}

const FORM_NEEDS_ITS_IDEA: &str = "a form needs parent: the idea it is one way of asking";

fn add_item(
    tx: &Transaction<'_>,
    source: &Source<'_>,
    item: &ItemWrite,
    report: &mut Report,
) -> Result<String, String> {
    let kind = item
        .kind
        .ok_or("a new item needs kind: section, idea, form, bridge, exercise, question, example, reading, foundation or task")?;
    let title = item
        .title
        .as_deref()
        .map(|t| clean_text(t, MAX_TITLE))
        .filter(|t| !t.is_empty())
        .ok_or("a new item needs a title")?;
    let parent = item
        .parent
        .as_deref()
        .map(|p| need_item(tx, p))
        .transpose()?;
    if kind == ItemKind::Form && parent.is_none() {
        return Err(FORM_NEEDS_ITS_IDEA.into());
    }
    let mut file = match item.file.as_deref() {
        Some(reference) => Some(match file_code(tx, reference)? {
            Some(code) => code,
            None => add_file(tx, source, reference, None, report)?,
        }),
        None => None,
    };
    if file.is_none()
        && let Some(parent) = &parent
    {
        file = tx
            .query_row("SELECT file FROM items WHERE id = ?1", [parent], |r| {
                r.get(0)
            })
            .map_err(fail)?;
    }
    let origin = origin_for(item, kind, file.is_some())?;
    let base = match (&parent, &file) {
        (Some(parent), _) => parent.clone(),
        (None, Some(code)) => code.clone(),
        (None, None) => match (kind, origin) {
            (ItemKind::Task, _) | (_, "written") => "task".to_owned(),
            (ItemKind::Foundation, _) => "found".to_owned(),
            (ItemKind::Bridge, _) => "bridge".to_owned(),
            (_, "lesson") => "lesson".to_owned(),
            _ => "outline".to_owned(),
        },
    };
    let reference = item.r#ref.as_deref().map(valid_ref).transpose()?;
    let id = match reference.as_deref() {
        Some(reference) => {
            let id = format!("{base}.{reference}");
            if item_exists(tx, &id)? {
                return Err(format!(
                    "item {id:?} is already on the map; give its id to change it"
                ));
            }
            if id_taken(tx, &id)? {
                return Err(format!(
                    "item {id:?} was on the map before and was removed; its answers stay with it, so give the new item another ref"
                ));
            }
            id
        }
        None => next_child(tx, &base)?,
    };
    let sha: Option<String> = match &file {
        Some(code) => tx
            .query_row(
                "SELECT content_sha256 FROM files WHERE code = ?1",
                [code],
                |r| r.get(0),
            )
            .map_err(fail)?,
        None => None,
    };
    let position = next_position(tx, file.as_deref(), parent.as_deref())?;
    let note = item
        .note
        .as_deref()
        .map(|n| clean_text(n, MAX_NOTE))
        .filter(|n| !n.is_empty());
    let (start, end) = anchors(item.anchor_start, item.anchor_end)?;
    let marks = paper_marks(item.marks, kind.as_str())?;
    tx.execute(
        "INSERT INTO items(id, file, parent, kind, origin, title, ref, knowledge_type, note, anchor_start, anchor_end, position, content_sha256, added_ms, marks)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
        params![id, file, parent, kind.as_str(), origin, title, reference, item.knowledge_type.map(|k| k.as_str()), note, start, end, position, sha, source.now_ms, marks],
    )
    .map_err(fail)?;
    report.items_added.push(json!({"id": id, "title": title}));
    Ok(id)
}

fn paper_marks(marks: Option<f64>, kind: &str) -> Result<Option<f64>, String> {
    match marks {
        None => Ok(None),
        Some(_) if kind != "question" => {
            Err("marks are for a question of an earlier test: kind question".into())
        }
        Some(marks) if !marks.is_finite() || marks < 0.0 => {
            Err("marks must be zero or more".into())
        }
        Some(marks) => Ok(Some(marks)),
    }
}

fn anchors(start: Option<u32>, end: Option<u32>) -> Result<(Option<u32>, Option<u32>), String> {
    match (start, end) {
        (Some(0), _) => Err("anchor_start counts from 1".into()),
        (Some(start), Some(end)) if end < start => Err("anchor_end is before anchor_start".into()),
        (None, Some(_)) => Err("anchor_end needs anchor_start".into()),
        (start, end) => Ok((start, end.or(start))),
    }
}

fn on_the_record(root: &Path, sql: &str, id: &str) -> Result<Option<String>, String> {
    let store = root
        .join(crate::workspace::CONTROL_DIR)
        .join(crate::record::store::STORE_FILE);
    if !store.is_file() {
        return Ok(None);
    }
    let Ok(conn) =
        rusqlite::Connection::open_with_flags(&store, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
    else {
        return Ok(None);
    };
    crate::record::store::refuse_later(&conn)?;
    Ok(conn
        .query_row(sql, [id], |r| r.get(0))
        .optional()
        .ok()
        .flatten())
}

fn has_answers(root: &Path, id: &str) -> Result<bool, String> {
    Ok(on_the_record(root, "SELECT item FROM answer_items WHERE item = ?1", id)?.is_some())
}

fn answered_as(root: &Path, id: &str) -> Result<Option<String>, String> {
    on_the_record(
        root,
        "SELECT item FROM answer_items WHERE lower(item) = ?1
         UNION ALL SELECT ref FROM answers WHERE lower(ref) = ?1
         UNION ALL SELECT k.ref FROM tasks k JOIN answers a ON a.task_no = k.task_no
                    WHERE lower(k.ref) = ?1
         LIMIT 1",
        id,
    )
}

fn change_item(
    tx: &Transaction<'_>,
    source: &Source<'_>,
    id: &str,
    item: &ItemWrite,
) -> Result<(), String> {
    let id = need_item(tx, id)?;
    if let Some(title) = item.title.as_deref().map(|t| clean_text(t, MAX_TITLE)) {
        let (current, origin): (String, String) = tx
            .query_row(
                "SELECT title, origin FROM items WHERE id = ?1",
                [&id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(fail)?;
        if !title.is_empty() && title != current {
            if origin == "extracted" {
                return Err(format!(
                    "{id} takes its title from the file's own heading; add an item inside it instead"
                ));
            }
            if has_answers(source.root, &id)? {
                return Err(format!(
                    "{id} already has answers recorded against it, so its title stays; add a new item for the new meaning"
                ));
            }
        }
    }
    if let Some(kind) = item.kind {
        tx.execute(
            "UPDATE items SET kind = ?2 WHERE id = ?1",
            params![id, kind.as_str()],
        )
        .map_err(fail)?;
    }
    if let Some(knowledge) = item.knowledge_type {
        tx.execute(
            "UPDATE items SET knowledge_type = ?2 WHERE id = ?1",
            params![id, knowledge.as_str()],
        )
        .map_err(fail)?;
    }
    if let Some(title) = item
        .title
        .as_deref()
        .map(|t| clean_text(t, MAX_TITLE))
        .filter(|t| !t.is_empty())
    {
        tx.execute(
            "UPDATE items SET title = ?2 WHERE id = ?1",
            params![id, title],
        )
        .map_err(fail)?;
    }
    if let Some(note) = item.note.as_deref() {
        let note = clean_text(note, MAX_NOTE);
        tx.execute(
            "UPDATE items SET note = ?2 WHERE id = ?1",
            params![id, (!note.is_empty()).then_some(note)],
        )
        .map_err(fail)?;
    }
    if item.marks.is_some() {
        let kind: String = tx
            .query_row("SELECT kind FROM items WHERE id = ?1", [&id], |r| r.get(0))
            .map_err(fail)?;
        tx.execute(
            "UPDATE items SET marks = ?2 WHERE id = ?1",
            params![id, paper_marks(item.marks, &kind)?],
        )
        .map_err(fail)?;
    }
    if item.anchor_start.is_some() || item.anchor_end.is_some() {
        let (start, end) = anchors(item.anchor_start, item.anchor_end)?;
        tx.execute(
            "UPDATE items SET anchor_start = ?2, anchor_end = ?3 WHERE id = ?1",
            params![id, start, end],
        )
        .map_err(fail)?;
    }
    if let Some(parent) = item.parent.as_deref() {
        let parent = need_item(tx, parent)?;
        let cycle: bool = tx
            .query_row(
                "WITH RECURSIVE up(id) AS (SELECT ?2 UNION SELECT items.parent FROM items JOIN up ON items.id = up.id WHERE items.parent IS NOT NULL)
                 SELECT EXISTS(SELECT 1 FROM up WHERE id = ?1)",
                params![id, parent],
                |r| r.get(0),
            )
            .map_err(fail)?;
        if cycle {
            return Err(format!("{parent} is inside {id}, so it cannot hold it"));
        }
        tx.execute(
            "UPDATE items SET parent = ?2 WHERE id = ?1",
            params![id, parent],
        )
        .map_err(fail)?;
    }
    let alone: bool = tx
        .query_row(
            "SELECT kind = 'form' AND parent IS NULL FROM items WHERE id = ?1",
            [&id],
            |r| r.get(0),
        )
        .map_err(fail)?;
    if alone {
        return Err(FORM_NEEDS_ITS_IDEA.into());
    }
    Ok(())
}

fn link(
    tx: &Transaction<'_>,
    write: &LinkWrite,
    add: bool,
    report: &mut Report,
) -> Result<(), String> {
    let item = need_item(tx, &write.item)?;
    for used in &write.uses {
        let used = need_item(tx, used)?;
        if used == item {
            continue;
        }
        let changed = if add {
            tx.execute(
                "INSERT OR IGNORE INTO uses(item, uses, origin) VALUES (?1, ?2, 'plan')",
                params![item, used],
            )
        } else {
            tx.execute(
                "DELETE FROM uses WHERE item = ?1 AND uses = ?2",
                params![item, used],
            )
        }
        .map_err(fail)?;
        if add {
            report.links_added += changed;
        } else {
            report.links_removed += changed;
        }
    }
    for other in &write.confusable_with {
        let other = need_item(tx, other)?;
        if other == item {
            continue;
        }
        let (a, b) = if item < other {
            (&item, &other)
        } else {
            (&other, &item)
        };
        let changed = if add {
            tx.execute(
                "INSERT OR IGNORE INTO confusable_with(a, b) VALUES (?1, ?2)",
                params![a, b],
            )
        } else {
            tx.execute(
                "DELETE FROM confusable_with WHERE a = ?1 AND b = ?2",
                params![a, b],
            )
        }
        .map_err(fail)?;
        if add {
            report.confusable_added += changed;
        } else {
            report.confusable_removed += changed;
        }
    }
    Ok(())
}

fn set_facts(
    tx: &Transaction<'_>,
    slug: &TargetSlug,
    facts: &TargetFacts,
    now: i64,
) -> Result<(), String> {
    let exists: bool = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM targets WHERE slug = ?1)",
            [slug],
            |r| r.get(0),
        )
        .map_err(fail)?;
    if !exists {
        let label = facts
            .label
            .as_deref()
            .map(|l| clean_text(l, MAX_TITLE))
            .filter(|l| !l.is_empty())
            .unwrap_or_else(|| slug.to_string());
        tx.execute(
            "INSERT INTO targets(slug, label, updated_ms) VALUES (?1, ?2, ?3)",
            params![slug, label, now],
        )
        .map_err(fail)?;
    }
    let text = |value: &Option<String>| value.as_deref().map(|v| clean_text(v, MAX_NOTE));
    if let Some(label) = text(&facts.label).filter(|l| !l.is_empty()) {
        tx.execute(
            "UPDATE targets SET label = ?2 WHERE slug = ?1",
            params![slug, label],
        )
        .map_err(fail)?;
    }
    if let Some(at) = text(&facts.at) {
        if !at.is_empty()
            && chrono::NaiveDate::parse_from_str(at.get(..10).unwrap_or(""), "%Y-%m-%d").is_err()
        {
            return Err(format!("at {at:?} must start with the date as YYYY-MM-DD"));
        }
        tx.execute(
            "UPDATE targets SET at = ?2 WHERE slug = ?1",
            params![slug, (!at.is_empty()).then_some(at)],
        )
        .map_err(fail)?;
    }
    if let Some(hours) = facts.hours {
        if !hours.is_finite() || hours < 0.0 {
            return Err("hours must be a positive number".into());
        }
        if facts
            .hours_said
            .as_deref()
            .is_none_or(|said| said.trim().is_empty())
        {
            return Err("hours come only from the learner: quote their words about the time they have in hours_said, such as \"about two hours a night\". When they gave none, leave hours out: read gives hours_default, one hour a day, and time_check holds the plan to it. An assumption is not their words.".into());
        }
        tx.execute(
            "UPDATE targets SET hours = ?2 WHERE slug = ?1",
            params![slug, hours],
        )
        .map_err(fail)?;
    }
    if let Some(minutes) = facts.length_minutes {
        tx.execute(
            "UPDATE targets SET length_minutes = ?2 WHERE slug = ?1",
            params![slug, minutes],
        )
        .map_err(fail)?;
    }
    if let Some(aids) = text(&facts.aids) {
        tx.execute(
            "UPDATE targets SET aids = ?2 WHERE slug = ?1",
            params![slug, aids],
        )
        .map_err(fail)?;
    }
    if let Some(goal) = text(&facts.goal) {
        tx.execute(
            "UPDATE targets SET goal = ?2 WHERE slug = ?1",
            params![slug, goal],
        )
        .map_err(fail)?;
    }
    if let Some(words) = &facts.words {
        let words = words
            .iter()
            .map(|q| json!({"quote": clean_text(&q.quote, 1200), "source": q.source.as_deref().map(|s| clean_text(s, MAX_TITLE)), "date": q.date.as_deref().map(|d| clean_text(d, 40))}))
            .collect::<Vec<_>>();
        tx.execute(
            "UPDATE targets SET words = ?2 WHERE slug = ?1",
            params![slug, Value::from(words).to_string()],
        )
        .map_err(fail)?;
    }
    if let Some(sessions) = &facts.sessions {
        let lines = sessions
            .iter()
            .map(|s| clean_text(s, MAX_NOTE))
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>();
        tx.execute(
            "UPDATE targets SET sessions = ?2 WHERE slug = ?1",
            params![slug, json!(lines).to_string()],
        )
        .map_err(fail)?;
    }
    if let Some(rule) = text(&facts.study_rule).filter(|rule| !rule.is_empty()) {
        tx.execute(
            "INSERT INTO study_rules(target, rule, at_ms)
             SELECT ?1, ?2, ?3 WHERE NOT EXISTS(
               SELECT 1 FROM study_rules WHERE target = ?1 AND rule = ?2)",
            params![slug, rule, now],
        )
        .map_err(fail)?;
    }
    tx.execute(
        "UPDATE targets SET updated_ms = ?2 WHERE slug = ?1",
        params![slug, now],
    )
    .map_err(fail)?;
    Ok(())
}

fn need_target(tx: &Transaction<'_>, slug: &TargetSlug) -> Result<(), String> {
    let exists: bool = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM targets WHERE slug = ?1)",
            [slug],
            |r| r.get(0),
        )
        .map_err(fail)?;
    if exists {
        return Ok(());
    }
    tx.execute(
        "INSERT INTO targets(slug, label, updated_ms) VALUES (?1, ?1, 0)",
        [slug],
    )
    .map_err(fail)?;
    Ok(())
}

fn scope_refs(
    tx: &Transaction<'_>,
    source: &Source<'_>,
    reference: &str,
    report: &mut Report,
) -> Result<Vec<String>, String> {
    let reference = reference.trim();
    if reference.ends_with('/') {
        return add_folder(tx, source, reference, report);
    }
    let lowered = reference.to_lowercase();
    if item_exists(tx, &lowered)? {
        return Ok(vec![lowered]);
    }
    if let Some(code) = file_code(tx, reference)? {
        return Ok(vec![code]);
    }
    if reference.contains('/') || reference.contains('.') && source.root.join(reference).is_file() {
        return Ok(vec![add_file(tx, source, reference, None, report)?]);
    }
    Err(format!(
        "{reference:?} is not an item id, a file on the map, a file path or a folder ending in /"
    ))
}

fn sectioned_copy(
    tx: &Transaction<'_>,
    source: &Source<'_>,
    code: &str,
) -> Result<Option<(String, String)>, String> {
    if !source.index.is_file() {
        return Ok(None);
    }
    let Some(path) = tx
        .query_row("SELECT path FROM files WHERE code = ?1", [code], |r| {
            r.get::<_, String>(0)
        })
        .optional()
        .map_err(fail)?
    else {
        return Ok(None);
    };
    let sectioned: bool = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM items WHERE file = ?1 AND origin = 'extracted')",
            [code],
            |r| r.get(0),
        )
        .map_err(fail)?;
    if sectioned {
        return Ok(None);
    }
    let here = Path::new(&path);
    let (Some(folder), Some(stem)) = (here.parent(), here.file_stem()) else {
        return Ok(None);
    };
    let Ok(entries) = std::fs::read_dir(source.root.join(folder)) else {
        return Ok(None);
    };
    let mut names = entries
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| Path::new(name).file_stem() == Some(stem) && folder.join(name) != here)
        .collect::<Vec<_>>();
    names.sort();
    for name in names {
        let relative = folder.join(&name);
        let found = crate::retrieval::sections_at(source.index, &relative).map_err(fail)?;
        if found.is_some_and(|(row, sections)| {
            row.exclusion_reason.is_none() && !sections.sections.is_empty()
        }) {
            return Ok(Some((relative.to_string_lossy().into_owned(), path)));
        }
    }
    Ok(None)
}

fn apply_scope(
    tx: &Transaction<'_>,
    source: &Source<'_>,
    slug: &TargetSlug,
    rows: &[ScopeWrite],
    report: &mut Report,
) -> Result<(), String> {
    need_target(tx, slug)?;
    let mut position: i64 = tx
        .query_row(
            "SELECT coalesce(max(position), 0) FROM scope WHERE target = ?1",
            [slug],
            |r| r.get(0),
        )
        .map_err(fail)?;
    for row in rows {
        let refs = scope_refs(tx, source, &row.r#ref, report)?;
        for reference in refs {
            match row.state {
                ScopeState::In => {
                    let reference = match sectioned_copy(tx, source, &reference)? {
                        Some((copy, original)) => {
                            let code = add_file(tx, source, &copy, None, report)?;
                            report.warnings.push(format!(
                                "{original} has no section titles the runtime could read, and {copy} beside it does: {copy} is in scope in its place"
                            ));
                            code
                        }
                        None => reference,
                    };
                    position += 1;
                    tx.execute(
                        "INSERT INTO scope(target, ref, state, position) VALUES (?1, ?2, 'in', ?3)
                         ON CONFLICT(target, ref) DO UPDATE SET state = 'in', position = excluded.position, reason = NULL, confirmed = 0",
                        params![slug, reference, position],
                    )
                    .map_err(fail)?;
                }
                ScopeState::Cut => {
                    let reason = row
                        .reason
                        .as_deref()
                        .map(|r| clean_text(r, MAX_NOTE))
                        .filter(|r| !r.is_empty())
                        .ok_or("a cut needs reason: what is cut, by its content, and why")?;
                    position += 1;
                    tx.execute(
                        "INSERT INTO scope(target, ref, state, position, reason, confirmed) VALUES (?1, ?2, 'cut', ?3, ?4, ?5)
                         ON CONFLICT(target, ref) DO UPDATE SET state = 'cut', reason = excluded.reason, confirmed = excluded.confirmed",
                        params![slug, reference, position, reason, row.confirmed.unwrap_or(false) as i64],
                    )
                    .map_err(fail)?;
                }
                ScopeState::Confirm => {
                    let changed = tx
                        .execute(
                            "UPDATE scope SET confirmed = 1 WHERE target = ?1 AND ref = ?2 AND state = 'cut'",
                            params![slug, reference],
                        )
                        .map_err(fail)?;
                    if changed == 0 {
                        return Err(format!("{reference} has no cut to confirm for {slug}"));
                    }
                }
                ScopeState::Clear => {
                    tx.execute(
                        "DELETE FROM scope WHERE target = ?1 AND ref = ?2",
                        params![slug, reference],
                    )
                    .map_err(fail)?;
                }
            }
            report.scope_rows += 1;
        }
    }
    Ok(())
}

fn ids(tx: &Transaction<'_>, list: &[String]) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for id in list {
        let id = need_item(tx, id)?;
        if !out.contains(&id) {
            out.push(id);
        }
    }
    Ok(out)
}

fn valid_day(text: &str) -> Result<String, String> {
    let text = text.trim();
    chrono::NaiveDate::parse_from_str(text.get(..10).unwrap_or(""), "%Y-%m-%d")
        .map(|d| d.to_string())
        .map_err(|_| format!("done {text:?} must be a date as YYYY-MM-DD"))
}

fn stamp_schedule(tx: &Transaction<'_>, slug: &TargetSlug, now_ms: i64) -> Result<(), String> {
    tx.execute(
        "DELETE FROM planned WHERE target = ?1 AND task NOT IN
           (SELECT t.value FROM blocks b, json_each(b.tasks) t WHERE b.target = ?1)",
        [slug],
    )
    .map_err(fail)?;
    tx.execute(
        "INSERT OR IGNORE INTO planned(target, task, planned_ms)
         SELECT b.target, t.value, ?2 FROM blocks b, json_each(b.tasks) t WHERE b.target = ?1",
        params![slug, now_ms],
    )
    .map_err(fail)?;
    tx.execute(
        "INSERT INTO schedules(target, written_ms, replan_asked_ms) VALUES (?1, ?2, NULL)
         ON CONFLICT(target) DO UPDATE SET written_ms = excluded.written_ms, replan_asked_ms = NULL",
        params![slug, now_ms],
    )
    .map_err(fail)?;
    Ok(())
}

fn set_blocks(
    tx: &Transaction<'_>,
    slug: &TargetSlug,
    blocks: &[BlockWrite],
    now_ms: i64,
    report: &mut Report,
) -> Result<(), String> {
    need_target(tx, slug)?;
    let earlier = {
        let mut statement = tx
            .prepare("SELECT title, tasks, done, spent FROM blocks WHERE target = ?1 AND done IS NOT NULL")
            .map_err(fail)?;
        statement
            .query_map([slug], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    serde_json::from_str::<Vec<String>>(&r.get::<_, String>(1)?)
                        .unwrap_or_default(),
                    r.get::<_, String>(2)?,
                    r.get::<_, Option<i64>>(3)?,
                ))
            })
            .map_err(fail)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(fail)?
    };
    let mut kept = vec![false; earlier.len()];
    tx.execute("DELETE FROM blocks WHERE target = ?1", [slug])
        .map_err(fail)?;
    for (n, block) in blocks.iter().enumerate() {
        let title = clean_text(&block.title, MAX_TITLE);
        if title.is_empty() {
            return Err(format!("block {} needs a title", n + 1));
        }
        let opens = block.opens_with.as_deref().map(|o| clean_text(o, 40));
        if let Some(opens) = &opens
            && !matches!(
                opens.as_str(),
                "test" | "worked" | "question" | "teach" | "paper"
            )
        {
            return Err(format!(
                "opens_with {opens:?} is not one of test, worked, question, teach, paper"
            ));
        }
        let tasks = ids(tx, &block.tasks)?;
        if !block.takes.is_empty() && block.takes.len() != block.tasks.len() {
            return Err(format!(
                "block {} has {} tasks and {} takes: give one number of minutes for each task, in the same order",
                n + 1,
                block.tasks.len(),
                block.takes.len()
            ));
        }
        for (task, minutes) in block.tasks.iter().zip(&block.takes) {
            tx.execute(
                "INSERT INTO takes(task, minutes) VALUES (?1, ?2)
                 ON CONFLICT(task) DO UPDATE SET minutes = excluded.minutes",
                params![need_item(tx, task)?, (*minutes).max(1)],
            )
            .map_err(fail)?;
        }
        let mut done = block.done.as_deref().map(valid_day).transpose()?;
        let mut spent = block.spent.map(i64::from);
        if done.is_none()
            && let Some(at) =
                earlier
                    .iter()
                    .enumerate()
                    .position(|(at, (old_title, old_tasks, _, _))| {
                        !kept[at]
                            && (old_title.eq_ignore_ascii_case(&title)
                                || (!old_tasks.is_empty() && *old_tasks == tasks))
                    })
        {
            kept[at] = true;
            done = Some(earlier[at].2.clone());
            spent = spent.or(earlier[at].3);
        }
        tx.execute(
            "INSERT INTO blocks(target, n, title, sections, tasks, minutes, opens_with, note, done, spent)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                slug,
                (n + 1) as i64,
                title,
                json!(ids(tx, &block.sections)?).to_string(),
                json!(tasks).to_string(),
                block.minutes,
                opens,
                block.note.as_deref().map(|n| clean_text(n, MAX_NOTE)),
                done,
                spent,
            ],
        )
        .map_err(fail)?;
    }
    tx.execute(
        "DELETE FROM rolled WHERE target = ?1 AND task NOT IN
           (SELECT t.value FROM blocks b, json_each(b.tasks) t
             WHERE b.target = ?1 AND b.done IS NULL)",
        [slug],
    )
    .map_err(fail)?;
    for (at, (title, _, done, _)) in earlier.iter().enumerate() {
        if !kept[at] {
            report.warnings.push(format!(
                "the block \"{title}\", done {done}, is not in the new schedule; its work stays in the record"
            ));
        }
    }
    stamp_schedule(tx, slug, now_ms)
}

fn roll_forward(
    tx: &Transaction<'_>,
    source: &Source<'_>,
    slug: &TargetSlug,
    n: i64,
    never_answered: bool,
    report: &mut Report,
) -> Result<(), String> {
    let map = Map::load(tx)?;
    let blocks = map.blocks.get(&**slug).map(Vec::as_slice).unwrap_or(&[]);
    let Some((closed, done)) = blocks
        .iter()
        .find(|b| b.n == n)
        .and_then(|b| Some((b, b.done.clone()?)))
    else {
        return Ok(());
    };
    let open = blocks.iter().filter(|b| b.done.is_none());
    let owed = facts::still_owed(&map, slug, closed, &source.marks)
        .into_iter()
        .filter(|task| {
            !never_answered
                || (facts::answered_at(&map, &source.marks, task).is_none()
                    && (open.clone().any(|b| b.tasks.contains(task))
                        || !facts::asked_by_others(&map, slug, &source.marks, task)))
        })
        .collect::<Vec<_>>();
    if owed.is_empty() {
        return Ok(());
    }
    let moving = owed
        .iter()
        .filter(|task| !open.clone().any(|b| b.tasks.contains(task)))
        .cloned()
        .collect::<Vec<_>>();
    let minutes = closed.minutes.map(|minutes| {
        (minutes as f64 * moving.len() as f64 / closed.tasks.len() as f64).round() as i64
    });
    let kept = closed
        .tasks
        .iter()
        .filter(|task| !owed.contains(task))
        .collect::<Vec<_>>();
    tx.execute(
        "UPDATE blocks SET tasks = ?3, minutes = minutes - ?4 WHERE target = ?1 AND n = ?2",
        params![slug, n, json!(kept).to_string(), minutes.unwrap_or(0)],
    )
    .map_err(fail)?;
    if moving.is_empty() {
        return Ok(());
    }
    let next = open
        .clone()
        .find(|b| b.n > n)
        .or_else(|| open.clone().next());
    let (to, title) = match next {
        Some(next) => {
            let tasks = moving.iter().chain(&next.tasks).collect::<Vec<_>>();
            tx.execute(
                "UPDATE blocks SET tasks = ?3, minutes = minutes + ?4 WHERE target = ?1 AND n = ?2",
                params![slug, next.n, json!(tasks).to_string(), minutes.unwrap_or(0)],
            )
            .map_err(fail)?;
            (next.n, next.title.clone())
        }
        None => {
            let to = blocks.iter().map(|b| b.n).max().unwrap_or(0) + 1;
            let title = clean_text(&format!("Not done yet: {}", closed.title), MAX_TITLE);
            tx.execute(
                "INSERT INTO blocks(target, n, title, tasks, minutes, opens_with)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    slug,
                    to,
                    title,
                    json!(moving).to_string(),
                    minutes,
                    closed.opens_with
                ],
            )
            .map_err(fail)?;
            (to, title)
        }
    };
    for task in &moving {
        tx.execute(
            "INSERT INTO rolled(target, task, from_block, closed, at_ms) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(target, task) DO UPDATE SET from_block = excluded.from_block,
               closed = excluded.closed, at_ms = excluded.at_ms",
            params![slug, task, closed.title, done, source.now_ms],
        )
        .map_err(fail)?;
        report.rolled.push(json!({
            "task": task,
            "title": map.title(task),
            "from": closed.title,
            "to_block": to,
            "to": title,
        }));
    }
    Ok(())
}

fn keep_left_out(
    tx: &Transaction<'_>,
    source: &Source<'_>,
    slug: &TargetSlug,
    owed: Vec<LeftOut>,
    report: &mut Report,
) -> Result<(), String> {
    let map = Map::load(tx)?;
    tx.execute("DELETE FROM left_out WHERE target = ?1", [slug])
        .map_err(fail)?;
    for row in facts::left_out(&map, slug, &source.marks, &owed) {
        tx.execute(
            "INSERT INTO left_out(target, item, what, from_block, at_ms) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![slug, row.item, row.what, row.from, row.at_ms],
        )
        .map_err(fail)?;
    }
    report.owed_and_removed = owed
        .into_iter()
        .filter(|row| {
            map.item(&row.item).is_none() && !report.moved.iter().any(|(from, _)| *from == row.item)
        })
        .collect();
    Ok(())
}

fn set_carried(
    tx: &Transaction<'_>,
    slug: &TargetSlug,
    carried: &[CarryWrite],
) -> Result<(), String> {
    need_target(tx, slug)?;
    tx.execute("DELETE FROM carried WHERE target = ?1", [slug])
        .map_err(fail)?;
    for carry in carried {
        let idea = need_item(tx, &carry.idea)?;
        let by = need_item(tx, &carry.by)?;
        if idea == by {
            return Err(format!("{idea} cannot carry itself"));
        }
        let reserve = carry
            .reserve
            .as_deref()
            .map(|r| need_item(tx, r))
            .transpose()?;
        tx.execute(
            "INSERT INTO carried(target, idea, by_item, reserve) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(target, idea) DO UPDATE SET by_item = excluded.by_item, reserve = excluded.reserve",
            params![slug, idea, by, reserve],
        )
        .map_err(fail)?;
    }
    Ok(())
}

fn add_trace(tx: &Transaction<'_>, trace: &TraceWrite) -> Result<(), String> {
    let question = need_item(tx, &trace.question)?;
    let source = need_item(tx, &trace.source)?;
    let changed = clean_text(&trace.changed, MAX_NOTE);
    if changed.is_empty() {
        return Err(
            "a trace needs changed: what the test changed from its source, or \"nothing\"".into(),
        );
    }
    tx.execute(
        "INSERT INTO traces(question, source, changed) VALUES (?1, ?2, ?3)
         ON CONFLICT(question, source) DO UPDATE SET changed = excluded.changed",
        params![question, source, changed],
    )
    .map_err(fail)?;
    Ok(())
}

fn set_forecast(
    tx: &Transaction<'_>,
    slug: &TargetSlug,
    forecast: &ForecastWrite,
) -> Result<(), String> {
    need_target(tx, slug)?;
    let mut slots = Vec::new();
    for (n, slot) in forecast.slots.iter().enumerate() {
        let title = clean_text(&slot.title, MAX_TITLE);
        let why = clean_text(&slot.why, MAX_NOTE);
        if title.is_empty() || why.is_empty() {
            return Err(format!(
                "slots[{n}]: say what it asks in title and the evidence for it in why"
            ));
        }
        if !slot.marks.is_finite() || slot.marks <= 0.0 {
            return Err(format!("slots[{n}]: marks must be above zero"));
        }
        let mut items = Vec::new();
        for item in &slot.items {
            let id = need_item(tx, item).map_err(|e| format!("slots[{n}]: {e}"))?;
            if !items.contains(&id) {
                items.push(id);
            }
        }
        if items.is_empty() {
            return Err(format!(
                "slots[{n}]: name in items what it may ask, so the lesson can set it"
            ));
        }
        slots.push(SlotWrite {
            title,
            marks: slot.marks,
            sure: slot.sure,
            items,
            why,
        });
    }
    let habits = forecast
        .habits
        .iter()
        .map(|habit| clean_text(habit, MAX_NOTE))
        .filter(|habit| !habit.is_empty())
        .collect::<Vec<_>>();
    let marks = forecast.marks;
    if marks.is_some_and(|marks| !marks.is_finite() || marks <= 0.0) {
        return Err("marks, the whole paper's, must be above zero".into());
    }
    let kept = (!slots.is_empty() || !habits.is_empty()).then(|| {
        json!(ForecastWrite {
            habits,
            slots,
            marks
        })
        .to_string()
    });
    tx.execute(
        "UPDATE targets SET forecast = ?2 WHERE slug = ?1",
        params![slug, kept],
    )
    .map(drop)
    .map_err(fail)
}

fn move_in_forecasts(tx: &Transaction<'_>, moved: &[(String, String)]) -> Result<(), String> {
    if moved.is_empty() {
        return Ok(());
    }
    let kept = tx
        .prepare("SELECT slug, forecast FROM targets WHERE forecast IS NOT NULL")
        .and_then(|mut statement| {
            statement
                .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
                .collect::<Result<Vec<_>, _>>()
        })
        .map_err(fail)?;
    for (slug, text) in kept {
        let Ok(mut forecast) = serde_json::from_str::<ForecastWrite>(&text) else {
            continue;
        };
        for slot in &mut forecast.slots {
            let mut items: Vec<String> = Vec::new();
            for item in &slot.items {
                let mut at = item;
                for (from, to) in moved {
                    if from == at {
                        at = to;
                    }
                }
                if !items.contains(at) {
                    items.push(at.clone());
                }
            }
            slot.items = items;
        }
        let now = json!(forecast).to_string();
        if now != text {
            tx.execute(
                "UPDATE targets SET forecast = ?2 WHERE slug = ?1",
                params![slug, now],
            )
            .map_err(fail)?;
        }
    }
    Ok(())
}

fn drop_missing_from_blocks(tx: &Transaction<'_>) -> Result<(), String> {
    let rows = {
        let mut statement = tx
            .prepare("SELECT target, n, sections, tasks FROM blocks")
            .map_err(fail)?;
        statement
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                ))
            })
            .map_err(fail)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(fail)?
    };
    for (target, n, sections, tasks) in rows {
        let keep = |text: &str| -> Result<String, String> {
            let mut kept = Vec::new();
            for id in serde_json::from_str::<Vec<String>>(text).unwrap_or_default() {
                if item_exists(tx, &id)? {
                    kept.push(id);
                }
            }
            Ok(json!(kept).to_string())
        };
        tx.execute(
            "UPDATE blocks SET sections = ?3, tasks = ?4 WHERE target = ?1 AND n = ?2",
            params![target, n, keep(&sections)?, keep(&tasks)?],
        )
        .map_err(fail)?;
    }
    Ok(())
}

fn move_item(
    tx: &Transaction<'_>,
    source: &Source<'_>,
    removed: &[(String, String)],
    from: &str,
    to: &str,
) -> Result<(String, String), String> {
    let from = from.trim().to_lowercase();
    let to = to.trim().to_lowercase();
    if item_exists(tx, &from)? {
        return Err(format!(
            "{from} is still on the map; name it in remove_items too, or move only an id removed from the map"
        ));
    }
    let retired: bool = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM retired WHERE id = ?1)",
            [&from],
            |r| r.get(0),
        )
        .map_err(fail)?;
    let from = if retired || removed.iter().any(|(id, _)| *id == from) {
        from
    } else {
        answered_as(source.root, &from)?.ok_or_else(|| {
            format!("{from} was never on the map and the record has no answers on it")
        })?
    };
    if !item_exists(tx, &to)? {
        return Err(format!(
            "{to} is not on the map after this write; move into an item that stays"
        ));
    }
    Ok((from, to))
}

pub(crate) fn apply(
    tx: &Transaction<'_>,
    source: &Source<'_>,
    request: &CourseMapRequest,
) -> Result<(Report, i64), String> {
    let mut report = Report::default();
    if let Some(base) = request.base_revision {
        let now: i64 = tx
            .query_row("SELECT revision FROM meta", [], |r| r.get(0))
            .map_err(fail)?;
        if base != now {
            return Err(format!(
                "conflict: the map is at revision {now}, not {base}; read it again and write your change on top of it"
            ));
        }
    }
    let slug = request.target.as_deref().map(valid_slug).transpose()?;
    if request.items.len() > MAX_ITEMS_PER_WRITE {
        return Err(format!("at most {MAX_ITEMS_PER_WRITE} items in one write"));
    }
    let needs_target = request.facts.is_some()
        || !request.scope.is_empty()
        || request.blocks.is_some()
        || request.forecast.is_some()
        || !request.blocks_done.is_empty()
        || request.carried.is_some();
    if needs_target && slug.is_none() {
        return Err("facts, scope, forecast, blocks and carried need target".into());
    }
    let owed = match (&slug, &request.blocks) {
        (Some(slug), Some(_)) => facts::owed(&Map::load(tx)?, slug, &source.marks, source.now_ms),
        _ => Vec::new(),
    };
    if let (Some(slug), Some(facts)) = (&slug, &request.facts) {
        set_facts(tx, slug, facts, source.now_ms)?;
    }
    for file in &request.files {
        add_file(tx, source, &file.path, file.code.as_deref(), &mut report)?;
    }
    for (n, item) in request.items.iter().enumerate() {
        let done = match item.id.as_deref() {
            Some(id) => change_item(tx, source, id, item).map(|_| report.items_changed += 1),
            None => add_item(tx, source, item, &mut report).map(|_| ()),
        };
        done.map_err(|e| format!("items[{n}]: {e}"))?;
    }
    for id in &request.remove_items {
        let id = need_item(tx, id)?;
        let gone = {
            let mut statement = tx
                .prepare(
                    "WITH RECURSIVE under(id) AS (SELECT ?1 UNION SELECT items.id FROM items JOIN under ON items.parent = under.id)
                     SELECT under.id, items.title FROM under JOIN items ON items.id = under.id",
                )
                .map_err(fail)?;
            statement
                .query_map([&id], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
                })
                .map_err(fail)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(fail)?
        };
        for (removed, _) in &gone {
            tx.execute("DELETE FROM scope WHERE ref = ?1", [removed])
                .map_err(fail)?;
            tx.execute("INSERT OR IGNORE INTO retired(id) VALUES (?1)", [removed])
                .map_err(fail)?;
        }
        tx.execute("DELETE FROM items WHERE id = ?1", [&id])
            .map_err(fail)?;
        report.items_removed += gone.len();
        report.removed.extend(gone);
    }
    if !request.remove_items.is_empty() {
        drop_missing_from_blocks(tx)?;
    }
    for (from, to) in &request.move_items {
        let moved = move_item(tx, source, &report.removed, from, to)
            .map_err(|e| format!("move_items {from}: {e}"))?;
        report.moved.push(moved);
    }
    move_in_forecasts(tx, &report.moved)?;
    for (n, write) in request.links.iter().enumerate() {
        link(tx, write, true, &mut report).map_err(|e| format!("links[{n}]: {e}"))?;
    }
    for (n, write) in request.unlink.iter().enumerate() {
        link(tx, write, false, &mut report).map_err(|e| format!("unlink[{n}]: {e}"))?;
    }
    if let Some(slug) = &slug {
        if !request.scope.is_empty() {
            apply_scope(tx, source, slug, &request.scope, &mut report)?;
        }
        if let Some(blocks) = &request.blocks {
            set_blocks(tx, slug, blocks, source.now_ms, &mut report)
                .map_err(|e| format!("blocks: {e}"))?;
            report.blocks = Some(blocks.len());
            let done = {
                let mut statement = tx
                    .prepare(
                        "SELECT n FROM blocks WHERE target = ?1 AND done IS NOT NULL ORDER BY n",
                    )
                    .map_err(fail)?;
                statement
                    .query_map([slug], |r| r.get::<_, i64>(0))
                    .map_err(fail)?
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(fail)?
            };
            for n in done {
                roll_forward(tx, source, slug, n, true, &mut report)?;
            }
        }
        for done in &request.blocks_done {
            let day = valid_day(&done.done)?;
            let changed = tx
                .execute(
                    "UPDATE blocks SET done = ?3, spent = ?4 WHERE target = ?1 AND n = ?2",
                    params![slug, done.n, day, done.spent],
                )
                .map_err(fail)?;
            if changed == 0 {
                return Err(format!("blocks_done: {slug} has no block {}", done.n));
            }
        }
        for done in &request.blocks_done {
            roll_forward(tx, source, slug, i64::from(done.n), false, &mut report)?;
        }
        if request.blocks.is_some() {
            keep_left_out(tx, source, slug, owed, &mut report)?;
        }
        if let Some(forecast) = &request.forecast {
            set_forecast(tx, slug, forecast).map_err(|e| format!("forecast: {e}"))?;
            report.slots = Some(forecast.slots.len());
        }
        if let Some(carried) = &request.carried {
            set_carried(tx, slug, carried).map_err(|e| format!("carried: {e}"))?;
            report.carried = Some(carried.len());
        }
        report.targets.insert(slug.clone());
    }
    for (n, trace) in request.traces.iter().enumerate() {
        add_trace(tx, trace).map_err(|e| format!("traces[{n}]: {e}"))?;
        report.traces += 1;
    }
    super::history::keep(tx, source.now_ms)?;
    let revision = bump(tx)?;
    Ok((report, revision))
}

#[cfg(test)]
pub(crate) fn extracted_paths_for_test(
    tx: &Transaction<'_>,
    code: &str,
) -> BTreeMap<Vec<String>, Vec<String>> {
    extracted_paths(tx, code).unwrap()
}

#[cfg(test)]
pub(crate) fn sync_sections_for_test(
    tx: &Transaction<'_>,
    code: &str,
    sections: &[crate::retrieval::SectionFact],
    earlier: &mut BTreeMap<Vec<String>, Vec<String>>,
) -> (usize, Vec<String>) {
    let result = sync_sections(tx, code, None, sections, 1, std::mem::take(earlier)).unwrap();
    renumber_file(tx, code).unwrap();
    result
}
