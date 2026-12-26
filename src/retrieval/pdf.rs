use std::fs::File;
use std::io::{self, Read, Write};
use std::process::{Command, ExitCode, Stdio};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::SourceError;
use super::pdf_layout::read_pdf;
use super::process::{failed, run};
use crate::request::OperationCancellation;

const MAX_MESSAGE_BYTES: usize = 32 * 1024 * 1024;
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
    if let Err(error) = io::stdin().lock().read_to_end(&mut bytes) {
        return Reply::Failed(format!("PDF input is invalid: {error}"));
    }
    match std::panic::catch_unwind(|| read_pdf(&bytes)) {
        Err(_) => Reply::Failed("PDF parser panicked on input".to_owned()),
        Ok(Err(error)) => Reply::Malformed(format!("PDF text extraction failed: {error}")),
        Ok(Ok(pages)) => Reply::Pages(pages),
    }
}

pub(super) fn extract(
    file: File,
    cancellation: &OperationCancellation,
) -> Result<Vec<Page>, SourceError> {
    let executable = std::env::current_exe().map_err(failed)?;
    let mut command = Command::new(executable);
    command
        .args(["_internal", "extract-pdf"])
        .stdin(Stdio::from(file));
    let output = run(command, MAX_MESSAGE_BYTES, DEADLINE, cancellation)?;
    let start = output
        .windows(MARKER.len())
        .position(|window| window == MARKER.as_bytes())
        .ok_or_else(|| failed("it gave no answer"))?;
    match serde_json::from_slice(&output[start + MARKER.len()..]) {
        Ok(Reply::Pages(pages)) => Ok(pages),
        Ok(Reply::Malformed(diagnostic)) => Err(SourceError::MalformedPdf(diagnostic)),
        Ok(Reply::Failed(diagnostic)) => Err(failed(diagnostic)),
        Err(error) => Err(failed(error)),
    }
}
