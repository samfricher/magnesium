use std::path::Path;
use std::process::{Command, ExitCode, Stdio};
use std::time::Duration;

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
mod readers;
mod refresh;
mod search;
mod secrets;
mod text;
pub(crate) mod worker;

pub(crate) use error::SourceError;
pub(crate) use facts::{
    FileSections, FolderFiles, IndexedFile, Interval, ManifestRow, PAGE_CODE_EXTENSIONS,
    RangeFacts, SectionFact, folder_files, indexed_files, manifest_row, page_code_folder, parent,
    read_range, read_sections, sections_at,
};
pub(crate) use index::Index;
pub(crate) use pdf::run_pdf_extractor;
pub(crate) use policy::{
    DOCUMENT_EXTENSIONS, IMAGE_EXTENSIONS, SUPPORTED_EXTENSIONS, has_extension, source_exclusion,
};
pub(crate) use ranking::plain_letters;
pub(crate) use read::read_unchanged;
pub(crate) use readable::run as run_searchable;
pub(crate) use refresh::read_now;
pub(crate) use search::{
    MAX_RESULTS as MAX_SEARCH_RESULTS, SourceSearchRequest, query_words, search_sources, words_of,
};
pub(crate) use text::{decode_text, one_line};

const BACKGROUND_INDEX_OFF: &str = "MAGNESIUM_NO_BACKGROUND_INDEX";
const BACKGROUND_INDEX_LIMIT: Duration = Duration::from_secs(60 * 60);

pub(crate) fn run_index() -> ExitCode {
    crate::record::by_hand(|workspace, _| {
        worker::index_folder(workspace.root(), BACKGROUND_INDEX_LIMIT)
            .map(|outcome| serde_json::json!({"outcome": outcome}))
            .map_err(|error| error.to_string())
    })
}

pub(crate) fn background_indexing_on() -> bool {
    std::env::var_os(BACKGROUND_INDEX_OFF).is_none_or(|value| value != "1")
}

pub(crate) fn start_background_index(root: &Path) -> bool {
    if !background_indexing_on() {
        return false;
    }
    let Ok(executable) = std::env::current_exe() else {
        return false;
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
    command.spawn().is_ok()
}
