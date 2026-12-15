use std::ffi::OsStr;
use std::fs::{self, OpenOptions};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use chrono::Local;
use serde::Serialize;

use crate::paths;
use crate::study::looks_like_a_key;

const IMAGES: [&str; 9] = [
    "heic", "heif", "jpg", "jpeg", "png", "tif", "tiff", "webp", "bmp",
];
const MAX_BYTES: u64 = 200 * 1024 * 1024;
const MOST_COPIES: u32 = 10_000;
static SCRATCH: AtomicU64 = AtomicU64::new(0);
const DOCUMENTS: [&str; 11] = [
    "pdf", "png", "jpg", "jpeg", "gif", "webp", "md", "tex", "txt", "csv", "html",
];

fn extension(path: &Path) -> String {
    path.extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default()
}

fn safe_name(text: &str) -> String {
    let name: String = text
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let name = name.trim_matches('-').to_owned();
    if name.is_empty() {
        "work".to_owned()
    } else {
        name.chars().take(48).collect()
    }
}

fn claim(dir: &Path, stem: &str, ext: &str) -> Result<PathBuf, String> {
    let candidates = std::iter::once(dir.join(format!("{stem}.{ext}")))
        .chain((2..MOST_COPIES).map(|n| dir.join(format!("{stem}-{n}.{ext}"))));
    for candidate in candidates {
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(_) => return Ok(candidate),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("This space could not be written to: {e}.")),
        }
    }
    Err("This space already holds too many files of that name.".into())
}

fn copy_to(source: &Path, dir: &Path, stem: &str, ext: &str) -> Result<PathBuf, String> {
    let target = claim(dir, stem, ext)?;
    match fs::copy(source, &target) {
        Ok(_) => Ok(target),
        Err(e) => {
            let _ = fs::remove_file(&target);
            Err(format!("The file could not be copied: {e}."))
        }
    }
}

pub fn hand_in(root: &Path, group: &str, source: &Path) -> Result<String, String> {
    let ext = extension(source);
    let is_image = IMAGES.contains(&ext.as_str());
    if !is_image && ext != "pdf" {
        return Err("Attach a photo or a PDF.".into());
    }
    let size = fs::metadata(source)
        .map_err(|_| "That file could not be read.".to_owned())?
        .len();
    if size > MAX_BYTES {
        return Err("That file is larger than 200 MB.".into());
    }
    let day = Local::now().format("%Y-%m-%d").to_string();
    let relative = PathBuf::from("Study")
        .join("handed-in")
        .join(safe_name(group))
        .join(day);
    let dir = root.join(&relative);
    fs::create_dir_all(&dir).map_err(|e| format!("This space could not be written to: {e}."))?;
    let stem = safe_name(
        &source
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default(),
    );
    let target = if is_image {
        let target = claim(&dir, &stem, "jpg")?;
        if shrink(source, &target) {
            target
        } else {
            let _ = fs::remove_file(&target);
            copy_to(source, &dir, &stem, &ext)?
        }
    } else {
        copy_to(source, &dir, &stem, "pdf")?
    };
    let name = target
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    Ok(relative.join(name).to_string_lossy().into_owned())
}

pub fn hand_in_bytes(root: &Path, group: &str, name: &str, bytes: &[u8]) -> Result<String, String> {
    if bytes.len() as u64 > MAX_BYTES {
        return Err("That image is larger than 200 MB.".into());
    }
    let ext = extension(Path::new(name));
    let ext = if IMAGES.contains(&ext.as_str()) || ext == "pdf" {
        ext
    } else {
        "png".to_owned()
    };
    let stem = safe_name(
        &Path::new(name)
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "pasted".into()),
    );
    let scratch = std::env::temp_dir().join(format!(
        "magnesium-paste-{}-{}-{}",
        std::process::id(),
        Local::now().timestamp_millis(),
        SCRATCH.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&scratch).map_err(|e| format!("The image could not be kept: {e}."))?;
    let file = scratch.join(format!(
        "{}.{ext}",
        if stem.is_empty() { "pasted" } else { &stem }
    ));
    let result = fs::write(&file, bytes)
        .map_err(|e| format!("The image could not be kept: {e}."))
        .and_then(|()| hand_in(root, group, &file));
    let _ = fs::remove_dir_all(&scratch);
    result
}

