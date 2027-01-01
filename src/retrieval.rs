mod facts;
mod index;
mod pdf;
mod policy;
mod read;
mod search;
mod searchable;
mod secrets;
mod text;
mod worker;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

pub(crate) use facts::{
    ListedFile, SectionFact, file_at, list_files, parent, passages_of, sections_at, sections_of,
};
pub(crate) use index::{Index, State};
pub(crate) use pdf::run_pdf_extractor;
pub(crate) use policy::{
    DOCUMENT_EXTENSIONS, IMAGE_EXTENSIONS, LeftOut, PAGE_CODE_EXTENSIONS, SUPPORTED_EXTENSIONS,
    has_extension, is_pdf, page_code_folder, source_exclusion,
};
pub(crate) use search::{query_words, search};
pub(crate) use searchable::run as run_searchable;
pub(crate) use text::{one_line, operators, plain_letters};
pub(crate) use worker::{
    background_indexing_on, catch_up, run_index, start_background_index, wake,
};
