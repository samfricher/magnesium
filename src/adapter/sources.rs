use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::{Value, json};

use super::helpers::resolve_workspace;
use super::types::{AnchorKind, SourceAction, SourcesRequest};
use crate::course_map::relative_path;
use crate::retrieval::{
    SectionFact, State, catch_up, file_at, is_pdf, passages_of, sections_of, source_exclusion,
};
use crate::workspace::{shown_path, source_index_path};

const MOST_BYTES: usize = 64 * 1024;

#[derive(Serialize)]
#[serde(rename_all = "snake_case", tag = "status")]
enum View {
    LeftOut {
        why: &'static str,
    },
    NotFound,
    StillReading {
        note: &'static str,
    },
    Unreadable {
        why: String,
        note: &'static str,
    },
    Text {
        anchor_kind: AnchorKind,
        anchor_start: u32,
        anchor_end: u32,
        last_anchor: u32,
        heading: Option<String>,
        text: String,
        truncated: bool,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        pages_without_text: Vec<u32>,
    },
    Sections {
        anchor_kind: AnchorKind,
        sections: Vec<Value>,
        note: &'static str,
    },
}

pub(crate) fn handle_sources(cwd: &Path, request: &SourcesRequest) -> Result<Value, String> {
    let workspace = resolve_workspace(cwd)?.ok_or("workspace_not_initialized")?;
    let relative = relative_path(&request.path).ok_or(
        "invalid source path: expected a workspace-relative path without traversal or control characters",
    )?;
    let relative = as_on_disk(workspace.root(), &relative).unwrap_or(relative);
    let view = view(workspace.root(), &relative, request).map_err(|error| error.to_string())?;
    let mut view = serde_json::to_value(view).map_err(|error| error.to_string())?;
    view["path"] = json!(shown_path(&relative));
    Ok(view)
}

fn as_on_disk(root: &Path, relative: &Path) -> Option<PathBuf> {
    let real = fs::canonicalize(root.join(relative)).ok()?;
    let real = real.strip_prefix(fs::canonicalize(root).ok()?).ok()?;
    let same = real.to_string_lossy().to_lowercase() == relative.to_string_lossy().to_lowercase();
    same.then(|| real.to_path_buf())
}

fn view(
    root: &Path,
    relative: &Path,
    request: &SourcesRequest,
) -> Result<View, Box<dyn std::error::Error + Send + Sync>> {
    if let Some(reason) = source_exclusion(root, relative)? {
        return Ok(View::LeftOut { why: reason.why() });
    }
    let index = source_index_path(root);
    catch_up(root, Some(&shown_path(relative)))?;
    let Some(file) = file_at(&index, relative)? else {
        return Ok(View::NotFound);
    };
    match &file.state {
        State::Read { .. } => {}
        State::LeftOut(reason) => return Ok(View::LeftOut { why: reason.why() }),
        State::Waiting => {
            let note = "this file is still being read: ask again in a few seconds, or Read its pages directly";
            return Ok(View::StillReading { note });
        }
        State::Failed(why) => {
            return Ok(View::Unreadable {
                why: why.clone(),
                note: "The runtime cannot read this file's text, so asking again gives the same answer. Read it by eye.",
            });
        }
    }
    let kind = if is_pdf(relative) {
        AnchorKind::Page
    } else {
        AnchorKind::Line
    };
    if request.action == SourceAction::Sections {
        let sections = sections_of(&index, &file)?;
        return Ok(sections_view(kind, sections));
    }
    if request.anchor_kind.is_some_and(|asked| asked != kind) {
        return Err(format!(
            "incompatible anchor_kind: this file has {} anchors",
            json!(kind)
        )
        .into());
    }
    let from = request.anchor_start.unwrap_or(1);
    let to = request.anchor_end.unwrap_or(u32::MAX);
    if from == 0 || to < from {
        return Err("invalid anchor range: expected 1-based start <= end".into());
    }
    let last_anchor = file.last_anchor;
    let passages = passages_of(&index, &file, from, to)?;
    let blank = passages
        .iter()
        .filter(|passage| passage.body.trim().is_empty());
    let whole: String = passages
        .iter()
        .map(|passage| passage.body.as_str())
        .collect();
    let text = match (kind, passages.first()) {
        (AnchorKind::Line, Some(first)) => {
            let lines = whole
                .split_inclusive('\n')
                .skip((from.max(first.first) - first.first) as usize);
            lines.take((to - from) as usize + 1).collect()
        }
        _ => whole.clone(),
    };
    Ok(View::Text {
        anchor_kind: kind,
        anchor_start: from,
        anchor_end: to.min(last_anchor),
        last_anchor,
        heading: passages.iter().find_map(|passage| passage.title.clone()),
        truncated: text.len() > MOST_BYTES,
        text: text[..text.floor_char_boundary(MOST_BYTES)].to_owned(),
        pages_without_text: match kind {
            AnchorKind::Page => blank.map(|passage| passage.first).collect(),
            AnchorKind::Line => Vec::new(),
        },
    })
}

fn sections_view(anchor_kind: AnchorKind, sections: Vec<SectionFact>) -> View {
    let note = if sections.is_empty() {
        "The runtime found no section titles in this file. Read it by eye to name its sections."
    } else {
        "Titles come from the file's own headings, outline or page layout. Pages or lines outside every listed section have no title of their own."
    };
    let sections = sections.into_iter().map(|section| {
        json!({
            "heading": section.heading,
            "anchor_start": section.start,
            "anchor_end": section.end,
        })
    });
    View::Sections {
        anchor_kind,
        sections: sections.collect(),
        note,
    }
}