fn shrink(source: &Path, target: &Path) -> bool {
    let Some(sips) = paths::find_program("sips").or_else(|| {
        let system = PathBuf::from("/usr/bin/sips");
        system.is_file().then_some(system)
    }) else {
        return false;
    };
    let mut command = Command::new(sips);
    command
        .args([
            "-s",
            "format",
            "jpeg",
            "-s",
            "formatOptions",
            "80",
            "-Z",
            "2200",
        ])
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

pub fn openable(root: &Path, path: &str) -> Result<PathBuf, String> {
    let resolved = inside(root, path)?;
    if looks_like_a_key(&resolved) {
        return Err("That looks like an answer key, so the window leaves it closed.".into());
    }
    if !resolved.is_file() || !DOCUMENTS.contains(&extension(&resolved).as_str()) {
        return Err(
            "The window only opens documents, web pages and images: PDF, HTML, PNG, JPEG, GIF, WebP, Markdown, TeX, text and CSV."
                .into(),
        );
    }
    Ok(resolved)
}

pub fn open(root: &Path, path: &str) -> Result<(), String> {
    launch(&openable(root, path)?)
}

pub fn launch(resolved: &Path) -> Result<(), String> {
    let opener = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let mut child = Command::new(opener)
        .arg(resolved)
        .spawn()
        .map_err(|e| format!("The file could not be opened: {e}."))?;
    if cfg!(target_os = "macos") {
        let _ = child.wait();
    } else {
        std::thread::spawn(move || child.wait());
    }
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

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct Source {
    pub name: String,
    pub kind: &'static str,
    pub text: Option<String>,
    pub truncated: bool,
    pub image: Option<String>,
}

fn source_file(root: &Path, path: &str) -> Result<(PathBuf, String), String> {
    let given = path.trim();
    if !Path::new(given).is_absolute() && looks_like_a_key(Path::new(given)) {
        return Err("That looks like an answer key, so the window leaves it closed.".into());
    }
    let resolved = inside(root, given)?;
    let canonical_root = root.canonicalize().map_err(|e| e.to_string())?;
    let relative = resolved.strip_prefix(&canonical_root).unwrap_or(&resolved);
    if looks_like_a_key(relative) {
        return Err("That looks like an answer key, so the window leaves it closed.".into());
    }
    if !resolved.is_file() {
        return Err("That is not a file.".into());
    }
    Ok((resolved.clone(), extension(&resolved)))
}

pub fn shareable(root: &Path, path: &str) -> Result<PathBuf, String> {
    source_file(root, path).map(|(file, _)| file)
}

pub fn source(root: &Path, path: &str) -> Result<Source, String> {
    let (file, ext) = source_file(root, path)?;
    let name = file
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let head = |kind| Source {
        name: name.clone(),
        kind,
        text: None,
        truncated: false,
        image: None,
    };
    if ext == "pdf" {
        let size = fs::metadata(&file).map_err(|e| e.to_string())?.len();
        if size > MAX_PDF_BYTES {
            return Err("That PDF is larger than 64 MB.".into());
        }
        return Ok(head("pdf"));
    }
    if TEXT_SOURCES.contains(&ext.as_str()) || CODE_SOURCES.contains(&ext.as_str()) {
        let size = fs::metadata(&file).map_err(|e| e.to_string())?.len();
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(
            &mut std::io::Read::take(
                fs::File::open(&file).map_err(|e| e.to_string())?,
                MAX_TEXT_BYTES,
            ),
            &mut bytes,
        )
        .map_err(|e| e.to_string())?;
        return Ok(Source {
            text: Some(String::from_utf8_lossy(&bytes).into_owned()),
            truncated: size > MAX_TEXT_BYTES,
            ..head("text")
        });
    }
    if matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp") {
        let shown = file
            .strip_prefix(root.canonicalize().map_err(|e| e.to_string())?)
            .unwrap_or(&file);
        return Ok(Source {
            image: Some(image(root, &shown.to_string_lossy())?),
            ..head("image")
        });
    }
    Err(
        "The window shows PDFs, text, code and images beside a lesson. Other files stay closed."
            .into(),
    )
}

pub fn source_pdf(root: &Path, path: &str) -> Result<Vec<u8>, String> {
    let (file, ext) = source_file(root, path)?;
    if ext != "pdf" {
        return Err("That is not a PDF.".into());
    }
    if fs::metadata(&file).map_err(|e| e.to_string())?.len() > MAX_PDF_BYTES {
        return Err("That PDF is larger than 64 MB.".into());
    }
    let bytes = fs::read(&file).map_err(|_| "That file could not be read.".to_owned())?;
    if !bytes.starts_with(b"%PDF") {
        return Err("That file is not a PDF.".into());
    }
    Ok(bytes)
}

pub fn image(root: &Path, path: &str) -> Result<String, String> {
    let resolved = inside(root, path)?;
    if looks_like_a_key(&resolved) {
        return Err("That looks like an answer key.".into());
    }
    let mime = match extension(&resolved).as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        _ => return Err("That is not an image the window can show.".into()),
    };
    if fs::metadata(&resolved).map_err(|e| e.to_string())?.len() > 20 * 1024 * 1024 {
        return Err("That image is larger than 20 MB.".into());
    }
    let bytes = fs::read(&resolved).map_err(|e| e.to_string())?;
    Ok(format!("data:{mime};base64,{}", base64(&bytes)))
}

fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        out.push(TABLE[(n >> 18) as usize & 63] as char);
        out.push(TABLE[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            TABLE[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_the_standard() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn a_pdf_is_copied_into_the_study_folder() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let source = outside.path().join("My answers (1).pdf");
        fs::write(&source, b"%PDF-1.4").unwrap();
        let first = hand_in(root.path(), "Paper B", &source).unwrap();
        let second = hand_in(root.path(), "Paper B", &source).unwrap();
        assert!(first.starts_with("Study/handed-in/Paper-B/"));
        assert!(first.ends_with("My-answers--1.pdf"), "{first}");
        assert_ne!(first, second, "a second copy never overwrites the first");
        assert!(root.path().join(&first).is_file());
        assert!(source.is_file(), "the original stays where it was");
    }

    #[test]
    fn pictures_saved_at_once_never_share_a_name() {
        let root = tempfile::tempdir().unwrap();
        let png: &[u8] = &[
            0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48,
            0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00,
            0x00, 0x1f, 0x15, 0xc4, 0x89, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x78,
            0xda, 0x63, 0xfc, 0xcf, 0xc0, 0x50, 0x0f, 0x00, 0x04, 0x85, 0x01, 0x80, 0x84, 0xa9,
            0x8c, 0x21, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
        ];
        let saved: Vec<String> = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..8)
                .map(|_| scope.spawn(|| hand_in_bytes(root.path(), "attached", "Photo.png", png)))
                .collect();
            handles
                .into_iter()
                .map(|handle| handle.join().unwrap().unwrap())
                .collect()
        });
        let distinct: std::collections::HashSet<&String> = saved.iter().collect();
        assert_eq!(distinct.len(), saved.len(), "{saved:?}");
        for path in &saved {
            let kept = fs::metadata(root.path().join(path)).unwrap();
            assert!(kept.len() > 0, "{path} is empty");
        }
        let day_dir = root.path().join(&saved[0]);
        let listed = fs::read_dir(day_dir.parent().unwrap()).unwrap().count();
        assert_eq!(listed, saved.len(), "no empty claims are left behind");
    }

    #[test]
    fn other_kinds_of_file_are_refused() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("notes.docx");
        fs::write(&source, b"x").unwrap();
        assert!(hand_in(root.path(), "work", &source).is_err());
    }

    #[test]
    fn a_path_outside_the_folder_is_refused_and_a_key_stays_closed() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        fs::write(outside.path().join("secret.png"), b"x").unwrap();
        let escape = format!(
            "../{}/secret.png",
            outside.path().file_name().unwrap().to_string_lossy()
        );
        assert!(inside(root.path(), &escape).is_err());
        assert!(
            inside(
                root.path(),
                &outside.path().join("secret.png").to_string_lossy()
            )
            .is_err()
        );

        fs::create_dir_all(root.path().join("Study/m/papers")).unwrap();
        fs::write(root.path().join("Study/m/papers/PaperB-key.pdf"), b"x").unwrap();
        let refused = open(root.path(), "Study/m/papers/PaperB-key.pdf").unwrap_err();
        assert!(refused.contains("answer key"));
    }

    #[test]
    fn a_large_image_is_refused_before_it_is_read() {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("big.png");
        fs::File::create(&path)
            .unwrap()
            .set_len(21 * 1024 * 1024)
            .unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
        let refused = image(root.path(), "big.png").unwrap_err();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(refused.contains("larger than 20 MB"), "{refused}");
    }

    #[test]
    fn only_documents_and_images_are_opened() {
        let root = tempfile::tempdir().unwrap();
        let notes = root.path().join("Study/notes");
        fs::create_dir_all(&notes).unwrap();
        for name in [
            "a.pdf",
            "b.PNG",
            "c.jpg",
            "d.jpeg",
            "e.gif",
            "f.webp",
            "g.md",
            "h.txt",
            "i.tex",
            "j.csv",
            "paper.html",
        ] {
            fs::write(notes.join(name), b"x").unwrap();
            let path = format!("Study/notes/{name}");
            assert!(openable(root.path(), &path).is_ok(), "{name} should open");
        }
        fs::create_dir_all(notes.join("Tool.app/Contents")).unwrap();
        fs::create_dir_all(notes.join("folder.pdf")).unwrap();
        for name in [
            "run.command",
            "run.sh",
            "script.js",
            "link.webloc",
            "flow.workflow",
            "README",
        ] {
            fs::write(notes.join(name), b"x").unwrap();
        }
        for name in [
            "run.command",
            "run.sh",
            "script.js",
            "link.webloc",
            "flow.workflow",
            "README",
            "Tool.app",
            "folder.pdf",
            ".",
        ] {
            let path = format!("Study/notes/{name}");
            let refused = openable(root.path(), &path).unwrap_err();
            assert!(refused.contains("only opens"), "{name}: {refused}");
        }
    }

    #[test]
    fn a_document_is_shared_as_its_own_file_and_never_a_key() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let papers = root.path().join("Study/midterm-2/papers");
        fs::create_dir_all(&papers).unwrap();
        fs::write(papers.join("Paper2-Medium.pdf"), b"%PDF-1.4").unwrap();
        fs::write(papers.join("Paper2-Medium-KEY.pdf"), b"%PDF-1.4").unwrap();
        fs::write(outside.path().join("secret.pdf"), b"%PDF-1.4").unwrap();
        std::os::unix::fs::symlink(
            papers.join("Paper2-Medium-KEY.pdf"),
            papers.join("innocent.pdf"),
        )
        .unwrap();

        let shared = shareable(root.path(), "Study/midterm-2/papers/Paper2-Medium.pdf").unwrap();
        assert_eq!(
            shared,
            papers.join("Paper2-Medium.pdf").canonicalize().unwrap()
        );
        for refused in [
            "Study/midterm-2/papers/Paper2-Medium-KEY.pdf",
            "Study/midterm-2/papers/innocent.pdf",
            "../secret.pdf",
            outside.path().join("secret.pdf").to_str().unwrap(),
            "Study/midterm-2/papers",
        ] {
            assert!(
                shareable(root.path(), refused).is_err(),
                "{refused} was shared"
            );
        }
    }

    #[test]
    fn a_cited_source_opens_inside_the_study_folder_and_never_a_key() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let dir = root.path().join("Study/stats");
        fs::create_dir_all(dir.join("keys")).unwrap();
        fs::write(dir.join("week4-slides.pdf"), b"%PDF-1.4 slides").unwrap();
        fs::write(dir.join("notes.md"), "# Bayes\nprior").unwrap();
        fs::write(dir.join("Midterm solutions.pdf"), b"%PDF-1.4").unwrap();
        fs::write(dir.join("answer-key.txt"), b"x").unwrap();
        fs::write(dir.join("keys/week4.pdf"), b"%PDF-1.4").unwrap();
        fs::write(dir.join("not-really.pdf"), b"plain text").unwrap();
        fs::write(outside.path().join("secret.pdf"), b"%PDF-1.4").unwrap();
        std::os::unix::fs::symlink(outside.path().join("secret.pdf"), dir.join("link.pdf"))
            .unwrap();
        std::os::unix::fs::symlink(dir.join("Midterm solutions.pdf"), dir.join("innocent.pdf"))
            .unwrap();
        std::os::unix::fs::symlink(dir.join("notes.md"), dir.join("the-key.md")).unwrap();

        let slides = source(root.path(), "Study/stats/week4-slides.pdf").unwrap();
        assert_eq!(
            (slides.kind, slides.name.as_str()),
            ("pdf", "week4-slides.pdf")
        );
        assert_eq!(
            source_pdf(root.path(), "Study/stats/week4-slides.pdf").unwrap(),
            b"%PDF-1.4 slides"
        );
        let notes = source(root.path(), "Study/stats/notes.md").unwrap();
        assert_eq!(
            (notes.kind, notes.text.as_deref()),
            ("text", Some("# Bayes\nprior"))
        );
        assert!(source_pdf(root.path(), "Study/stats/notes.md").is_err());
        assert!(source_pdf(root.path(), "Study/stats/not-really.pdf").is_err());

        for key in [
            "Study/stats/Midterm solutions.pdf",
            "Study/stats/answer-key.txt",
            "Study/stats/keys/week4.pdf",
            "Study/stats/innocent.pdf",
            "Study/stats/the-key.md",
            "study/stats/ANSWER-KEY.txt",
        ] {
            let refused = source(root.path(), key).unwrap_err();
            let refused_pdf = source_pdf(root.path(), key).unwrap_err();
            assert!(
                refused.contains("answer key") || refused.contains("does not exist"),
                "{key}: {refused}"
            );
            assert!(
                refused_pdf.contains("answer key")
                    || refused_pdf.contains("does not exist")
                    || refused_pdf.contains("not a PDF"),
                "{key}: {refused_pdf}"
            );
        }
        assert!(
            source(root.path(), "Study/stats/innocent.pdf")
                .unwrap_err()
                .contains("answer key")
        );

        assert!(source(root.path(), "../secret.pdf").is_err());
        assert!(
            source(
                root.path(),
                &outside.path().join("secret.pdf").to_string_lossy()
            )
            .is_err()
        );
        assert!(
            source(root.path(), "Study/stats/link.pdf")
                .unwrap_err()
                .contains("outside")
        );
        assert!(source_pdf(root.path(), "Study/stats/link.pdf").is_err());
        assert!(source(root.path(), "Study/stats/missing.pdf").is_err());
        assert!(source(root.path(), "Study/stats").is_err());
    }

    #[test]
    fn a_cited_source_is_found_when_folders_were_put_in_front_of_its_path() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        fs::create_dir_all(root.path().join("Materials/Lecture Slides")).unwrap();
        fs::write(
            root.path().join("Materials/Lecture Slides/Lecture 3.pdf"),
            b"%PDF-1.4",
        )
        .unwrap();
        fs::write(root.path().join("Materials/answer-key.txt"), b"x").unwrap();
        fs::write(outside.path().join("secret.pdf"), b"%PDF-1.4").unwrap();
        for cited in [
            "Materials/Lecture Slides/Lecture 3.pdf",
            "Study/Materials/Lecture Slides/Lecture 3.pdf",
            "Study/final/Materials/Lecture Slides/Lecture 3.pdf",
        ] {
            assert!(source(root.path(), cited).is_ok(), "{cited}");
        }
        assert!(
            source(root.path(), "Study/Lecture 4.pdf")
                .unwrap_err()
                .contains("does not exist")
        );
        assert!(
            source(root.path(), "Study/Materials/answer-key.txt")
                .unwrap_err()
                .contains("answer key")
        );
        let around = format!(
            "Study/../../{}/secret.pdf",
            outside.path().file_name().unwrap().to_string_lossy()
        );
        assert!(source(root.path(), &around).is_err());
    }

    #[test]
    fn a_path_that_names_no_file_opens_no_other_file_of_that_name() {
        let parent = tempfile::tempdir().unwrap();
        let root = parent.path().join("Statistics");
        for (path, text) in [
            ("notes.md", "the root's"),
            ("papers/A.pdf", "%PDF-1.4"),
            ("Study/final/papers/B.pdf", "%PDF-1.4"),
            ("Materials/Week 5/slides.md", "week five"),
        ] {
            let path = root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        for cited in [
            "Week 5/notes.md",
            "Materials/notes.md",
            "Study/notes.md",
            "Study/final/notes.md",
            "Study/final/papers/A.pdf",
            "Study/final/papers/2025/A.pdf",
            "Other/Materials/Week 5/slides.md",
            "Study/Materials",
        ] {
            let refused = source(&root, cited).unwrap_err();
            assert!(refused.contains("does not exist"), "{cited}: {refused}");
        }
        for (cited, text) in [
            ("Study/stats/notes.md", "the root's"),
            ("Statistics/notes.md", "the root's"),
            ("Study/Materials/Week 5/slides.md", "week five"),
            ("Study/final/Materials/Week 5/slides.md", "week five"),
            ("Statistics/Materials/Week 5/slides.md", "week five"),
            (
                "statistics/study/final/Materials/Week 5/slides.md",
                "week five",
            ),
        ] {
            assert_eq!(
                source(&root, cited).unwrap().text.as_deref(),
                Some(text),
                "{cited}"
            );
        }
    }

    #[test]
    fn a_code_file_a_lesson_cites_is_shown_as_its_text() {
        let root = tempfile::tempdir().unwrap();
        fs::create_dir_all(root.path().join("labs")).unwrap();
        fs::write(root.path().join("labs/State.hs"), "next = STC step\n").unwrap();
        let shown = source(root.path(), "labs/State.hs").unwrap();
        assert_eq!(
            (shown.kind, shown.text.as_deref()),
            ("text", Some("next = STC step\n"))
        );
    }

    #[test]
    fn a_web_page_or_a_script_is_shown_as_the_text_it_is_written_in() {
        let root = tempfile::tempdir().unwrap();
        let page = "<script src=\"https://example.com/x.js\"></script><p>Bayes</p>";
        fs::write(root.path().join("week4.html"), page).unwrap();
        fs::write(root.path().join("run.sh"), "echo hi\n").unwrap();
        for (name, text) in [("week4.html", page), ("run.sh", "echo hi\n")] {
            let shown = source(root.path(), name).unwrap();
            assert_eq!((shown.kind, shown.text.as_deref()), ("text", Some(text)));
        }
        assert!(
            openable(root.path(), "run.sh").is_err(),
            "reading a script beside a lesson never lets the system open it"
        );
    }

    #[test]
    fn a_source_that_is_not_a_pdf_text_or_image_stays_closed() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("run.command"), b"echo").unwrap();
        fs::write(root.path().join("deck.pptx"), b"x").unwrap();
        for name in ["run.command", "deck.pptx"] {
            assert!(
                source(root.path(), name)
                    .unwrap_err()
                    .contains("Other files stay closed")
            );
        }
    }

    #[test]
    fn a_long_text_source_is_cut_at_one_megabyte() {
        let root = tempfile::tempdir().unwrap();
        fs::write(
            root.path().join("big.txt"),
            vec![b'a'; (MAX_TEXT_BYTES + 10) as usize],
        )
        .unwrap();
        let big = source(root.path(), "big.txt").unwrap();
        assert!(big.truncated);
        assert_eq!(big.text.unwrap().len() as u64, MAX_TEXT_BYTES);
    }
}
