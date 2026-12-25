use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use serde::Serialize;

use crate::keys::looks_like_a_key;
use crate::paths;
use crate::study::{enclosing_root, named};

const IMAGES: [&str; 9] = [
    "heic", "heif", "jpg", "jpeg", "png", "tif", "tiff", "webp", "bmp",
];
const DOCUMENTS: [&str; 11] = [
    "pdf", "png", "jpg", "jpeg", "gif", "webp", "md", "tex", "txt", "csv", "html",
];
const MAX_BYTES: u64 = 200 * 1024 * 1024;
const A_KEY: &str = "That looks like an answer key, so the window leaves it closed.";

static PASTED: AtomicU64 = AtomicU64::new(0);

fn extension(path: &Path) -> String {
    let ext = path.extension().unwrap_or_default();
    ext.to_string_lossy().to_ascii_lowercase()
}

fn stem(path: &Path) -> &OsStr {
    path.file_stem().unwrap_or_default()
}

fn safe_name(text: &OsStr) -> String {
    let safe = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    let name = text.to_string_lossy().replace(|c| !safe(c), "-");
    match name.trim_matches('-') {
        "" => "work".to_owned(),
        name => name.chars().take(48).collect(),
    }
}

fn claim(dir: &Path, stem: &str, ext: &str) -> Result<PathBuf, String> {
    let mut candidate = dir.join(format!("{stem}.{ext}"));
    let mut n = 1;
    loop {
        match File::create_new(&candidate) {
            Ok(_) => return Ok(candidate),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => n += 1,
            Err(e) => return Err(format!("This space could not be written to: {e}.")),
        }
        candidate = dir.join(format!("{stem}-{n}.{ext}"));
    }
}

fn copy_to(source: &Path, dir: &Path, stem: &str, ext: &str) -> Result<PathBuf, String> {
    let target = claim(dir, stem, ext)?;
    fs::copy(source, &target).map_err(|e| {
        let _ = fs::remove_file(&target);
        format!("The file could not be copied: {e}.")
    })?;
    Ok(target)
}

fn keep(root: &Path, group: &str, name: &Path, source: &Path) -> Result<String, String> {
    let relative = Path::new("Study/handed-in")
        .join(safe_name(group.as_ref()))
        .join(crate::clock::now().format("%Y-%m-%d").to_string());
    let dir = root.join(&relative);
    fs::create_dir_all(&dir).map_err(|e| format!("This space could not be written to: {e}."))?;
    let (stem, ext) = (safe_name(stem(name)), extension(name));
    let target = if ext == "pdf" {
        copy_to(source, &dir, &stem, "pdf")?
    } else {
        let target = claim(&dir, &stem, "jpg")?;
        if shrink(source, &target) {
            target
        } else {
            let _ = fs::remove_file(&target);
            copy_to(source, &dir, &stem, &ext)?
        }
    };
    Ok(relative.join(named(&target)).to_string_lossy().into_owned())
}

fn can_be_handed_in(ext: &str) -> bool {
    ext == "pdf" || IMAGES.contains(&ext)
}

pub fn hand_in(root: &Path, group: &str, source: &Path) -> Result<String, String> {
    if !can_be_handed_in(&extension(source)) {
        return Err("Attach a photo or a PDF.".into());
    }
    let size = fs::metadata(source)
        .map_err(|_| "That file could not be read.")?
        .len();
    if size > MAX_BYTES {
        return Err("That file is larger than 200 MB.".into());
    }
    keep(root, group, source, source)
}

pub fn hand_in_bytes(root: &Path, group: &str, name: &str, bytes: &[u8]) -> Result<String, String> {
    if bytes.len() as u64 > MAX_BYTES {
        return Err("That image is larger than 200 MB.".into());
    }
    let mut name = PathBuf::from(if name.is_empty() { "pasted" } else { name });
    if !can_be_handed_in(&extension(&name)) {
        name.set_extension("png");
    }
    let pasted = std::env::temp_dir().join(format!(
        "magnesium-paste-{}-{}.{}",
        std::process::id(),
        PASTED.fetch_add(1, Ordering::Relaxed),
        extension(&name)
    ));
    let result = fs::write(&pasted, bytes)
        .map_err(|e| format!("The image could not be kept: {e}."))
        .and_then(|()| keep(root, group, &name, &pasted));
    let _ = fs::remove_file(&pasted);
    result
}

