use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::helpers::resolve_workspace;
use super::types::{SourceAction, SourcesRequest};
use crate::course_map::relative_path;
use crate::retrieval::{
    FileSections, Interval, ManifestRow, RangeFacts, decode_text, manifest_row, read_now,
    read_range, read_sections, read_unchanged, source_exclusion,
};
use crate::workspace::Workspace;

const ORIGINAL_BYTE_CAP: usize = 64 * 1024;
const LEFT_OUT: &str = "source is excluded by current discovery policy and authorizes no bytes";
const CHANGED: &str = "source changed after reconciliation; rerun search before inspection";

pub(crate) fn handle_sources(cwd: &Path, request: &SourcesRequest) -> Result<Value, String> {
    let workspace = resolve_workspace(cwd)?.ok_or("workspace_not_initialized")?;
    Lookup::new(&workspace, request)?.view()
}

struct Lookup<'a> {
    action: SourceAction,
    root: &'a Path,
    path: &'a str,
    relative: PathBuf,
    expected_hash: Option<&'a str>,
    kind: Option<&'static str>,
    start: u32,
    end: Option<u32>,
}

impl<'a> Lookup<'a> {
    fn new(workspace: &'a Workspace, request: &'a SourcesRequest) -> Result<Self, String> {
        let kind = match request.anchor_kind.as_deref() {
            None => None,
            Some("line") => Some("line"),
            Some("page") => Some("page"),
            Some(_) => return Err("invalid anchor_kind: expected line or page".to_owned()),
        };
        if request.anchor_start.is_none() && request.anchor_end.is_some() {
            return Err("anchor_end without anchor_start is ambiguous".to_owned());
        }
        let start = request.anchor_start.unwrap_or(1);
        let end = request.anchor_end;
        if start == 0 || end.is_some_and(|end| end < start) {
            return Err("invalid anchor range: expected 1-based start <= end".to_owned());
        }
        Ok(Self {
            action: request.action,
            root: workspace.root(),
            path: &request.path,
            relative: relative_path(&request.path).ok_or(
                "invalid source path: expected a workspace-relative path without traversal or control characters",
            )?,
            expected_hash: request.content_sha256.as_deref(),
            kind,
            start,
            end,
        })
    }

    fn is_left_out(&self) -> Result<bool, String> {
        source_exclusion(self.root, &self.relative)
            .map(|reason| reason.is_some())
            .map_err(|error| error.to_string())
    }

    fn view(mut self) -> Result<Value, String> {
        if self.is_left_out()? {
            return Ok(self.state(None, "excluded", Some(LEFT_OUT)));
        }
        let (index, preparation) =
            read_now(self.root, &self.relative).map_err(|error| error.to_string())?;
        let row = manifest_row(&index, &self.relative).map_err(|error| error.to_string())?;
        let mut view = match &row {
            None => self.state(
                None,
                "unknown",
                Some(
                    "source is not a current indexed source; add the file to the workspace normally and retry",
                ),
            ),
            Some(row) => match self.unavailable(row, preparation)? {
                Some(view) => view,
                None if self.action == SourceAction::Sections => {
                    let listed = read_sections(&index, row).map_err(|error| error.to_string())?;
                    self.sections(row, &listed)
                }
                None => {
                    let facts = read_range(&index, row, self.start, self.end)
                        .map_err(|error| error.to_string())?;
                    self.range(row, &facts)?
                }
            },
        };
        view["preparation"] = json!(preparation);
        Ok(view)
    }

