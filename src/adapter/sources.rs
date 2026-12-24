use std::path::{Component, Path, PathBuf};

use serde_json::{Value, json};

use super::helpers::resolve_workspace;
use super::search::indexed_summary;
use super::types::{SourceAction, SourcesRequest};
use crate::retrieval::{
    FileSections, Interval, MAX_PDF_SOURCE_BYTES, MAX_SOURCE_BYTES, ManifestRow, RangeFacts,
    SOURCES_EXCERPT_CHAR_CAP, conversion_worker_status, decode_text, folder_files, manifest_row,
    read_now, read_range, read_sections, read_unchanged, source_exclusion,
};
use crate::workspace::{ResolvedWorkspace, source_index_path};

const ORIGINAL_BYTE_CAP: usize = 64 * 1024;
const LEFT_OUT: &str = "source is excluded by current discovery policy and authorizes no bytes";
const CHANGED: &str = "source changed after reconciliation; rerun search before inspection";

pub(crate) fn handle_sources(cwd: &Path, request: &SourcesRequest) -> Result<Value, String> {
    if let Some(version) = request.schema_version
        && version != 1
    {
        return Err(format!("unsupported MCP schema version: {version}"));
    }
    let Some(workspace) = resolve_workspace(cwd)? else {
        return Ok(json!({
            "schema_version": 1,
            "action": request.action,
            "active": false,
            "outcome": "inactive",
        }));
    };
    if let Some(path) = request.path.as_deref()
        && path.contains("://")
    {
        return Ok(external_citation(request.action, path));
    }
    Lookup::new(&workspace, request)?.view()
}

struct Lookup<'a> {
    action: SourceAction,
    root: &'a Path,
    workspace_id: &'a str,
    path: String,
    relative: PathBuf,
    expected_hash: Option<&'a str>,
    kind: Option<&'static str>,
    start: u32,
    end: Option<u32>,
}