fn shrink(source: &Path, target: &Path) -> bool {
    let Some(sips) = paths::find_program("sips") else {
        return false;
    };
    let mut command = Command::new(sips);
    command
        .args(["-s", "format", "jpeg", "-s", "formatOptions", "80"])
        .args(["-Z", "2200"])
        .arg(source)
        .arg("--out")
        .arg(target);
    paths::run(command, Duration::from_secs(60)).is_ok()
        && fs::metadata(target).is_ok_and(|kept| kept.is_file() && kept.len() > 0)
}

fn without_a_folder_put_in_front(root: &Path, given: &Path) -> Option<PathBuf> {
    let parts: Vec<&OsStr> = given
        .components()
        .map(|part| match part {
            std::path::Component::Normal(name) => Some(name),
            _ => None,
        })
        .collect::<Option<_>>()?;
    let called = |at: usize, name: Option<&OsStr>| {
        parts
            .get(at)
            .zip(name)
            .is_some_and(|(part, name)| part.eq_ignore_ascii_case(name))
    };
    let own = usize::from(called(0, root.file_name()));
    let study = if called(own, Some(OsStr::new("Study"))) {
        2
    } else {
        0
    };
    (1..=own + study)
        .filter(|skipped| *skipped < parts.len())
        .find_map(|skipped| {
            let rest: PathBuf = parts[skipped..].iter().collect();
            let named = skipped + usize::from(parts.len() - skipped > 1);
            let folder: PathBuf = parts[..named].iter().collect();
            let place = root.join(rest);
            (!root.join(folder).exists() && place.is_file()).then_some(place)
        })
}

pub fn inside(root: &Path, path: &str) -> Result<PathBuf, String> {
    let given = Path::new(path.trim());
    let joined = root.join(given);
    let joined = if joined.exists() {
        joined
    } else {
        without_a_folder_put_in_front(root, given).unwrap_or(joined)
    };
    let resolved = joined
        .canonicalize()
        .map_err(|_| "That file does not exist.".to_owned())?;
    let root = root.canonicalize().map_err(|e| e.to_string())?;
    if !resolved.starts_with(&root) {
        return Err("That file is outside this space.".into());
    }
    Ok(resolved)
}

fn stays_closed(path: &Path) -> bool {
    !path.starts_with("Study/handed-in/working") && looks_like_a_key(path)
}

fn unlocked(root: &Path, path: &str) -> Result<PathBuf, String> {
    let resolved = inside(root, path)?;
    let root = enclosing_root(&root.canonicalize().map_err(|e| e.to_string())?);
    if stays_closed(resolved.strip_prefix(root).unwrap_or(&resolved)) {
        return Err(A_KEY.into());
    }
    Ok(resolved)
}

pub fn openable(root: &Path, path: &str) -> Result<PathBuf, String> {
    let file = unlocked(root, path)?;
    if !file.is_file() || !DOCUMENTS.contains(&extension(&file).as_str()) {
        return Err(
            "The window only opens documents, web pages and images: PDF, HTML, PNG, JPEG, GIF, WebP, Markdown, TeX, text and CSV."
                .into(),
        );
    }
    Ok(file)
}

pub fn open(root: &Path, path: &str) -> Result<(), String> {
    hand_to_system(openable(root, path)?.as_os_str())
}