    fn unavailable(
        &mut self,
        row: &ManifestRow,
        preparation: &str,
    ) -> Result<Option<Value>, String> {
        if row.index_status == "deleted" {
            let detail = "source was deleted and authorizes no bytes";
            return Ok(Some(self.state(Some(row), "deleted", Some(detail))));
        }
        if row.source_kind == "excluded" {
            let reason = row.exclusion_reason.as_deref().unwrap_or("excluded");
            let detail = format!("source is excluded ({reason}) and authorizes no bytes");
            return Ok(Some(self.state(Some(row), "excluded", Some(&detail))));
        }
        if row.index_status == "pending" && preparation == "deferred_budget" {
            let detail = "this file is still being read; ask again in a few seconds, or Read its pages directly";
            return Ok(Some(self.state(Some(row), "partial", Some(detail))));
        }
        let current_hash = row.content_sha256.as_deref().unwrap_or_default();
        if self
            .expected_hash
            .is_some_and(|expected| expected != current_hash)
        {
            let mut view = self.state(
                Some(row),
                "stale",
                Some(
                    "source changed after the cited version; rerun search and retry with the current anchor",
                ),
            );
            view["current_content_sha256"] = json!(current_hash);
            return Ok(Some(view));
        }
        let kind = row.anchor_kind();
        if self.kind.is_some_and(|asked| asked != kind) {
            return Err(format!(
                "incompatible anchor_kind: {} sources require {kind} anchors",
                row.source_kind
            ));
        }
        self.kind = Some(kind);
        if row.index_status == "failed" && preparation != "pdf_content_failure" {
            let detail = "source extraction is incomplete; preparation did not publish a PDF content failure";
            return Ok(Some(self.state(Some(row), "partial", Some(detail))));
        }
        Ok(None)
    }

    fn state(&self, row: Option<&ManifestRow>, coverage: &str, detail: Option<&str>) -> Value {
        json!({
            "action": self.action,
            "file": match row {
                None => json!({"path": self.path}),
                Some(row) => json!({
                    "path": row.display_path,
                    "content_sha256": row.content_sha256,
                    "file_size": row.file_size,
                    "source_kind": row.source_kind,
                }),
            },
            "anchor": self.anchor(None),
            "extraction": {
                "note": "text-layer extraction only; figures, formulas, scanned pages and reading order are not guaranteed understood",
            },
            "coverage": {"status": coverage, "last_error": detail},
        })
    }

    fn anchor(&self, heading: Option<&str>) -> Value {
        json!({
            "kind": self.kind,
            "physical_start": self.start,
            "physical_end": self.end,
            "page_numbering": "physical_file_index_1_based; printed page numbers may differ and must never be substituted silently",
            "heading": heading,
        })
    }

    fn sections(&self, row: &ManifestRow, listed: &FileSections) -> Value {
        let mut view = json!({
            "action": SourceAction::Sections,
            "file": {"path": self.path, "content_sha256": row.content_sha256},
            "anchor_kind": self.kind,
            "indexed": row.index_status == "indexed",
            "sections": listed.sections.iter().map(|section| json!({
                "heading": section.heading,
                "anchor_start": section.start,
                "anchor_end": section.end,
            })).collect::<Vec<_>>(),
            "count": listed.sections.len(),
        });
        if row.index_status == "failed" {
            view["last_error"] = json!(row.last_error);
            view["note"] = json!(
                "The runtime cannot read this file's text, so asking again gives the same answer. Read the file by eye to name its sections."
            );
            return view;
        }
        if row.index_status != "indexed" {
            view["note"] = json!(
                "This file is not indexed yet, so its section titles are not known yet. Ask again in a moment."
            );
            return view;
        }
        view["untitled_anchors"] = json!(listed.untitled_anchors);
        view["truncated"] = json!(listed.truncated);
        view["note"] = json!(if listed.sections.is_empty() {
            "The runtime found no section titles in this file. Read it by eye to name its sections."
        } else if listed.untitled_anchors > 0 {
            "Titles come from the file's own headings, outline or page layout. Anchors outside every listed section have no title of their own."
        } else {
            "Titles come from the file's own headings, outline or page layout."
        });
        view
    }

    fn range(&self, row: &ManifestRow, facts: &RangeFacts) -> Result<Value, String> {
        let known_pages = (row.source_kind == "pdf" && row.index_status == "indexed")
            .then_some(facts.last_anchor);
        let hash = row.content_sha256.as_deref().unwrap_or_default();
        let bytes = read_unchanged(self.root, &self.relative, row.kind(), hash)
            .map_err(|error| error.to_string())?
            .ok_or(CHANGED)?;
        let text = match row.source_kind.as_str() {
            "pdf" => None,
            _ => Some(
                decode_text(bytes)
                    .ok_or("source is not valid UTF-8 text; no text original is served")?,
            ),
        };
        let extent = match &text {
            Some(text) => Some(text.lines().count() as u32),
            None => known_pages,
        };
        let coverage = self.coverage(extent, facts, row);
        let kind = row.anchor_kind();
        let last_error = row.last_error.as_deref();
        let mut view = self.state(Some(row), coverage.status, last_error);
        view["anchor"] = self.anchor(facts.heading.as_deref());
        view["coverage"]["range_issues"] = coverage
            .issues
            .iter()
            .map(|(span, reason)| {
                json!({"kind": kind, "start": span.start, "end": span.end, "reason": reason})
            })
            .collect();
        view["coverage"]["empty_source"] = json!(extent == Some(0));
        view["excerpt"] = json!(facts.excerpt);
        view["excerpt_truncated"] = json!(facts.excerpt_truncated);
        view["excerpt_ranges"] = facts
            .excerpt_ranges
            .iter()
            .map(|span| json!({"kind": kind, "start": span.start, "end": span.end}))
            .collect();
        if let Some(text) = &text {
            view["original"] = self.original_lines(text, extent);
        }
        Ok(view)
    }

