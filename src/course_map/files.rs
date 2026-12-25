use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};

use serde_json::json;

use super::find::{inside, kept_private};
use super::folder::{is_a_page_of, page_code};
use super::map::{File, Item};
use super::store::fail;
use super::write::{MAX_TITLE, Writing, clean_text};
use crate::retrieval::{ExclusionReason, ManifestRow, SectionFact};
use crate::workspace::shown_path;

type ByPath = BTreeMap<Vec<String>, Vec<String>>;

impl Writing<'_> {
    fn indexed(&self, path: &Path) -> Result<Option<(ManifestRow, Vec<SectionFact>)>, String> {
        if !self.index.is_file() {
            return Ok(None);
        }
        let found = crate::retrieval::sections_at(&self.index, path).map_err(fail)?;
        let here = found.filter(|(row, _)| row.index_status != "deleted");
        Ok(here.map(|(row, found)| (row, found.sections)))
    }

    pub(crate) fn add_file(&mut self, path: &str, code: Option<&str>) -> Result<String, String> {
        let path = shown_path(Path::new(path.trim()));
        let path = path.trim_start_matches("./");
        if let Some(file) = self.map.file_by_ref(path) {
            let File {
                code,
                path,
                content_sha256: mapped,
                ..
            } = file.clone();
            self.refresh_file(&code, &path, mapped)?;
            return Ok(code);
        }
        let relative = relative_path(path)
            .ok_or_else(|| format!("{path:?} is not a path inside this study folder"))?;
        let absolute = self.root.join(&relative);
        crate::workspace::reject_symlink_components(&absolute, self.root).map_err(fail)?;
        let found = self.indexed(&relative)?;
        if found.is_none() && !absolute.is_file() {
            return Err(format!("no file {path:?} in this study folder"));
        }
        let private = match &found {
            Some((row, _)) => kept_private(row.exclusion_reason.as_deref()),
            None => crate::retrieval::source_exclusion(self.root, &relative)
                .map_err(fail)?
                .is_some_and(|why| {
                    use ExclusionReason::{TooLarge, Unreadable, Unsupported};
                    !matches!(why, TooLarge | Unsupported | Unreadable)
                }),
        };
        if private {
            return Err(format!(
                "{path:?} is left out of reading for privacy, by the folder's ignore list or as a program's own file, so Magnesium does not put it on the map"
            ));
        }
        let wanted = match code {
            Some(code) => valid_code(code).ok_or_else(|| {
                format!("code {code:?} must be up to 16 lowercase letters, digits or hyphens")
            })?,
            None => code_from_path(path),
        };
        let code = std::iter::once(wanted.clone())
            .chain((2..).map(|n| format!("{wanted}-{n}")))
            .find(|code| self.map.file(code).is_none())
            .unwrap_or_default();
        let (row, sections) = found.unzip();
        let sections = sections.unwrap_or_default();
        let anchor_kind = row.as_ref().and_then(anchor_kind);
        let readable =
            anchor_kind.is_some() && row.as_ref().is_some_and(|r| r.index_status == "indexed");
        self.map.files.push(File {
            code: code.clone(),
            path: path.to_owned(),
            content_sha256: row.and_then(|row| row.content_sha256),
            anchor_kind: anchor_kind.map(str::to_owned),
            readable,
        });
        let (made, _) = self.sync_sections(&code, &sections, ByPath::new());
        let note = if !readable {
            "the runtime cannot read this file as text: read it by eye and add its items"
        } else if sections.is_empty() {
            "the runtime found no section titles: read it by eye and add its items"
        } else {
            "sections from the file's own headings"
        };
        self.report.list(
            "files_added",
            json!({
                "path": path,
                "code": code,
                "sections": made,
                "note": note,
            }),
        );
        Ok(code)
    }

    fn refresh_file(
        &mut self,
        code: &str,
        path: &str,
        mapped: Option<String>,
    ) -> Result<(), String> {
        let found = match relative_path(path) {
            Some(relative) => self.indexed(&relative)?,
            None => None,
        };
        let Some((row, sections)) = found else {
            return Ok(());
        };
        let Some(anchor_kind) = anchor_kind(&row).filter(|_| {
            row.index_status == "indexed"
                && row.content_sha256.is_some()
                && row.content_sha256 != mapped
        }) else {
            return Ok(());
        };
        if let Some(file) = self.map.files.iter_mut().find(|file| file.code == code) {
            file.readable = true;
            file.content_sha256 = row.content_sha256;
            file.anchor_kind = Some(anchor_kind.to_owned());
        }
        let earlier = self.extracted_paths(code);
        let mut gone: BTreeSet<String> = earlier.values().flatten().cloned().collect();
        let (made, kept) = self.sync_sections(code, &sections, earlier);
        self.renumber_file(code);
        self.map.arrange();
        gone.retain(|id| !kept.contains(id));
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
        self.report.list("files_added", value);
        Ok(())
    }

    fn sync_sections(
        &mut self,
        code: &str,
        sections: &[SectionFact],
        mut earlier: ByPath,
    ) -> (usize, BTreeSet<String>) {
        let sha = self.map.file(code).and_then(|f| f.content_sha256.clone());
        let mut open: Vec<(String, String)> = Vec::new();
        let mut position = 0;
        let mut next = 0;
        let mut made = BTreeSet::new();
        let mut kept = BTreeSet::new();
        for (section, parts) in sections.iter().zip(section_paths(sections)) {
            let shared = open.iter().zip(&parts);
            let shared = shared.take_while(|((title, _), part)| title == *part);
            open.truncate(shared.count());
            for (_, id) in &open {
                if let Some(item) = self.map.item_mut(id) {
                    item.anchor_start = item.anchor_start.min(Some(section.start));
                    item.anchor_end = item.anchor_end.max(Some(section.end));
                }
            }
            for part in &parts[open.len()..] {
                position += 1;
                let parent = open.last().map(|(_, id)| id.clone());
                let path = &parts[..=open.len()];
                let again = earlier.get_mut(path).filter(|ids| !ids.is_empty());
                let id = match again.map(|ids| ids.remove(0)) {
                    Some(id) => {
                        self.map.place(&id, parent);
                        kept.insert(id.clone());
                        id
                    }
                    None => {
                        let id = loop {
                            next += 1;
                            let id = format!("{code}.{next}");
                            if !self.map.id_taken(&id) {
                                break id;
                            }
                        };
                        self.map.add(Item {
                            id: id.clone(),
                            file: Some(code.to_owned()),
                            parent,
                            kind: "section".to_owned(),
                            origin: "extracted".to_owned(),
                            title: part.clone(),
                            ..Item::default()
                        });
                        made.insert(id.clone());
                        id
                    }
                };
                if let Some(item) = self.map.item_mut(&id) {
                    item.position = position;
                    item.content_sha256 = sha.clone();
                    item.anchor_start = Some(section.start);
                    item.anchor_end = Some(section.end);
                }
                open.push((part.clone(), id));
            }
        }
        for id in earlier.values().flatten() {
            position += 1;
            if let Some(item) = self.map.item_mut(id) {
                item.position = position;
            }
        }
        for (id, kind) in super::headings::become_items(&self.map, code, &made) {
            if let Some(item) = self.map.item_mut(&id) {
                item.kind = kind.to_owned();
            }
        }
        (made.len(), kept)
    }

    fn extracted_paths(&self, code: &str) -> ByPath {
        let mut paths = ByPath::new();
        let extracted = |item: &&Item| item.origin == "extracted";
        for item in self.map.in_file(code).filter(extracted) {
            let above = self.map.above(&item.id).into_iter();
            let mut path = above
                .map_while(|id| self.map.item(id).filter(extracted))
                .take_while(|up| up.file == item.file)
                .map(|up| up.title.clone())
                .collect::<Vec<_>>();
            path.reverse();
            path.push(item.title.clone());
            paths.entry(path).or_default().push(item.id.clone());
        }
        paths
    }

    fn renumber_file(&mut self, code: &str) {
        let mut items = self.map.in_file(code).collect::<Vec<_>>();
        items.sort_by_key(|item| (item.origin != "extracted", item.position, &item.id));
        items.reverse();
        let ids: BTreeSet<&str> = items.iter().map(|item| &*item.id).collect();
        let under = |parent: Option<&str>| {
            let own = |item: &Item| item.parent.clone().filter(|own| ids.contains(&**own));
            let inside = items.iter().filter(|item| own(item).as_deref() == parent);
            inside.map(|item| item.id.clone()).collect::<Vec<_>>()
        };
        let mut left = under(None);
        let mut order = Vec::new();
        while let Some(id) = left.pop() {
            left.extend(under(Some(&id)));
            order.push(id);
        }
        for (id, position) in order.iter().zip(1..) {
            if let Some(item) = self.map.item_mut(id) {
                item.position = position;
            }
        }
    }

    pub(crate) fn add_folder(&mut self, folder: &str) -> Result<Vec<String>, String> {
        let files = if self.index.is_file() {
            crate::retrieval::indexed_files(&self.index).map_err(fail)?
        } else {
            Vec::new()
        };
        let open = files.iter().filter(|file| {
            inside(&file.path, folder)
                && !is_a_page_of(&self.map, &file.path)
                && !kept_private(file.exclusion_reason.as_deref())
        });
        let (page_files, open): (Vec<_>, Vec<_>) = open.partition(|file| page_code(&file.path));
        let codes = open
            .into_iter()
            .map(|file| self.add_file(&file.path, None))
            .collect::<Result<Vec<_>, _>>()?;
        if codes.is_empty() {
            let warning = match page_files.len() {
                0 => format!("no files under {folder} in the index yet"),
                skipped => format!(
                    "the {skipped} files under {folder} are web-page code, so none was put on the map: name one by its own path to add it"
                ),
            };
            self.report.list("warnings", warning);
        }
        Ok(codes)
    }

    pub(crate) fn sectioned_copy(&self, code: &str) -> Result<Option<(String, String)>, String> {
        let Some(file) = self.map.file(code).filter(|_| self.index.is_file()) else {
            return Ok(None);
        };
        let mut items = self.map.in_file(code);
        let here = Path::new(&file.path);
        let (false, Some(folder), Some(stem)) = (
            items.any(|item| item.origin == "extracted"),
            here.parent(),
            here.file_stem(),
        ) else {
            return Ok(None);
        };
        let Ok(entries) = std::fs::read_dir(self.root.join(folder)) else {
            return Ok(None);
        };
        let mut copies = entries
            .flatten()
            .filter_map(|entry| entry.file_name().into_string().ok())
            .map(|name| folder.join(name))
            .filter(|path| path.file_stem() == Some(stem) && path != here)
            .collect::<Vec<_>>();
        copies.sort();
        for copy in copies {
            let found = self.indexed(&copy)?;
            if found.is_some_and(|(row, found)| row.exclusion_reason.is_none() && !found.is_empty())
            {
                let copy = copy.to_string_lossy().into_owned();
                return Ok(Some((copy, file.path.clone())));
            }
        }
        Ok(None)
    }
}