pub fn hand_to_system(target: &OsStr) -> Result<(), String> {
    let opener = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let mut child = Command::new(opener)
        .arg(target)
        .spawn()
        .map_err(|e| format!("It could not be opened: {e}."))?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

const TEXT_SOURCES: [&str; 18] = [
    "txt", "md", "markdown", "mdx", "qmd", "rmd", "tex", "csv", "html", "htm", "json", "rst",
    "adoc", "ipynb", "toml", "xml", "yaml", "yml",
];
const CODE_SOURCES: [&str; 56] = [
    "hs", "lhs", "elm", "ml", "mli", "rkt", "scm", "lisp", "clj", "ex", "exs", "erl", "scala",
    "lean", "v", "agda", "pl", "py", "r", "jl", "m", "java", "kt", "c", "h", "cc", "cpp", "hpp",
    "cs", "go", "rs", "swift", "js", "jsx", "ts", "tsx", "rb", "php", "sql", "s", "asm", "bib",
    "bash", "cjs", "css", "cts", "fish", "kts", "less", "mjs", "mts", "ps1", "scss", "sh", "zsh",
    "cabal",
];
const MAX_TEXT_BYTES: u64 = 1024 * 1024;
const MAX_PDF_BYTES: u64 = 64 * 1024 * 1024;
const MAX_IMAGE_BYTES: u64 = 20 * 1024 * 1024;

#[derive(Clone, Debug, Default, Serialize)]
pub struct Source {
    pub kind: &'static str,
    pub text: Option<String>,
    pub truncated: bool,
    pub image: Option<String>,
}

pub fn shareable(root: &Path, path: &str) -> Result<PathBuf, String> {
    let given = Path::new(path.trim());
    if !given.is_absolute() && stays_closed(given) {
        return Err(A_KEY.into());
    }
    let file = unlocked(root, path)?;
    if !file.is_file() {
        return Err("That is not a file.".into());
    }
    Ok(file)
}

fn size(file: &Path) -> Result<u64, String> {
    fs::metadata(file)
        .map(|found| found.len())
        .map_err(|e| e.to_string())
}

fn small_enough_pdf(file: &Path) -> Result<(), String> {
    if size(file)? > MAX_PDF_BYTES {
        return Err("That PDF is larger than 64 MB.".into());
    }
    Ok(())
}

fn decoded(bytes: &[u8]) -> String {
    let wide = |from: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = bytes[2..]
            .as_chunks()
            .0
            .iter()
            .map(|&pair| from(pair))
            .collect();
        String::from_utf16_lossy(&units)
    };
    match bytes {
        [0xff, 0xfe, ..] => wide(u16::from_le_bytes),
        [0xfe, 0xff, ..] => wide(u16::from_be_bytes),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

pub fn source(root: &Path, path: &str) -> Result<Source, String> {
    let file = shareable(root, path)?;
    let ext = extension(&file);
    let mut source = Source::default();
    match ext.as_str() {
        "pdf" => {
            small_enough_pdf(&file)?;
            source.kind = "pdf";
        }
        "png" | "jpg" | "jpeg" | "gif" | "webp" => {
            source.kind = "image";
            source.image = Some(picture(&file)?);
        }
        ext if TEXT_SOURCES.contains(&ext) || CODE_SOURCES.contains(&ext) => {
            let mut bytes = Vec::new();
            File::open(&file)
                .and_then(|file| file.take(MAX_TEXT_BYTES).read_to_end(&mut bytes))
                .map_err(|e| e.to_string())?;
            source.kind = "text";
            source.text = Some(decoded(&bytes));
            source.truncated = size(&file)? > MAX_TEXT_BYTES;
        }
        _ => {
            return Err(
                "The window shows PDFs, text, code and images beside a lesson. Other files stay closed."
                    .into(),
            );
        }
    }
    Ok(source)
}

pub fn source_pdf(root: &Path, path: &str) -> Result<Vec<u8>, String> {
    let file = shareable(root, path)?;
    if extension(&file) != "pdf" {
        return Err("That is not a PDF.".into());
    }
    small_enough_pdf(&file)?;
    let bytes = fs::read(&file).map_err(|_| "That file could not be read.")?;
    let start = &bytes[..bytes.len().min(1024)];
    if !start.windows(4).any(|four| four == b"%PDF") {
        return Err("That file is not a PDF.".into());
    }
    Ok(bytes)
}

pub fn image(root: &Path, path: &str) -> Result<String, String> {
    picture(&unlocked(root, path)?)
}

fn picture(file: &Path) -> Result<String, String> {
    let kind = match extension(file).as_str() {
        "png" => "png",
        "jpg" | "jpeg" => "jpeg",
        "gif" => "gif",
        "webp" => "webp",
        "svg" => "svg+xml",
        _ => return Err("That is not an image the window can show.".into()),
    };
    if size(file)? > MAX_IMAGE_BYTES {
        return Err("That image is larger than 20 MB.".into());
    }
    let bytes = fs::read(file).map_err(|e| e.to_string())?;
    Ok(format!("data:image/{kind};base64,{}", base64(&bytes)))
}

pub fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let byte = |at: usize| u32::from(chunk.get(at).copied().unwrap_or(0));
        let word = (byte(0) << 16) | (byte(1) << 8) | byte(2);
        for at in 0..4 {
            out.push(if at <= chunk.len() {
                TABLE[(word >> (18 - 6 * at)) as usize & 63] as char
            } else {
                '='
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG: &[u8] = &[
        0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f,
        0x15, 0xc4, 0x89, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x78, 0xda, 0x63, 0xfc,
        0xcf, 0xc0, 0x50, 0x0f, 0x00, 0x04, 0x85, 0x01, 0x80, 0x84, 0xa9, 0x8c, 0x21, 0x00, 0x00,
        0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
    ];

    fn course(files: &[&str]) -> tempfile::TempDir {
        let root = tempfile::tempdir().unwrap();
        for file in files {
            let path = root.path().join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, b"%PDF-1.4").unwrap();
        }
        root
    }

    #[test]
    fn work_handed_in_at_once_is_all_kept_and_its_original_stays() {
        let root = course(&["My answers (1).pdf"]);
        let source = root.path().join("My answers (1).pdf");
        let first = hand_in(root.path(), "Paper B", &source).unwrap();
        let second = hand_in(root.path(), "Paper B", &source).unwrap();
        assert!(first.starts_with("Study/handed-in/Paper-B/"), "{first}");
        assert!(first.ends_with("My-answers--1.pdf"), "{first}");
        assert_ne!(first, second);
        assert!(source.is_file());
        let mut kept: Vec<String> = std::thread::scope(|scope| {
            let photos: Vec<_> = (0..8)
                .map(|_| scope.spawn(|| hand_in_bytes(root.path(), "Paper B", "Photo.png", PNG)))
                .collect();
            photos
                .into_iter()
                .map(|photo| photo.join().unwrap().unwrap())
                .collect()
        });
        kept.extend([first, second]);
        for path in &kept {
            assert!(fs::metadata(root.path().join(path)).unwrap().len() > 0);
        }
        let day = root.path().join(&kept[0]);
        let listed = fs::read_dir(day.parent().unwrap()).unwrap().count();
        assert_eq!(listed, kept.len());
    }

    #[test]
    fn nothing_outside_the_course_and_no_answer_key_is_shown_opened_or_shared() {
        let root = course(&[
            "Study/slides.pdf",
            "Study/Midterm solutions.pdf",
            "Study/answer-key.png",
            "Study/keys/week4.pdf",
            "Study/run.command",
        ]);
        let outside = course(&["secret.pdf", "secret.png"]);
        let study = root.path().join("Study");
        for (target, link) in [
            (outside.path().join("secret.pdf"), "link.pdf"),
            (study.join("Midterm solutions.pdf"), "innocent.pdf"),
            (study.join("slides.pdf"), "the-key.pdf"),
        ] {
            std::os::unix::fs::symlink(target, study.join(link)).unwrap();
        }
        let secret = outside.path().join("secret");
        let around = format!("../{}/secret", named(outside.path()));
        for closed in [
            "Study/Midterm solutions.pdf",
            "Study/answer-key.png",
            "Study/keys/week4.pdf",
            "Study/link.pdf",
            "Study/innocent.pdf",
            "Study/the-key.pdf",
            "Study/missing.pdf",
            "Study",
            &format!("{around}.pdf"),
            &format!("{around}.png"),
            &format!("{}.pdf", secret.display()),
            &format!("{}.png", secret.display()),
        ] {
            assert!(shareable(root.path(), closed).is_err(), "{closed} shared");
            assert!(source(root.path(), closed).is_err(), "{closed} shown");
            assert!(source_pdf(root.path(), closed).is_err(), "{closed} read");
            assert!(image(root.path(), closed).is_err(), "{closed} drawn");
            if closed != "Study/the-key.pdf" {
                assert!(openable(root.path(), closed).is_err(), "{closed} opened");
            }
        }
        assert!(openable(root.path(), "Study/run.command").is_err());
        assert!(openable(root.path(), "Study/slides.pdf").is_ok());
        assert_eq!(
            source_pdf(root.path(), "Study/slides.pdf").unwrap(),
            b"%PDF-1.4"
        );
    }

    #[test]
    fn a_course_in_a_folder_of_solutions_and_the_learners_own_answers_are_no_key() {
        let parent = course(&[
            "Solutions/Course/Study/fig.png",
            "Solutions/Course/Study/answer-key.png",
            "Solutions/Course/Study/handed-in/working/2026-12-01/My-answers.png",
            "Solutions/Course/Study/handed-in/attached/2026-12-01/Test-1-Solutions.png",
        ]);
        let root = parent.path().join("Solutions/Course");
        let shown = |path: &str| {
            let drawn = image(&root, path).is_ok();
            assert_eq!(source(&root, path).is_ok(), drawn, "{path}");
            drawn
        };
        assert!(shown("Study/fig.png"));
        assert!(shown("Study/handed-in/working/2026-12-01/My-answers.png"));
        assert!(!shown("Study/answer-key.png"));
        assert!(!shown(
            "Study/handed-in/attached/2026-12-01/Test-1-Solutions.png"
        ));
    }

    #[test]
    fn a_pdf_after_blank_lines_and_a_utf_16_note_open_as_what_they_are() {
        let root = course(&[]);
        fs::write(root.path().join("syllabus.pdf"), "\n\n\n%PDF-1.4").unwrap();
        assert!(source_pdf(root.path(), "syllabus.pdf").is_ok());
        for order in [u16::to_le_bytes, u16::to_be_bytes] {
            let note = "\u{feff}caf\u{e9}".encode_utf16().flat_map(order);
            fs::write(root.path().join("notes.txt"), note.collect::<Vec<_>>()).unwrap();
            let shown = source(root.path(), "notes.txt").unwrap().text;
            assert_eq!(shown.as_deref(), Some("caf\u{e9}"));
        }
    }

    #[test]
    fn a_citation_with_folders_put_in_front_opens_that_file_and_no_other() {
        let parent = course(&[
            "Statistics/notes.md",
            "Statistics/papers/A.pdf",
            "Statistics/Study/final/papers/B.pdf",
            "Statistics/Materials/Week 5/slides.md",
        ]);
        let root = parent.path().join("Statistics");
        for cited in [
            "Week 5/notes.md",
            "Study/notes.md",
            "Study/final/notes.md",
            "Study/final/papers/2025/A.pdf",
            "Other/Materials/Week 5/slides.md",
        ] {
            let refused = source(&root, cited).unwrap_err();
            assert_eq!(refused, "That file does not exist.", "{cited}");
        }
        for (cited, found) in [
            ("Study/stats/notes.md", "notes.md"),
            ("Statistics/notes.md", "notes.md"),
            ("Study/Materials/Week 5/slides.md", "slides.md"),
            (
                "statistics/study/final/Materials/Week 5/slides.md",
                "slides.md",
            ),
        ] {
            assert_eq!(named(&shareable(&root, cited).unwrap()), found, "{cited}");
        }
    }
}
