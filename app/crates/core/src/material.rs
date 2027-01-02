use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::Serialize;

use crate::asks::inside;
use crate::files::{MAX_BYTES, claim, unwritable};
use crate::keys::looks_like_a_key;
use crate::runtime::{self, Verdict};
use crate::study::named;

pub const MATERIALS: &str = "Study/materials";

const MAX_FILES: usize = 300;
const MAX_PASTED_BYTES: usize = 8 * 1024 * 1024;
const LINES_BEFORE_MORE: usize = 4;
const NAMES_LISTED: usize = 500;
const MAX_LOOKED_AT: usize = 5000;

#[derive(Debug, Default, Serialize)]
pub struct Listed {
    pub names: Vec<String>,
    pub files: usize,
    pub keys: usize,
}

#[derive(Debug, Default, Serialize)]
pub struct Added {
    pub said: Vec<String>,
    pub problems: Vec<String>,
    pub to_search: Vec<String>,
}

fn split_name(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(at) if at > 0 && at + 1 < name.len() => name.split_at(at),
        _ => (name, ""),
    }
}

fn clean_name(name: &str) -> String {
    let cleaned = name.replace(|c: char| c == '/' || c == ':' || c.is_control(), "-");
    let cleaned = cleaned.trim().trim_start_matches('.').trim();
    if cleaned.is_empty() {
        return "file".to_owned();
    }
    let (stem, ext) = split_name(cleaned);
    let most = 120usize.saturating_sub(ext.chars().count()).max(1);
    stem.chars().take(most).chain(ext.chars()).collect()
}

fn make_dir(root: &Path, relative: &Path) -> Result<PathBuf, String> {
    let place = inside(relative, root).ok_or_else(|| {
        let shown = relative.display();
        format!("{shown} leads outside this space, so nothing is added through it.")
    })?;
    let place = root.join(place);
    fs::create_dir_all(&place).map_err(unwritable)?;
    Ok(place)
}

fn claimed<T>(
    dir: &Path,
    name: &str,
    make: fn(PathBuf) -> io::Result<T>,
) -> Result<PathBuf, String> {
    claim(dir, split_name(&clean_name(name)), ' ', make)
}

fn saved_at(root: &Path, file: &Path) -> String {
    let relative = file.strip_prefix(root).unwrap_or(file);
    relative.to_string_lossy().into_owned()
}

fn copy_file(root: &Path, dir: &Path, source: &Path) -> Result<String, String> {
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
    let target = claimed(dir, &name, File::create_new)?;
    fs::copy(source, &target).map_err(|e| {
        let _ = fs::remove_file(&target);
        format!("\"{name}\" could not be copied: {e}.")
    })?;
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

fn copy_folder(root: &Path, materials: &Path, source: &Path) -> Vec<Result<String, String>> {
    let name = named(source);
    let mut found = Vec::new();
    files_under(source, MAX_FILES + 1, &mut found);
    if found.is_empty() {
        return vec![Err(format!("\"{name}\" has no files in it."))];
    }
    let folder = match claimed(materials, &name, fs::create_dir) {
        Ok(folder) => Path::new(MATERIALS).join(named(&folder)),
        Err(why) => return vec![Err(why)],
    };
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
        Err(why) => return report(vec![Err(why)], false),
    };
    let mut copied = Vec::new();
    for source in sources {
        if fs::symlink_metadata(source).is_ok_and(|found| found.is_dir()) {
            copied.extend(copy_folder(root, &materials, source));
        } else {
            copied.push(copy_file(root, &materials, source));
        }
    }
    report(copied, false)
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
    let target = claimed(
        &materials,
        &format!("Pasted text {stamp}.txt"),
        File::create_new,
    )?;
    fs::write(&target, text).map_err(|e| format!("The text could not be saved: {e}."))?;
    Ok(report(vec![Ok(saved_at(root, &target))], true))
}

fn name(saved: &str) -> String {
    named(Path::new(saved))
}

fn report(copied: Vec<Result<String, String>>, pasted: bool) -> Added {
    let mut said = Vec::new();
    let (mut to_search, mut problems, mut keys) = (Vec::new(), Vec::new(), 0);
    for one in copied {
        match one {
            Ok(saved) if looks_like_a_key(Path::new(&saved)) => keys += 1,
            Ok(saved) => to_search.push(saved),
            Err(problem) => problems.push(problem),
        }
    }
    match to_search.as_slice() {
        [] => {}
        [only] if pasted => said.push(format!("Saved your pasted text as \"{}\".", name(only))),
        [only] => said.push(format!("Added \"{}\" to {MATERIALS}.", name(only))),
        many => said.push(format!("Added {} files to {MATERIALS}.", many.len())),
    }
    match keys {
        0 => {}
        1 => said.push(
            "1 file looks like an answer key. It is added, and this window keeps it closed.".into(),
        ),
        _ => said.push(format!(
            "{keys} files look like answer keys. They are added, and this window keeps them closed."
        )),
    }
    Added {
        said,
        problems,
        to_search,
    }
}

pub fn search_says(root: &Path, saved: &[String]) -> Added {
    let mut found = Added::default();
    let Some(verdicts) = runtime::searchable(root, saved) else {
        return found;
    };
    let mut lines: Vec<String> = saved
        .iter()
        .zip(&verdicts)
        .filter_map(|(saved, verdict)| search_line(&name(saved), verdict))
        .collect();
    let more = lines.len().saturating_sub(LINES_BEFORE_MORE);
    lines.truncate(LINES_BEFORE_MORE);
    match (lines.len(), more) {
        (0, _) if saved.len() == 1 => found.said.push("Search can read it.".into()),
        (0, _) => found.said.push("Search can read all of it.".into()),
        (_, 0) => {}
        (_, 1) => lines.push("1 more file that search cannot read in full.".into()),
        (_, more) => lines.push(format!(
            "{more} more files that search cannot read in full."
        )),
    }
    found.problems = lines;
    found
}

fn search_line(name: &str, verdict: &Verdict) -> Option<String> {
    let ext = split_name(name).1.to_ascii_lowercase();
    Some(match verdict.reason.as_deref()? {
        "name_word" => format!(
            "Search leaves out \"{name}\" because its name has the word \"{}\". Rename it and add it again.",
            verdict.word.as_deref().unwrap_or("key")
        ),
        "unsupported_type" if ext.is_empty() => {
            format!("Search does not read \"{name}\". A PDF or a text file can be searched.")
        }
        "unsupported_type" => format!(
            "Search does not read {ext} files, so \"{name}\" cannot be searched. A PDF of it can be."
        ),
        _ => format!("\"{name}\": {}", verdict.detail.as_deref()?),
    })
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
            assert!(!format!("{added:?}").contains("answer key.pdf"));
            let copied = fs::read_to_string(root.path().join(place).join("week1/a.pdf")).unwrap();
            assert_eq!(copied, "week1/a.pdf");
        }
        let solutions = outside.path().join("Solutions");
        fs::create_dir(&solutions).unwrap();
        fs::write(solutions.join("ps1.pdf"), "x").unwrap();
        add(root.path(), &[solutions]);
        let listed = list(root.path());
        assert_eq!((listed.files, listed.keys), (4, 3));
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
        assert!(added.problems[0].contains("leads outside"), "{added:?}");
        assert!(add_text(root.path(), "words").is_err());
        assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 0);
    }
}
