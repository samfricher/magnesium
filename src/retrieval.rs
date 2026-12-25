use std::path::Path;
use std::process::{Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

mod chunking;
mod error;
mod facts;
mod index;
mod pdf;
mod pdf_layout;
mod policy;
mod process;
mod ranking;
mod read;
mod readable;
mod refresh;
mod search;
mod secrets;
mod text;
pub(crate) mod worker;

pub(crate) use error::SourceError;
pub(crate) use facts::{
    DOCUMENT_EXTENSIONS, FileSections, FolderFiles, IMAGE_EXTENSIONS, IndexedFile, Interval,
    ManifestRow, PAGE_CODE_EXTENSIONS, RangeFacts, SOURCES_EXCERPT_CHAR_CAP, SectionFact,
    folder_files, indexed_files, manifest_row, page_code_folder, read_range, read_sections,
    sections_at,
};
pub(crate) use index::Index;
pub(crate) use pdf::run_pdf_extractor;
pub(crate) use policy::{
    ExclusionReason, MAX_PDF_SOURCE_BYTES, MAX_SOURCE_BYTES, SUPPORTED_EXTENSIONS, has_extension,
    source_exclusion,
};
pub(crate) use ranking::plain_letters;
pub(crate) use read::read_unchanged;
pub(crate) use readable::run as run_searchable;
pub(crate) use refresh::read_now;
pub(crate) use search::{
    MAX_RESULTS as MAX_SEARCH_RESULTS, SourceSearchRequest, query_words, search_sources,
};
pub(crate) use text::decode_text;

const BACKGROUND_INDEX_OFF: &str = "MAGNESIUM_NO_BACKGROUND_INDEX";
const BACKGROUND_INDEX_LIMIT: Duration = Duration::from_secs(60 * 60);

pub(crate) fn run_index() -> ExitCode {
    let started = Instant::now();
    let result = std::env::current_dir()
        .map_err(|error| error.to_string())
        .and_then(|cwd| {
            crate::workspace::Workspace::discover(&cwd)
                .map_err(|error| error.to_string())?
                .ok_or_else(|| "this folder has no Magnesium workspace".to_owned())
        })
        .and_then(|workspace| {
            worker::index_folder(workspace.root(), BACKGROUND_INDEX_LIMIT)
                .map_err(|error| error.to_string())
        });
    match result {
        Ok(outcome) => {
            let seconds = started.elapsed().as_secs_f64();
            println!(
                "{}",
                serde_json::json!({"outcome": outcome, "seconds": seconds})
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("magnesium: {error}");
            ExitCode::FAILURE
        }
    }
}

pub(crate) fn background_indexing_on() -> bool {
    std::env::var_os(BACKGROUND_INDEX_OFF).is_none_or(|value| value != "1")
}

pub(crate) fn start_background_index(root: &Path) -> &'static str {
    if !background_indexing_on() {
        return "off";
    }
    let Ok(executable) = std::env::current_exe() else {
        return "not_started";
    };
    let mut command = Command::new(executable);
    command
        .args(["_internal", "index"])
        .current_dir(root)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    match command.spawn() {
        Ok(_) => "started",
        Err(_) => "not_started",
    }
}
