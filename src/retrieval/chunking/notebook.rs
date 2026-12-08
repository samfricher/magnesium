use serde::Deserialize;
use serde_json::value::RawValue;

use super::{
    ChunkDraft, LineRange, MAX_CHUNK_BYTES, Outline, bounded_text, emit_sections, line_at,
    line_ranges, markdown,
};

#[derive(Deserialize)]
struct Notebook<'a> {
    #[serde(borrow)]
    cells: Vec<Cell<'a>>,
}

#[derive(Deserialize)]
struct Cell<'a> {
    #[serde(default)]
    cell_type: Option<String>,
    #[serde(borrow, default)]
    source: Option<&'a RawValue>,
    #[serde(borrow, default)]
    outputs: Option<Vec<Output<'a>>>,
}

#[derive(Deserialize)]
struct Output<'a> {
    #[serde(borrow, default)]
    text: Option<&'a RawValue>,
    #[serde(borrow, default)]
    data: Option<Data<'a>>,
}

#[derive(Deserialize)]
struct Data<'a> {
    #[serde(borrow, default, rename = "text/markdown")]
    markdown: Option<&'a RawValue>,
    #[serde(borrow, default, rename = "text/latex")]
    latex: Option<&'a RawValue>,
    #[serde(borrow, default, rename = "text/plain")]
    plain: Option<&'a RawValue>,
}

struct CellText<'a> {
    file: &'a str,
    raw_lines: &'a [LineRange],
    body: String,
    marks: Vec<(usize, u32)>,
}

impl CellText<'_> {
    fn push(&mut self, value: &RawValue, budget: usize) -> Option<usize> {
        let literal = value.get();
        let items = if literal.starts_with('[') {
            serde_json::from_str::<Vec<&RawValue>>(literal).ok()?
        } else {
            vec![value]
        };
        let before = self.body.len();
        for item in items {
            let offset = item
                .get()
                .as_ptr()
                .addr()
                .checked_sub(self.file.as_ptr().addr())
                .filter(|offset| *offset < self.file.len())?;
            let piece = serde_json::from_str::<String>(item.get()).ok()?;
            let room = budget.saturating_sub(self.body.len() - before);
            if room == 0 {
                break;
            }
            self.marks.push((
                self.body.len(),
                self.raw_lines[line_at(self.raw_lines, offset)].number,
            ));
            self.body.push_str(&bounded_text(&piece, room));
        }
        if self.body.len() > before && !self.body.ends_with('\n') {
            self.body.push('\n');
        }
        Some(self.body.len() - before)
    }

    fn lines(&self) -> Vec<LineRange> {
        let mut lines = line_ranges(&self.body, 1);
        for line in &mut lines {
            let piece = self
                .marks
                .partition_point(|(start, _)| *start <= line.start)
                .saturating_sub(1);
            line.number = self.marks.get(piece).map_or(1, |(_, number)| *number);
        }
        lines
    }
}

pub(super) fn chunks(text: &str) -> Option<Vec<ChunkDraft>> {
    let notebook: Notebook<'_> = serde_json::from_str(text).ok()?;
    let raw_lines = line_ranges(text, 1);
    let mut stack = Vec::new();
    let mut chunks = Vec::new();
    for cell in &notebook.cells {
        let mut cell_text = CellText {
            file: text,
            raw_lines: &raw_lines,
            body: String::new(),
            marks: Vec::new(),
        };
        if let Some(source) = cell.source {
            cell_text.push(source, usize::MAX)?;
        }
        let markdown_cell = cell.cell_type.as_deref() == Some("markdown");
        let source_lines = line_ranges(&cell_text.body, 1).len();
        if !markdown_cell {
            let mut room = MAX_CHUNK_BYTES;
            for output in cell.outputs.iter().flatten() {
                let shown = output.text.or_else(|| {
                    output
                        .data
                        .as_ref()
                        .and_then(|data| data.markdown.or(data.latex).or(data.plain))
                });
                if let Some(shown) = shown {
                    room = room.saturating_sub(cell_text.push(shown, room).unwrap_or(0));
                }
            }
        }
        if cell_text.body.is_empty() {
            continue;
        }
        let lines = cell_text.lines();
        let outline = if markdown_cell {
            markdown::outline(&cell_text.body, &lines)
        } else {
            Outline {
                headings: vec![None; lines.len()],
                keep: vec![(0, source_lines)],
            }
        };
        emit_sections(&cell_text.body, &lines, &outline, &mut stack, &mut chunks);
    }
    (!chunks.is_empty()).then_some(chunks)
}
