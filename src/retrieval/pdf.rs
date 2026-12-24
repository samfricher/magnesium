use std::fs::File;
use std::io::{self, Read, Write};
use std::process::{Command, ExitCode, Stdio};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::pdf_layout::read_pdf;
use super::process::{self, Ended};
use super::{MAX_PDF_SOURCE_BYTES, SourceError};
use crate::request::OperationCancellation;

const MAX_PAGES: usize = 2_048;
const MAX_TEXT_BYTES: usize = 8 * 1024 * 1024;
const MAX_MESSAGE_BYTES: usize = 32 * 1024 * 1024;
const MAX_DIAGNOSTIC_CHARS: usize = 240;
pub(super) const DEADLINE: Duration = Duration::from_secs(5);
const MARKER: &str = "MAGNESIUM_PDF_V3 ";

#[derive(Deserialize, Serialize)]
pub(super) struct Page {
    pub(super) text: String,
    pub(super) title: Option<String>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Reply {
    Pages(Vec<Page>),
    Malformed(String),
    Failed(String),
}

pub(crate) fn run_pdf_extractor() -> ExitCode {
    std::thread::spawn(|| {
        std::thread::sleep(2 * DEADLINE);
        std::process::exit(1);
    });
    let reply = serde_json::to_string(&read_input()).expect("a reply is plain JSON");
    match write!(io::stdout().lock(), "{MARKER}{reply}") {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}

fn read_input() -> Reply {
    let mut bytes = Vec::new();
    let read = io::stdin()
        .lock()
        .take(MAX_PDF_SOURCE_BYTES as u64 + 1)
        .read_to_end(&mut bytes);
    if let Err(error) = read {
        return Reply::Failed(format!("PDF input is invalid: {error}"));
    }
    if bytes.len() > MAX_PDF_SOURCE_BYTES {
        return Reply::Failed(format!(
            "PDF input exceeds the {MAX_PDF_SOURCE_BYTES}-byte limit"
        ));
    }
    let pages = match std::panic::catch_unwind(|| read_pdf(&bytes)) {
        Err(_) => return Reply::Failed("PDF parser panicked on input".to_owned()),
        Ok(Err(error)) => {
            let diagnostic = format!("PDF text extraction failed: {error}");
            return Reply::Malformed(diagnostic.chars().take(MAX_DIAGNOSTIC_CHARS).collect());
        }
        Ok(Ok(pages)) => pages,
    };
    let text_bytes = pages.iter().map(|page| page.text.len()).sum::<usize>();
    if pages.len() > MAX_PAGES {
        return Reply::Failed(format!(
            "PDF has {} pages; the limit is {MAX_PAGES}",
            pages.len()
        ));
    }
    if text_bytes > MAX_TEXT_BYTES {
        return Reply::Failed(format!(
            "PDF extracted {text_bytes} text bytes; the limit is {MAX_TEXT_BYTES}"
        ));
    }
    Reply::Pages(pages)
}

pub(super) fn extract(
    file: File,
    cancellation: &OperationCancellation,
) -> Result<Vec<Page>, SourceError> {
    let failed =
        |detail: &str| SourceError::Invalid(format!("the private PDF extractor failed: {detail}"));
    let executable = std::env::current_exe().map_err(|error| failed(&error.to_string()))?;
    let mut command = Command::new(executable);
    command
        .args(["_internal", "extract-pdf"])
        .stdin(Stdio::from(file));
    let output = match process::run(command, None, MAX_MESSAGE_BYTES, DEADLINE, cancellation) {
        Ended::Output(output) => output,
        Ended::Failed(detail) => return Err(failed(&detail)),
        Ended::Timeout => return Err(SourceError::PdfTimeout),
        Ended::Cancelled => return Err(SourceError::Cancelled),
    };
    let start = output
        .windows(MARKER.len())
        .position(|window| window == MARKER.as_bytes())
        .ok_or_else(|| failed("it gave no answer"))?;
    match serde_json::from_slice(&output[start + MARKER.len()..]) {
        Ok(Reply::Pages(pages)) => Ok(pages),
        Ok(Reply::Malformed(diagnostic)) => Err(SourceError::MalformedPdf(diagnostic)),
        Ok(Reply::Failed(diagnostic)) => Err(failed(&diagnostic)),
        Err(error) => Err(failed(&error.to_string())),
    }
}
