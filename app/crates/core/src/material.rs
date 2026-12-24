use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;

use serde::Serialize;
use serde_json::Value;

use crate::keys::looks_like_a_key;
use crate::runtime;
use crate::study::named;

pub const MATERIALS: &str = "Study/materials";

const MAX_BYTES: u64 = 200 * 1024 * 1024;
const MAX_FILES: usize = 300;
const MAX_PASTED_BYTES: usize = 8 * 1024 * 1024;
const LINES_BEFORE_MORE: usize = 4;
const NAMES_LISTED: usize = 500;
const MAX_LOOKED_AT: usize = 5000;

struct Saved {
    relative: String,
    name: String,
}

#[derive(Debug, Serialize)]
pub struct Added {
    pub saved: Vec<String>,
    pub keys: usize,
    pub lines: Vec<String>,
}

#[derive(Debug, Default, Serialize)]
pub struct Listed {
    pub names: Vec<String>,
    pub files: usize,
    pub keys: usize,
}

fn with_extension(stem: &str, ext: &str) -> String {
    if ext.is_empty() {
        stem.to_owned()
    } else {
        format!("{stem}.{ext}")
    }
}

fn split_name(name: &str) -> (&str, &str) {
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && !ext.is_empty() => (stem, ext),
        _ => (name, ""),
    }
}

fn clean_name(name: &str) -> String {
    let cleaned = name.replace(|c: char| c == '/' || c == ':' || c.is_control(), "-");
    let cleaned = cleaned.trim().trim_start_matches('.').trim();
    if cleaned.is_empty() {
        return "file".to_owned();
    }
    if cleaned.chars().count() <= 120 {
        return cleaned.to_owned();
    }
    let (stem, ext) = split_name(cleaned);
    let kept = 120usize.saturating_sub(ext.chars().count() + 1).max(1);
    with_extension(&stem.chars().take(kept).collect::<String>(), ext)
}

fn free_name(dir: &Path, name: &str) -> String {
    let taken = |name: &str| dir.join(name).symlink_metadata().is_ok();
    if !taken(name) {
        return name.to_owned();
    }
    let (stem, ext) = split_name(name);
    (2..)
        .map(|n| with_extension(&format!("{stem} {n}"), ext))
        .find(|candidate| !taken(candidate))
        .unwrap_or_else(|| name.to_owned())
}

fn make_dir(root: &Path, relative: &Path) -> Result<PathBuf, String> {
    let mut path = root.to_path_buf();
    let mut shown = PathBuf::new();
    for part in relative.components() {
        let Component::Normal(name) = part else {
            return Err("That place is not inside this space.".into());
        };
        path.push(name);
        shown.push(name);
        match fs::symlink_metadata(&path) {
            Ok(found) if found.is_symlink() => {
                return Err(format!(
                    "{} is a link, so nothing is added through it.",
                    shown.display()
                ));
            }
            Ok(found) if !found.is_dir() => {
                return Err(format!(
                    "{} is a file, not a folder, so material cannot go in it.",
                    shown.display()
                ));
            }
            Ok(_) => {}
            Err(_) => fs::create_dir(&path)
                .map_err(|e| format!("This space could not be written to: {e}."))?,
        }
    }
    Ok(path)
}

fn saved_at(root: &Path, file: &Path) -> Saved {
    let relative = file.strip_prefix(root).unwrap_or(file);
    Saved {
        relative: relative.to_string_lossy().into_owned(),
        name: named(file),
    }
}

fn copy_file(root: &Path, dir: &Path, source: &Path) -> Result<Saved, String> {
    let name = named(source);
    let found = fs::metadata(source).map_err(|_| format!("\"{name}\" could not be read."))?;
    if !found.is_file() {
        return Err(format!("\"{name}\" is not a file."));
    }
    if found.len() > MAX_BYTES {
        return Err(format!(
            "\"{name}\" is larger than 200 MB, so it was not added."
        ));
    }
    let target = dir.join(free_name(dir, &clean_name(&name)));
    fs::copy(source, &target).map_err(|e| format!("\"{name}\" could not be copied: {e}."))?;
    Ok(saved_at(root, &target))
}

fn files_under(dir: &Path, most: usize, found: &mut Vec<PathBuf>) {
    let mut entries: Vec<_> = fs::read_dir(dir).into_iter().flatten().flatten().collect();
    entries.sort_by_key(fs::DirEntry::file_name);
    for entry in entries {
        if found.len() >= most {
            return;
        }
        if entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        match entry.file_type() {
            Ok(kind) if kind.is_dir() => files_under(&entry.path(), most, found),
            Ok(kind) if kind.is_file() => found.push(entry.path()),
            _ => {}
        }
    }
}

