use std::path::Path;

const MAX_CHUNK_BYTES: usize = 16 * 1024;
const MAX_CHUNK_LINES: usize = 120;
const OVERLAP_LINES: usize = 8;
const MAX_METADATA_TEXT_BYTES: usize = 256;
const MAX_STRUCTURAL_PATH_BYTES: usize = 1_024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ChunkKind {
    Fallback,
    Heading,
    Page,
}

impl ChunkKind {
    pub(super) const fn as_str(self) -> &'static str {
        match self {
            Self::Fallback => "fallback",
            Self::Heading => "heading",
            Self::Page => "page",
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct ChunkDraft {
    pub(super) kind: ChunkKind,
    pub(super) line_start: u32,
    pub(super) line_end: u32,
    pub(super) body: String,
    pub(super) structural_path: Option<String>,
    pub(super) defines: Vec<String>,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Format {
    Markdown,
    Html,
    Latex,
    Notebook,
    Code,
    Plain,
}

fn format(path: &Path) -> Format {
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .map(str::to_ascii_lowercase);
    match extension.as_deref() {
        Some("md" | "markdown" | "mdx" | "qmd" | "rmd") => Format::Markdown,
        Some("html" | "htm") => Format::Html,
        Some("tex") => Format::Latex,
        Some("ipynb") => Format::Notebook,
        _ if code::is_code(path) => Format::Code,
        _ => Format::Plain,
    }
}

pub(super) fn chunk_text(path: &Path, text: &str) -> Vec<ChunkDraft> {
    match format(path) {
        Format::Markdown => chunk_outlined(text, markdown::outline),
        Format::Html => chunk_outlined(text, |text, lines| Outline {
            headings: html::headings(text, lines),
            keep: Vec::new(),
        }),
        Format::Latex => chunk_outlined(text, latex::outline),
        Format::Notebook => notebook::chunks(text).unwrap_or_else(|| plain_chunks(text)),
        Format::Code => code::chunks(path, text),
        Format::Plain => plain_chunks(text),
    }
}

pub(super) fn plain_text(path: &Path, text: &str) -> Option<String> {
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .map(str::to_ascii_lowercase);
    match extension.as_deref() {
        Some("html" | "htm") => Some(html::plain_text(text)),
        Some("ipynb") => {
            let notebook: serde_json::Value = serde_json::from_str(text).ok()?;
            let mut strings = Vec::new();
            json_strings(&notebook, &mut strings);
            Some(strings.join("\n"))
        }
        _ => None,
    }
}

fn json_strings(value: &serde_json::Value, strings: &mut Vec<String>) {
    match value {
        serde_json::Value::String(text) => strings.push(text.clone()),
        serde_json::Value::Array(items) if items.iter().all(serde_json::Value::is_string) => {
            strings.push(items.iter().filter_map(serde_json::Value::as_str).collect());
        }
        serde_json::Value::Array(items) => {
            for item in items {
                json_strings(item, strings);
            }
        }
        serde_json::Value::Object(fields) => {
            for item in fields.values() {
                json_strings(item, strings);
            }
        }
        _ => {}
    }
}

pub(super) fn page_chunk(page: u32, body: String, title: Option<String>) -> ChunkDraft {
    let title = title.map_or_else(
        || format!("page {page}"),
        |title| bounded_text(&title, MAX_STRUCTURAL_PATH_BYTES),
    );
    draft(ChunkKind::Page, page, page, body, Some(title))
}

type Heading = Option<(usize, String)>;

struct Outline {
    headings: Vec<Heading>,
    keep: Vec<(usize, usize)>,
}

fn chunk_outlined(
    text: &str,
    outline: impl FnOnce(&str, &[LineRange]) -> Outline,
) -> Vec<ChunkDraft> {
    let lines = line_ranges(text);
    if lines.is_empty() {
        return plain_chunks(text);
    }
    let outline = outline(text, &lines);
    let mut stack = Vec::new();
    let mut chunks = Vec::new();
    emit_sections(text, &lines, &outline, &mut stack, &mut chunks);
    chunks
}

fn emit_sections(
    text: &str,
    lines: &[LineRange],
    outline: &Outline,
    stack: &mut Vec<(usize, String)>,
    chunks: &mut Vec<ChunkDraft>,
) {
    let keep = disjoint(&outline.keep, lines.len());
    let mut sections = Vec::new();
    let mut start = 0;
    let mut current_path = heading_path(stack);
    let mut opens = false;
    for (index, heading) in outline.headings.iter().enumerate().take(lines.len()) {
        let Some((level, title)) = heading else {
            continue;
        };
        if index > start {
            sections.push((start, index, current_path.clone(), opens));
        }
        opens = true;
        while stack.last().is_some_and(|(top, _)| *top >= *level) {
            stack.pop();
        }
        stack.push((*level, bounded_text(title, MAX_METADATA_TEXT_BYTES)));
        current_path = heading_path(stack);
        start = index;
    }
    if start < lines.len() {
        sections.push((start, lines.len(), current_path, opens));
    }
    for (start, end, path, opens) in sections {
        let kind = if path.is_some() && opens {
            ChunkKind::Heading
        } else {
            ChunkKind::Fallback
        };
        let within = keep
            .iter()
            .filter(|(from, to)| *from < end && *to > start)
            .map(|(from, to)| ((*from).max(start) - start, (*to).min(end) - start))
            .collect::<Vec<_>>();
        let first = chunks.len();
        chunks.extend(bounded_lines(text, &lines[start..end], kind, path, &within));
        for continuation in chunks.iter_mut().skip(first + 1) {
            continuation.kind = ChunkKind::Fallback;
        }
    }
}

fn disjoint(ranges: &[(usize, usize)], limit: usize) -> Vec<(usize, usize)> {
    let mut sorted = ranges
        .iter()
        .map(|(from, to)| (*from, (*to).min(limit)))
        .filter(|(from, to)| to.saturating_sub(*from) > 1)
        .collect::<Vec<_>>();
    sorted.sort_unstable();
    let mut merged: Vec<(usize, usize)> = Vec::with_capacity(sorted.len());
    for (from, to) in sorted {
        match merged.last_mut() {
            Some(last) if from < last.1 => last.1 = last.1.max(to),
            _ => merged.push((from, to)),
        }
    }
    merged
}

fn line_at(lines: &[LineRange], offset: usize) -> usize {
    lines
        .partition_point(|line| line.end <= offset)
        .min(lines.len().saturating_sub(1))
}

fn kept_lines(lines: &[LineRange], start: usize, end: usize) -> (usize, usize) {
    let first = line_at(lines, start);
    let last = line_at(lines, end.saturating_sub(1).max(start));
    (first, last + 1)
}

fn heading_path(stack: &[(usize, String)]) -> Option<String> {
    (!stack.is_empty()).then(|| {
        bounded_text(
            &stack
                .iter()
                .map(|(_, text)| text.replace(" > ", " › "))
                .collect::<Vec<_>>()
                .join(" > "),
            MAX_STRUCTURAL_PATH_BYTES,
        )
    })
}

fn plain_chunks(text: &str) -> Vec<ChunkDraft> {
    bounded_lines(text, &line_ranges(text), ChunkKind::Fallback, None, &[])
}

fn bounded_lines(
    text: &str,
    lines: &[LineRange],
    kind: ChunkKind,
    structural_path: Option<String>,
    keep: &[(usize, usize)],
) -> Vec<ChunkDraft> {
    if lines.is_empty() {
        return vec![draft(kind, 1, 1, String::new(), structural_path)];
    }
    let mut chunks = Vec::new();
    let mut start = 0;
    while start < lines.len() {
        let first = &lines[start];
        if first.end - first.start > MAX_CHUNK_BYTES {
            let mut byte = first.start;
            while byte < first.end {
                let end = utf8_boundary_at_or_before(text, (byte + MAX_CHUNK_BYTES).min(first.end));
                let end =
                    end.max(byte + text[byte..].chars().next().map(char::len_utf8).unwrap_or(1));
                chunks.push(draft(
                    kind,
                    first.number,
                    first.number,
                    text[byte..end].to_owned(),
                    structural_path.clone(),
                ));
                byte = end;
            }
            start += 1;
            continue;
        }
        let mut end = start + 1;
        while end < lines.len()
            && end - start < MAX_CHUNK_LINES
            && lines[end].end - first.start <= MAX_CHUNK_BYTES
        {
            end += 1;
        }
        if end < lines.len()
            && let Some((from, to)) = keep.iter().find(|(from, to)| *from < end && end < *to)
        {
            if *from > start {
                end = *from;
            } else if lines[*to - 1].end - first.start <= MAX_CHUNK_BYTES {
                end = *to;
            }
        }
        let numbers = lines[start..end].iter().map(|line| line.number);
        chunks.push(draft(
            kind,
            numbers.clone().min().unwrap_or(first.number),
            numbers.max().unwrap_or(first.number),
            text[first.start..lines[end - 1].end].to_owned(),
            structural_path.clone(),
        ));
        if end == lines.len() {
            break;
        }
        let overlap = if kind == ChunkKind::Fallback && end - start > 2 * OVERLAP_LINES {
            OVERLAP_LINES
        } else {
            0
        };
        let mut next = end.saturating_sub(overlap).max(start + 1);
        if let Some((_, to)) = keep.iter().find(|(from, to)| *from < next && next < *to) {
            next = (*to).min(end);
        }
        start = next;
    }
    chunks
}

fn draft(
    kind: ChunkKind,
    line_start: u32,
    line_end: u32,
    body: String,
    structural_path: Option<String>,
) -> ChunkDraft {
    ChunkDraft {
        kind,
        line_start,
        line_end,
        body,
        structural_path,
        defines: Vec::new(),
    }
}

#[derive(Clone, Copy)]
struct LineRange {
    start: usize,
    end: usize,
    number: u32,
}

fn line_ranges(text: &str) -> Vec<LineRange> {
    let mut start = 0;
    text.split_inclusive('\n')
        .zip(1..)
        .map(|(line, number)| {
            let range = LineRange {
                start,
                end: start + line.len(),
                number,
            };
            start = range.end;
            range
        })
        .collect()
}

fn utf8_boundary_at_or_before(text: &str, mut index: usize) -> usize {
    while index > 0 && !text.is_char_boundary(index) {
        index -= 1;
    }
    index
}

fn bounded_text(value: &str, max_bytes: usize) -> String {
    let end = utf8_boundary_at_or_before(value, value.len().min(max_bytes));
    value[..end].to_owned()
}

pub(crate) mod code;
mod html;
mod latex;
mod markdown;
mod notebook;

#[cfg(test)]
mod tests;