fn anchor_kind(row: &ManifestRow) -> Option<&'static str> {
    match row.source_kind.as_str() {
        "pdf" => Some("page"),
        "text" => Some("line"),
        _ => None,
    }
}

fn relative_path(path: &str) -> Option<PathBuf> {
    if path.is_empty() || path.chars().any(char::is_control) {
        return None;
    }
    let relative = PathBuf::from(path);
    let mut components = relative.components();
    let inside = components.all(|component| matches!(component, Component::Normal(_)));
    inside.then_some(relative)
}

fn section_paths(sections: &[SectionFact]) -> Vec<Vec<String>> {
    let parts = |section: &SectionFact| {
        let parts = section.heading.split(" > ");
        let parts = parts.map(|part| clean_text(part, MAX_TITLE));
        parts.filter(|part| !part.is_empty()).collect()
    };
    let mut paths = sections.iter().map(parts).collect::<Vec<Vec<String>>>();
    let shared_root = paths.len() > 1
        && paths.iter().all(|path| path.len() > 1)
        && paths.windows(2).all(|pair| pair[0][0] == pair[1][0]);
    if shared_root {
        for path in &mut paths {
            path.remove(0);
        }
    }
    paths
}

fn valid_code(code: &str) -> Option<String> {
    let code = code.trim().to_lowercase();
    let reserved = ["found", "outline", "task", "lesson", "bridge"];
    let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
    let valid = !code.is_empty()
        && code.len() <= 16
        && code.chars().all(plain)
        && !code.starts_with('-')
        && !reserved.contains(&code.as_str());
    valid.then_some(code)
}

pub(crate) fn code_from_path(path: &str) -> String {
    let stem = Path::new(path).file_stem().unwrap_or_default();
    let stem = stem.to_string_lossy().to_lowercase();
    let words = stem
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>();
    let mut code = words.join("-");
    if let [first, .., last] = words[..]
        && code.len() > 16
    {
        let room = 16usize.saturating_sub(last.len() + 1).max(3);
        code = format!("{}-{last}", &first[..room.min(first.len())]);
    }
    code.truncate(16);
    valid_code(code.trim_matches('-')).unwrap_or_else(|| "file".to_owned())
}