fn copy_folder(root: &Path, materials: &Path, source: &Path) -> Vec<Result<Saved, String>> {
    let name = named(source);
    let mut found = Vec::new();
    files_under(source, MAX_FILES + 1, &mut found);
    if found.is_empty() {
        return vec![Err(format!("\"{name}\" has no files in it."))];
    }
    let folder = Path::new(MATERIALS).join(free_name(materials, &clean_name(&name)));
    let mut copied: Vec<_> = found
        .iter()
        .take(MAX_FILES)
        .map(|file| {
            let inside = file.strip_prefix(source).ok().and_then(Path::parent);
            let place = inside
                .into_iter()
                .flatten()
                .map(|part| part.to_string_lossy());
            let relative = place.fold(folder.clone(), |dir, part| dir.join(clean_name(&part)));
            copy_file(root, &make_dir(root, &relative)?, file)
        })
        .collect();
    if found.len() > MAX_FILES {
        copied.push(Err(format!(
            "\"{name}\" has more than {MAX_FILES} files, so only the first {MAX_FILES} were added."
        )));
    }
    copied
}

pub fn add(root: &Path, sources: &[PathBuf]) -> Added {
    let materials = match make_dir(root, Path::new(MATERIALS)) {
        Ok(materials) => materials,
        Err(why) => return report(root, vec![Err(why)], false),
    };
    let mut copied = Vec::new();
    for source in sources {
        if fs::symlink_metadata(source).is_ok_and(|found| found.is_dir()) {
            copied.extend(copy_folder(root, &materials, source));
        } else {
            copied.push(copy_file(root, &materials, source));
        }
    }
    report(root, copied, false)
}

pub fn add_text(root: &Path, text: &str) -> Result<Added, String> {
    if text.trim().is_empty() {
        return Err("There is no text to save.".into());
    }
    if text.len() > MAX_PASTED_BYTES {
        return Err("That is too much text to paste. Save it as a file and add the file.".into());
    }
    let materials = make_dir(root, Path::new(MATERIALS))?;
    let stamp = crate::clock::now().format("%Y-%m-%d %H-%M-%S");
    let target = materials.join(free_name(&materials, &format!("Pasted text {stamp}.txt")));
    fs::write(&target, text).map_err(|e| format!("The text could not be saved: {e}."))?;
    Ok(report(root, vec![Ok(saved_at(root, &target))], true))
}

fn report(root: &Path, copied: Vec<Result<Saved, String>>, pasted: bool) -> Added {
    let mut lines = Vec::new();
    let (mut shown, mut problems, mut keys) = (Vec::new(), Vec::new(), 0);
    for one in copied {
        match one {
            Ok(saved) if looks_like_a_key(Path::new(&saved.name)) => keys += 1,
            Ok(saved) => shown.push(saved),
            Err(problem) => problems.push(problem),
        }
    }
    match shown.as_slice() {
        [] => {}
        [only] if pasted => lines.push(format!("Saved your pasted text as \"{}\".", only.name)),
        [only] => lines.push(format!("Added \"{}\" to {MATERIALS}.", only.name)),
        many => lines.push(format!("Added {} files to {MATERIALS}.", many.len())),
    }
    match keys {
        0 => {}
        1 => lines.push(
            "1 file looks like an answer key. It is added, and this window keeps it closed.".into(),
        ),
        _ => lines.push(format!(
            "{keys} files look like answer keys. They are added, and this window keeps them closed."
        )),
    }
    if !shown.is_empty() {
        lines.extend(what_search_says(root, &shown));
    }
    lines.extend(problems);
    Added {
        saved: shown.into_iter().map(|saved| saved.relative).collect(),
        keys,
        lines,
    }
}

fn what_search_says(root: &Path, shown: &[Saved]) -> Vec<String> {
    let paths: Vec<&str> = shown.iter().map(|saved| saved.relative.as_str()).collect();
    let Some(verdicts) = runtime::searchable(root, &paths) else {
        return Vec::new();
    };
    let mut lines: Vec<String> = shown
        .iter()
        .zip(&verdicts)
        .filter_map(|(saved, verdict)| search_line(&saved.name, verdict))
        .collect();
    let more = lines.len().saturating_sub(LINES_BEFORE_MORE);
    lines.truncate(LINES_BEFORE_MORE);
    match (lines.len(), more) {
        (0, _) if shown.len() == 1 => lines.push("Search can read it.".into()),
        (0, _) => lines.push("Search can read all of it.".into()),
        (_, 0) => {}
        (_, 1) => lines.push("1 more file that search cannot read in full.".into()),
        (_, more) => lines.push(format!(
            "{more} more files that search cannot read in full."
        )),
    }
    lines
}