impl<'a> Lookup<'a> {
    fn new(workspace: &'a ResolvedWorkspace, request: &'a SourcesRequest) -> Result<Self, String> {
        let path = request
            .path
            .as_deref()
            .ok_or("sources reference must supply a workspace-relative path")?;
        let expected_hash = request.content_sha256.as_deref();
        if expected_hash.is_some_and(|hash| !is_lowercase_sha256(hash)) {
            return Err("invalid content_sha256: expected 64 lowercase hex characters".to_owned());
        }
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
            root: workspace.workspace().root(),
            workspace_id: workspace.workspace_id(),
            path: path.to_owned(),
            relative: relative_path(path)?,
            expected_hash,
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
            "schema_version": 1,
            "action": self.action,
            "active": true,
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
            "authority": self.authority(),
            "extraction": extraction_view(row),
            "coverage": coverage_view(coverage, detail),
            "basis": basis_view(),
        })
    }

    fn authority(&self) -> Value {
        json!({"workspace_id": self.workspace_id, "type": "original_source"})
    }

    fn anchor(&self, heading: Option<&str>) -> Value {
        json!({
            "kind": self.kind,
            "physical_start": self.start,
            "physical_end": self.end,
            "display_label": self.kind.map(|kind| display_label(kind, self.start, self.end, heading)),
            "page_numbering": "physical_file_index_1_based; printed page numbers may differ and must never be substituted silently",
            "heading": heading,
        })
    }

    fn sections(&self, row: &ManifestRow, listed: &FileSections) -> Value {
        let mut view = json!({
            "schema_version": 1,
            "action": SourceAction::Sections,
            "active": true,
            "file": {"path": self.path, "content_sha256": row.content_sha256},
            "authority": self.authority(),
            "anchor_kind": self.kind,
            "indexed": row.index_status == "indexed",
            "sections": listed.sections.iter().map(|section| json!({
                "heading": section.heading,
                "anchor_start": section.start,
                "anchor_end": section.end,
            })).collect::<Vec<_>>(),
            "count": listed.sections.len(),
        });
        if row.index_status != "indexed" {
            let folder = folder_files(&source_index_path(self.root)).ok();
            let summary = folder
                .as_ref()
                .map(|folder| format!(" {}", indexed_summary(folder, false)))
                .unwrap_or_default();
            view["folder"] = json!(folder.map(|folder| json!({
                "indexed": folder.indexed,
                "readable": folder.readable,
                "waiting": folder.waiting,
                "first_scan_done": folder.first_scan_done,
            })));
            view["note"] = json!(format!(
                "This file is not indexed yet, so its section titles are not known yet.{summary} Ask again in a moment."
            ));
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
        let known_pages =
            (row.source_kind == "pdf" && row.index_status == "indexed" && row.converter.is_none())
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
        if self.is_left_out()? {
            return Ok(self.state(Some(row), "excluded", Some(LEFT_OUT)));
        }
        let extent = match &text {
            Some(text) => Some(text.lines().count() as u32),
            None => known_pages,
        };
        let coverage = self.coverage(extent, facts, row);
        let kind = row.anchor_kind();
        let last_error = row.last_error.as_deref();
        let mut view = self.state(Some(row), coverage.status, last_error);
        view["anchor"] = self.anchor(facts.heading.as_deref());
        view["coverage"]["missing_ranges"] = coverage
            .issues
            .iter()
            .map(|(span, _)| json!(format!("{kind} {}-{}", span.start, span.end)))
            .collect();
        view["coverage"]["range_issues"] = coverage
            .issues
            .iter()
            .map(|(span, reason)| {
                json!({"kind": kind, "start": span.start, "end": span.end, "reason": reason})
            })
            .collect();
        view["coverage"]["unknown_tail"] = json!(extent.is_none() && self.end.is_none());
        view["coverage"]["empty_source"] = json!(extent == Some(0));
        if extent.is_none() {
            view["coverage"]["extent_note"] = json!(
                "physical PDF extent is unknown; extracted anchors do not establish the file's end"
            );
        } else if extent == Some(0) {
            view["coverage"]["extent_note"] =
                json!("the verified source contains no physical lines or pages");
        }
        if self.action.includes_content() {
            view["excerpt"] = json!(facts.excerpt);
            view["excerpt_truncated"] = json!(facts.excerpt_truncated);
            view["excerpt_ranges"] = facts
                .excerpt_ranges
                .iter()
                .map(|span| json!({"kind": kind, "start": span.start, "end": span.end}))
                .collect();
            view["original"] = match &text {
                Some(text) => self.original_lines(text, hash, extent),
                None => self.original_page(row, known_pages),
            };
        }
        Ok(view)
    }

    fn within(&self, extent: u32) -> Option<Interval> {
        (self.start <= extent).then(|| Interval {
            start: self.start,
            end: self.end.unwrap_or(extent).min(extent),
        })
    }

    fn original_page(&self, row: &ManifestRow, known_pages: Option<u32>) -> Value {
        if known_pages.is_some_and(|pages| self.within(pages).is_none()) {
            return Value::Null;
        }
        json!({
            "encoding": "original_page_reference",
            "physical_page": self.start,
            "display_label": display_label("page", self.start, Some(self.start), None),
            "content_sha256": row.content_sha256,
            "file_size": row.file_size,
            "note": if known_pages.is_some() {
                "inspect this physical page in the hashed original file; printed page numbers may differ"
            } else {
                "requested physical page target; extraction does not establish whether this page exists; printed page numbers may differ"
            },
        })
    }

    fn original_lines(&self, text: &str, hash: &str, total: Option<u32>) -> Value {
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
            "content_sha256": hash,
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
        if let (Some(extent), Some(end)) = (extent, self.end)
            && end > extent
        {
            let start = self.start.max(extent + 1);
            issues.push((Interval { start, end }, "outside_known_extent"));
        }
        issues.sort_by_key(|(span, _)| span.start);
        let converter_limited = row
            .converter
            .as_ref()
            .is_some_and(|converter| !converter.is_complete());
        let status = if extent.is_some_and(|extent| self.start > extent) {
            "partial"
        } else if readable.is_empty() && (!extracted.is_empty() || row.index_status == "failed") {
            "text_unavailable"
        } else if asked.is_none()
            || !issues.is_empty()
            || extent.is_none() && self.end.is_none()
            || row.index_status != "indexed"
            || converter_limited
        {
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

fn external_citation(action: SourceAction, reference: &str) -> Value {
    json!({
        "schema_version": 1,
        "action": action,
        "active": true,
        "authority": {
            "type": "external_citation",
            "detail": "model-reported or host-provided reference; not a locally fetched and hashed original",
        },
        "citation": reference.chars().take(512).collect::<String>(),
        "coverage": coverage_view("unknown", Some("external material is never fetched automatically")),
        "snapshot_guidance": "to make external material durable, add the downloaded file to the workspace normally or explicitly authorize saving an accessible snapshot into the workspace's ordinary source directory; a quoted URL or hash alone is never native source verification and never bypasses paywalls",
        "basis": basis_view(),
    })
}

fn relative_path(path: &str) -> Result<PathBuf, String> {
    if path.is_empty() || path.chars().count() > 256 || path.chars().any(char::is_control) {
        return Err(
            "invalid source path: expected 1-256 chars without control characters".to_owned(),
        );
    }
    let relative = PathBuf::from(path);
    if relative
        .components()
        .any(|component| !matches!(component, Component::Normal(_)))
    {
        return Err(
            "invalid source path: expected a workspace-relative path without traversal".to_owned(),
        );
    }
    Ok(relative)
}

fn display_label(kind: &str, start: u32, end: Option<u32>, heading: Option<&str>) -> String {
    let unit = if kind == "page" {
        "physical page"
    } else {
        "line"
    };
    let range = match end {
        None => format!("{unit}s {start} to end"),
        Some(end) if end == start => format!("{unit} {start}"),
        Some(end) => format!("{unit}s {start}-{end}"),
    };
    match heading {
        Some(heading) if !heading.is_empty() => format!("{range} ({heading})"),
        _ => range,
    }
}

fn extraction_view(row: Option<&ManifestRow>) -> Value {
    let converter = row.and_then(|row| row.converter.as_ref());
    let is_pdf = row.is_some_and(|row| row.source_kind == "pdf");
    let (method, version) = match converter {
        Some(converter) => (converter.method.as_str(), converter.method_version.as_str()),
        None if is_pdf => (
            "native-pdf-worker/v1",
            "pdf-extract 0.12.0 via isolated 5-second worker",
        ),
        None => ("native-text/v1", "native-text/v1"),
    };
    json!({
        "method": method,
        "version": version,
        "text_layer_only": true,
        "note": if converter.is_some() {
            "derived-converter output: text-layer extraction only, plus converter uncertainty in `converter`; figures, formulas, scanned pages and reading order are not guaranteed understood"
        } else {
            "text-layer extraction only; figures, formulas, scanned pages and reading order are not guaranteed understood"
        },
        "converter": converter.map(|converter| json!({
            "method": converter.method,
            "method_version": converter.method_version,
            "coverage": converter.coverage,
            "missing_ranges": converter.missing,
            "warnings": converter.warnings,
            "note": "derived-converter output for this generation; verify uncertain regions against the original page",
        })),
        "enhanced_extraction": conversion_worker_status(),
        "limits": {
            "max_text_source_bytes": MAX_SOURCE_BYTES,
            "max_pdf_source_bytes": MAX_PDF_SOURCE_BYTES,
            "max_pdf_pages": 2048,
            "max_pdf_text_bytes": 8 * 1024 * 1024,
            "pdf_deadline_secs": 5,
            "response_excerpt_chars": SOURCES_EXCERPT_CHAR_CAP,
            "response_original_bytes": ORIGINAL_BYTE_CAP,
        },
    })
}

fn coverage_view(status: &str, last_error: Option<&str>) -> Value {
    json!({"status": status, "missing_ranges": [], "last_error": last_error})
}

fn basis_view() -> Value {
    json!({"visual_analysis": false, "note": "No visual analysis was performed."})
}

fn is_lowercase_sha256(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}
