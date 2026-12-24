use std::fs::{self, File, OpenOptions};
use std::io::{Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::SourceError;
use super::process::{self, Ended};
use crate::request::OperationCancellation;
use crate::workspace::{CONTROL_DIR, create_private_dir_all, reject_symlink_components};

const VERSION: u32 = 1;
const MARKER: &str = "MAGNESIUM_DOCS_V1 ";
const WORKER_ENV: &str = "MAGNESIUM_DOCS_WORKER";
const OPT_IN_ENV: &str = "MAGNESIUM_DOCS_WORKER_OPT_IN";
const DEADLINE: Duration = Duration::from_secs(30);
const MAX_MESSAGE_BYTES: usize = 8 * 1024 * 1024;
const MAX_TEXT_BYTES: usize = 2 * 1024 * 1024;
const MAX_BLOCKS: usize = 512;

#[derive(Deserialize)]
struct Answer {
    version: u32,
    source_sha256: String,
    #[serde(flatten)]
    converter: Converter,
    blocks: Vec<Block>,
}

#[derive(Deserialize, Serialize)]
pub(crate) struct Converter {
    pub(crate) method: String,
    pub(crate) method_version: String,
    #[serde(default = "complete")]
    pub(crate) coverage: String,
    #[serde(default)]
    pub(crate) missing: Vec<String>,
    #[serde(default)]
    pub(crate) warnings: Vec<String>,
}

impl Converter {
    pub(crate) fn is_complete(&self) -> bool {
        self.coverage == complete() && self.missing.is_empty()
    }
}

fn complete() -> String {
    "complete".to_owned()
}

#[derive(Deserialize)]
pub(super) struct Block {
    anchor_kind: String,
    pub(super) anchor_start: u32,
    anchor_end: u32,
    pub(super) text: String,
}

fn opted_in() -> bool {
    std::env::var_os(OPT_IN_ENV).is_some_and(|value| value == "1")
}

fn worker() -> Option<PathBuf> {
    let worker = opted_in().then(|| std::env::var_os(WORKER_ENV)).flatten()?;
    Some(PathBuf::from(worker)).filter(|worker| worker.is_file())
}

pub(super) fn is_available() -> bool {
    worker().is_some()
}

pub(crate) fn status() -> Value {
    json!({
        "version": VERSION,
        "protocol": MARKER.trim(),
        "opted_in": opted_in(),
        "available": is_available(),
        "source_kinds": ["pdf", "docx", "pptx", "epub"],
        "fixed_sample_gate": "not_run",
        "deadline_secs": DEADLINE.as_secs(),
        "max_message_bytes": MAX_MESSAGE_BYTES,
        "max_text_bytes": MAX_TEXT_BYTES,
    })
}

struct Snapshot(PathBuf);

impl Drop for Snapshot {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn snapshot(root: &Path, file: &mut File) -> Result<Snapshot, SourceError> {
    let scratch = root.join(CONTROL_DIR).join("scratch");
    let name = crate::ids::new_id("pdf-snapshot").map_err(SourceError::Invalid)?;
    let path = scratch.join(name);
    reject_symlink_components(&scratch, root)
        .and_then(|()| create_private_dir_all(&scratch))
        .and_then(|()| {
            let mut copy = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)?;
            let snapshot = Snapshot(path.clone());
            file.seek(SeekFrom::Start(0))?;
            std::io::copy(file, &mut copy)?;
            Ok(snapshot)
        })
        .map_err(|error| SourceError::io("copy the PDF for the converter", &path, error))
}

pub(super) fn convert(
    root: &Path,
    file: &mut File,
    source_sha256: &str,
    pages: usize,
    cancellation: &OperationCancellation,
) -> Result<Option<(Converter, Vec<Block>)>, SourceError> {
    let Some(worker) = worker() else {
        return Ok(None);
    };
    let snapshot = snapshot(root, file)?;
    let request = json!({
        "version": VERSION,
        "source_kind": "pdf",
        "source_sha256": source_sha256,
        "snapshot_path": snapshot.0.display().to_string(),
        "anchor_start": 1,
        "anchor_end": pages.max(1),
    })
    .to_string();
    let ended = process::run(
        Command::new(worker),
        Some(format!("{MARKER}{}\n{request}", request.len()).as_bytes()),
        MAX_MESSAGE_BYTES,
        DEADLINE,
        cancellation,
    );
    match ended {
        Ended::Output(output) => Ok(read_answer(&output, source_sha256)),
        Ended::Cancelled => Err(SourceError::Cancelled),
        Ended::Failed(_) | Ended::Timeout => Ok(None),
    }
}

fn read_answer(output: &[u8], source_sha256: &str) -> Option<(Converter, Vec<Block>)> {
    let (frame, body) = std::str::from_utf8(output).ok()?.split_once('\n')?;
    let length = frame.strip_prefix(MARKER)?.trim().parse::<usize>().ok()?;
    let answer: Answer = serde_json::from_str(body).ok()?;
    let sound = length == body.len()
        && answer.version == VERSION
        && answer.source_sha256 == source_sha256
        && (1..=128).contains(&answer.converter.method.len())
        && (1..=256).contains(&answer.converter.method_version.len())
        && matches!(answer.converter.coverage.as_str(), "complete" | "partial")
        && (1..=MAX_BLOCKS).contains(&answer.blocks.len())
        && answer.blocks.iter().all(|block| {
            matches!(block.anchor_kind.as_str(), "page" | "section")
                && (1..=block.anchor_end).contains(&block.anchor_start)
                && !block.text.contains('\0')
        })
        && answer
            .blocks
            .iter()
            .map(|block| block.text.len())
            .sum::<usize>()
            <= MAX_TEXT_BYTES;
    sound.then_some((answer.converter, answer.blocks))
}