fn search_line(name: &str, verdict: &Value) -> Option<String> {
    let Some(reason) = verdict["reason"].as_str() else {
        return (verdict["searchable"] != true).then(|| otherwise(name, verdict));
    };
    let ext = split_name(name).1.to_ascii_lowercase();
    Some(match reason {
        "scanned" => {
            format!("\"{name}\" is a scan with no text, so its text cannot be searched.")
        }
        "scan_converted" => {
            format!("\"{name}\" is a scan with no text. The conversion worker will try to read it.")
        }
        "partly_scanned" => format!(
            "{} of the {} pages of \"{name}\" have no text and cannot be searched.",
            verdict["pages_without_text"].as_u64().unwrap_or(0),
            verdict["pages"].as_u64().unwrap_or(0)
        ),
        "name_word" => format!(
            "Search leaves out \"{name}\" because its name has the word \"{}\". Rename it and add it again.",
            verdict["word"].as_str().unwrap_or("key")
        ),
        "unsupported_type" if ext.is_empty() => {
            format!("Search does not read \"{name}\". A PDF or a text file can be searched.")
        }
        "unsupported_type" => format!(
            "Search does not read .{ext} files, so \"{name}\" cannot be searched. A PDF of it can be."
        ),
        "secret_content" => format!(
            "Search leaves out \"{name}\" because its text looks like it holds a password or key."
        ),
        "too_large" => format!("\"{name}\" is too large for search."),
        "unreadable" => {
            format!("The text of \"{name}\" could not be read, so it cannot be searched.")
        }
        _ => otherwise(name, verdict),
    })
}

fn otherwise(name: &str, verdict: &Value) -> String {
    let detail = verdict["detail"].as_str();
    format!(
        "\"{name}\": {}",
        detail.unwrap_or("search will not read it.")
    )
}

pub fn list(root: &Path) -> Listed {
    let materials = root.join(MATERIALS);
    let mut found = Vec::new();
    files_under(&materials, MAX_LOOKED_AT, &mut found);
    found.sort_by_cached_key(|file| {
        let changed = fs::metadata(file).and_then(|found| found.modified());
        std::cmp::Reverse(changed.unwrap_or(SystemTime::UNIX_EPOCH))
    });
    let mut listed = Listed::default();
    for file in found {
        if looks_like_a_key(file.strip_prefix(root).unwrap_or(&file)) {
            listed.keys += 1;
            continue;
        }
        listed.files += 1;
        if listed.names.len() < NAMES_LISTED {
            let inside = file.strip_prefix(&materials).unwrap_or(&file);
            listed.names.push(inside.to_string_lossy().into_owned());
        }
    }
    listed
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;

    #[test]
    fn a_dropped_folder_is_copied_in_whole_beside_what_was_there_and_without_links() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let folder = outside.path().join("Stats 101");
        fs::create_dir_all(folder.join("week1")).unwrap();
        for file in ["week1/a.pdf", "b.md", ".DS_Store", "Midterm answer key.pdf"] {
            fs::write(folder.join(file), file).unwrap();
        }
        symlink("/etc/hosts", folder.join("hosts")).unwrap();
        for copy in ["Stats 101", "Stats 101 2"] {
            let added = add(root.path(), std::slice::from_ref(&folder));
            let place = format!("{MATERIALS}/{copy}");
            assert_eq!(
                added.saved,
                [format!("{place}/b.md"), format!("{place}/week1/a.pdf")]
            );
            assert_eq!(added.keys, 1);
            assert!(!added.lines.concat().contains("answer key.pdf"));
            let copied = fs::read_to_string(root.path().join(&added.saved[1])).unwrap();
            assert_eq!(copied, "week1/a.pdf");
        }
        let listed = list(root.path());
        assert_eq!((listed.files, listed.keys), (4, 2));
        assert!(!listed.names.concat().contains("key"));
    }

    #[test]
    fn nothing_is_added_through_a_link_or_under_a_name_that_climbs_out() {
        assert_eq!(clean_name("../../etc/passwd"), "-..-etc-passwd");
        assert_eq!(clean_name(".hidden"), "hidden");
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        fs::create_dir_all(root.path().join("Study")).unwrap();
        symlink(outside.path(), root.path().join(MATERIALS)).unwrap();
        let source = root.path().join("a.pdf");
        fs::write(&source, "x").unwrap();
        let added = add(root.path(), &[source]);
        assert!(added.saved.is_empty());
        assert!(added.lines[0].contains("is a link"), "{added:?}");
        assert!(add_text(root.path(), "words").is_err());
        assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 0);
    }
}
