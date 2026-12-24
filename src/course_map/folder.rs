use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde_json::{Value, json};

use super::map::{Item, Map};
use super::plan::Standing;
use super::store::MapStore;
use super::views::some;
use super::without_nulls;
use crate::retrieval::IndexedFile;
use crate::workspace::{Workspace, source_index_path};

const LISTED_FOLDERS: usize = 120;
const IMAGES: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "webp", "heic", "heif", "tif", "tiff", "bmp",
];
const DOCUMENTS: &[&str] = &[
    "doc", "docx", "ppt", "pptx", "key", "pages", "xls", "xlsx", "numbers", "odt", "odp", "ods",
    "rtf", "epub", "djvu",
];
const PAGE_CODE: &[&str] = &["css", "scss", "less", "js", "mjs", "cjs", "map"];
const PAGE_CODE_FOLDERS: &[&str] = &["_assets", "site_libs", "libs", "assets", "static", "vendor"];

fn extension(path: &str) -> String {
    let extension = Path::new(path).extension().unwrap_or_default();
    extension.to_string_lossy().to_lowercase()
}

pub(crate) fn page_code(path: &str) -> bool {
    let mut folders = path.split('/').rev().skip(1);
    PAGE_CODE.contains(&&*extension(path))
        || folders.any(|part| PAGE_CODE_FOLDERS.contains(&part) || part.ends_with("_files"))
}

fn kind_of(file: &IndexedFile) -> &'static str {
    let extension = extension(&file.path);
    match (file.source_kind.as_str(), file.exclusion_reason.as_deref()) {
        (_, Some("sensitive" | "sensitive_content" | "sensitive_extracted")) => "private",
        ("pdf", _) => "pdf",
        ("text", _) => "text",
        _ if IMAGES.contains(&&*extension) => "image",
        _ if DOCUMENTS.contains(&&*extension) => "document",
        _ => "other",
    }
}

pub(crate) fn is_a_page_of(map: &Map, path: &str) -> bool {
    let own = path.strip_prefix("Study/");
    own.and_then(|rest| rest.split_once('/'))
        .is_some_and(|(slug, name)| {
            ["plan.md", "map.md", "drills-key.md"].contains(&name) && map.target(slug).is_some()
        })
}

fn listing<T: serde::Serialize>(list: &[T], shown: usize, note: &str) -> Value {
    if list.is_empty() {
        return Value::Null;
    }
    json!({"count": list.len(), "files": list.iter().take(shown).collect::<Vec<_>>(), "note": note})
}