    fn within(&self, extent: u32) -> Option<Interval> {
        (self.start <= extent).then(|| Interval {
            start: self.start,
            end: self.end.unwrap_or(extent).min(extent),
        })
    }

    fn original_lines(&self, text: &str, total: Option<u32>) -> Value {
        let Some(span) = total.and_then(|total| self.within(total)) else {
            return Value::Null;
        };
        let selected = text
            .lines()
            .skip(span.start as usize - 1)
            .take((span.end - span.start + 1) as usize)
            .collect::<Vec<_>>()
            .join("\n");
        json!({
            "encoding": "utf8",
            "line_start": span.start,
            "line_end": span.end,
            "total_lines": total,
            "text": &selected[..selected.floor_char_boundary(ORIGINAL_BYTE_CAP)],
            "truncated": selected.len() > ORIGINAL_BYTE_CAP,
        })
    }

    fn coverage(&self, extent: Option<u32>, facts: &RangeFacts, row: &ManifestRow) -> Coverage {
        let asked = match extent {
            Some(extent) => self.within(extent),
            None => {
                let end = self.end.unwrap_or(facts.last_anchor);
                (end >= self.start).then_some(Interval {
                    start: self.start,
                    end,
                })
            }
        };
        let extracted = asked.map_or(Vec::new(), |asked| joined_within(asked, &facts.covered));
        let readable = asked.map_or(Vec::new(), |asked| joined_within(asked, &facts.readable));
        let missing = asked.map_or(Vec::new(), |asked| gaps(&[asked], &extracted));
        let blank = gaps(&extracted, &readable);
        let mut issues = missing
            .into_iter()
            .map(|span| (span, "missing_extraction"))
            .chain(
                blank
                    .into_iter()
                    .map(|span| (span, "unreadable_extraction")),
            )
            .collect::<Vec<_>>();
        let end = self.end.unwrap_or(self.start);
        if let Some(extent) = extent.filter(|extent| end > *extent) {
            let start = self.start.max(extent + 1);
            issues.push((Interval { start, end }, "outside_known_extent"));
        }
        issues.sort_by_key(|(span, _)| span.start);
        let status = if extent.is_some_and(|extent| self.start > extent) {
            "partial"
        } else if readable.is_empty() && (!extracted.is_empty() || row.index_status == "failed") {
            "text_unavailable"
        } else if !issues.is_empty() {
            "partial"
        } else {
            "complete"
        };
        Coverage { status, issues }
    }
}

struct Coverage {
    status: &'static str,
    issues: Vec<(Interval, &'static str)>,
}

fn joined_within(asked: Interval, spans: &[Interval]) -> Vec<Interval> {
    let mut joined: Vec<Interval> = Vec::new();
    for span in spans {
        let start = span.start.max(asked.start);
        let end = span.end.min(asked.end);
        if start > end {
            continue;
        }
        match joined.last_mut() {
            Some(last) if start <= last.end.saturating_add(1) => last.end = last.end.max(end),
            _ => joined.push(Interval { start, end }),
        }
    }
    joined
}

fn gaps(asked: &[Interval], spans: &[Interval]) -> Vec<Interval> {
    let mut gaps = Vec::new();
    for asked in asked {
        let mut next = asked.start;
        for span in joined_within(*asked, spans) {
            if span.start > next {
                gaps.push(Interval {
                    start: next,
                    end: span.start - 1,
                });
            }
            next = span.end.saturating_add(1);
        }
        if next <= asked.end {
            gaps.push(Interval {
                start: next,
                end: asked.end,
            });
        }
    }
    gaps
}