pub(crate) fn beside_the_scope(
    standing: &Standing<'_>,
    files: &[IndexedFile],
    shown: usize,
) -> Value {
    let Standing { map, scoped, .. } = standing;
    let path_of = |id: &str| {
        let file = map.file(id).or_else(|| map.file_of(map.item(id)?));
        file.map(|file| file.path.as_str())
    };
    let rows = |state: &'static str| {
        let rows = standing.target.scope.iter();
        let rows = rows.filter(move |row| row.state == state);
        rows.filter_map(|row| path_of(&row.r#ref))
    };
    let of_items = |ids: &[&str]| {
        let paths = ids.iter().filter_map(|id| map.file_of(map.item(id)?));
        paths
            .map(|file| file.path.as_str())
            .collect::<BTreeSet<_>>()
    };
    let named: BTreeSet<&str> = rows("in").collect();
    let mut cut = of_items(&scoped.cut);
    cut.extend(rows("cut"));
    let mut put_in = of_items(&scoped.items);
    put_in.extend(&named);
    let folders: BTreeSet<Option<&Path>> = named.iter().map(|p| Path::new(p).parent()).collect();
    let stem = |path: &str| Path::new(path).with_extension("");
    let stems: BTreeSet<_> = named.iter().map(|path| stem(path)).collect();

    let readable = |file: &IndexedFile| {
        matches!(file.source_kind.as_str(), "text" | "pdf")
            && file.index_status == "indexed"
            && file.has_text
    };
    let by_eye = |file: &IndexedFile| {
        let left_out = file.exclusion_reason.as_deref();
        !readable(file)
            && matches!(kind_of(file), "image" | "document" | "pdf" | "text")
            && matches!(left_out, None | Some("unsupported" | "too_large"))
    };
    let undecided = files.iter().filter(|file| {
        let path = file.path.as_str();
        !page_code(path)
            && (readable(file) || by_eye(file))
            && folders.contains(&Path::new(path).parent())
            && !is_a_page_of(map, path)
            && !put_in.contains(path)
            && !stems.contains(&stem(path))
    });
    let (cut_too, beside): (Vec<_>, Vec<_>) =
        undecided.partition(|file| cut.contains(file.path.as_str()));
    let paths = |files: Vec<&IndexedFile>| {
        let paths = files.into_iter().map(|file| file.path.clone());
        paths.collect::<Vec<_>>()
    };
    let with_items = map.items.iter().filter_map(|item| map.file_of(item));
    let with_items: BTreeSet<&str> = with_items.map(|file| &*file.path).collect();
    let mut unread = cut_too;
    unread.retain(|file| by_eye(file) && !with_items.contains(file.path.as_str()));

    let titled = files
        .iter()
        .filter(|file| readable(file) && !page_code(&file.path) && file.titled > 0)
        .map(|file| (stem(&file.path), file))
        .collect::<BTreeMap<_, _>>();
    let extracted = |item: &&Item| item.origin == "extracted";
    let sectioned = map.items.iter().filter(extracted);
    let sectioned = sectioned.filter_map(|item| Some(map.file_of(item)?.path.as_str()));
    let sectioned: BTreeSet<&str> = sectioned.collect();
    let copies = named.iter().filter(|path| !sectioned.contains(*path));
    let copies = copies.filter_map(|path| {
        let copy = titled.get(&stem(path)).filter(|copy| copy.path != *path)?;
        Some(json!({"in_scope": path, "copy": copy.path, "sections": copy.titled}))
    });
    json!({
        "beside_scope": listing(&paths(beside), shown, "Files in the same folders as the scope that are neither in it nor cut, images and scans among them. Leaving one out is a cut nobody named: read each, by eye where the runtime cannot, then put it in, or cut it with its content and reason."),
        "cut_unread": listing(&paths(unread), shown, "Images and scans you cut with nothing from them on the map. A file's name is not its content: open each, add an item for what it holds, then keep the cut or put it in. The plan is not done while this list is here."),
        "copies_with_sections": some(copies).map(|copies| json!({
            "files": copies,
            "note": "Files in scope that have no sections of their own, beside a copy whose headings the runtime read. Use the copy, so its sections come from the file.",
        })),
    })
}

pub(crate) fn inventory(workspace: &Workspace, prefix: Option<&str>) -> Result<Value, String> {
    let index = source_index_path(workspace.root());
    if !index.is_file() {
        return Ok(
            json!({"indexed": false, "note": "The folder has not been indexed yet. Ask again in a moment."}),
        );
    }
    let files = crate::retrieval::indexed_files(&index).map_err(|e| e.to_string())?;
    let status = crate::retrieval::folder_files(&index).ok();
    let map = match MapStore::open_existing(workspace)? {
        Some(store) => Map::load(&store.conn)?,
        None => Map::default(),
    };
    let on_map: BTreeMap<&str, _> = map.files.iter().map(|file| (&*file.path, file)).collect();
    let mut changed = Vec::new();
    let mut kinds: BTreeMap<&str, usize> = BTreeMap::new();
    let mut folders: BTreeMap<String, [usize; 5]> = BTreeMap::new();
    let mut listing = Vec::new();
    let mut page_files = 0;
    for file in &files {
        if file.exclusion_reason.as_deref() == Some("magnesiumignore") {
            continue;
        }
        if page_code(&file.path) {
            page_files += 1;
            continue;
        }
        let kind = kind_of(file);
        *kinds.entry(kind).or_default() += 1;
        if kind == "private" {
            continue;
        }
        let text = matches!(kind, "text" | "pdf");
        let readable = text && file.index_status == "indexed" && file.has_text;
        let eye = !readable || (kind == "pdf" && file.titled == 0);
        let mapped = on_map.get(&*file.path);
        let folder = Path::new(&file.path).parent().unwrap_or(Path::new(""));
        let folder = match folder.to_string_lossy() {
            root if root.is_empty() => ".".to_owned(),
            folder => folder.into_owned(),
        };
        let counted = [true, readable, file.titled > 0, eye, mapped.is_some()];
        for (count, counted) in folders.entry(folder).or_default().iter_mut().zip(counted) {
            *count += usize::from(counted);
        }
        let asked_for = prefix.map(|prefix| prefix.trim_start_matches("./"));
        if asked_for.is_some_and(|prefix| file.path.starts_with(prefix)) {
            let waiting = text && file.index_status != "indexed";
            listing.push(without_nulls(json!({
                "path": file.path,
                "kind": kind,
                "sections": readable.then_some(file.titled),
                "waiting": waiting.then_some(true),
                "read_by_eye": eye.then_some(true),
                "on_map": mapped.map(|file| &file.code),
            })));
        }
        if let Some(mapped) = mapped
            && let (Some(then), Some(now)) = (&mapped.content_sha256, &file.content_sha256)
            && then != now
        {
            changed.push(json!({"path": file.path, "code": mapped.code}));
        }
    }
    let not_listed = folders.len().saturating_sub(LISTED_FOLDERS);
    let folders = folders.into_iter().take(LISTED_FOLDERS).map(|(folder, c)| json!({
        "folder": folder, "files": c[0], "readable": c[1], "with_titles": c[2], "read_by_eye": c[3], "on_map": c[4],
    }));
    let note_changed =
        "These files changed after their items were taken: read them again and revise their items.";
    Ok(without_nulls(json!({
        "files": kinds,
        "page_code_files": page_files,
        "folders": folders.collect::<Vec<_>>(),
        "note": "read_by_eye counts images, documents, scans and PDFs with no titles: the runtime cannot name their sections, so the planning run reads them and adds their items. Files left out for privacy are counted under private and never listed.",
        "folders_not_listed": Some(not_listed).filter(|more| *more > 0),
        "indexed": status.as_ref().map(|status| format!("{} of {} readable files", status.indexed, status.readable)),
        "first_scan_done": status.map(|status| status.first_scan_done),
        "listing": prefix.map(|_| listing),
        "note_changed": (!changed.is_empty()).then_some(note_changed),
        "changed_since_mapped": some(changed.into_iter()),
    })))
}
