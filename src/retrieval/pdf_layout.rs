use std::collections::{HashMap, HashSet};
use std::panic::{AssertUnwindSafe, catch_unwind};

use pdf_extract::{Document, MediaBox, OutputDev, OutputError, Transform};

use super::pdf::Page;

const TOP_SHARE: f64 = 0.34;
const KEPT_TOP: f64 = 0.4;
const MAX_LINES_PER_PAGE: usize = 12;
const MAX_LINE_CHARS: usize = 200;
const MAX_TITLE_WORDS: usize = 14;
const MAX_TITLE_CHARS: usize = 90;
const MAX_OUTLINE_ENTRIES: usize = 4_096;
const MIN_REPEATED_PAGES: usize = 3;
const REPEATED_PAGE_PERCENT: usize = 50;
const USABLE_PAGE_PERCENT: usize = 50;
const TITLE_OVER_BODY: f64 = 1.15;

struct OutlineEntry {
    level: usize,
    title: String,
    page: u32,
}

struct TopLine {
    text: String,
    size: f64,
    top: f64,
}

pub(super) fn read_pdf(bytes: &[u8]) -> Result<Vec<Page>, String> {
    let failed = |error: OutputError| error.to_string();
    let mut document = Document::load_mem(bytes).map_err(|error| failed(error.into()))?;
    if document.is_encrypted() {
        document.decrypt("").map_err(|error| failed(error.into()))?;
    }
    let mut texts = Vec::new();
    let mut tops = Vec::new();
    let mut sizes: HashMap<i64, usize> = HashMap::new();
    let mut read = 0;
    let mut last_failure = None;
    for number in document.get_pages().into_keys() {
        let mut page = PageText::default();
        let output = AssertUnwindSafe(|| {
            pdf_extract::output_doc_page(&document, &mut page, number).map_err(failed)
        });
        match catch_unwind(output) {
            Ok(Ok(())) => read += 1,
            Ok(Err(error)) => last_failure = Some(error),
            Err(_) => last_failure = Some("the PDF parser panicked on every page".to_owned()),
        }
        page.close_line();
        for (size, chars) in page.sizes {
            *sizes.entry(size).or_insert(0) += chars;
        }
        tops.push(page.tops);
        texts.push(page.text);
    }
    if read == 0
        && texts.iter().all(|text| text.trim().is_empty())
        && let Some(failure) = last_failure
    {
        return Err(failure);
    }
    let mut outline = Vec::new();
    for entry in document.get_toc().map(|toc| toc.toc).unwrap_or_default() {
        if outline.len() == MAX_OUTLINE_ENTRIES {
            break;
        }
        let title = clean(&entry.title);
        if !title.is_empty() && (1..=texts.len()).contains(&entry.page) {
            outline.push(OutlineEntry {
                level: entry.level,
                title,
                page: entry.page as u32,
            });
        }
    }
    let titles = page_titles(outline, &tops, weighted_mode(sizes));
    Ok(texts
        .into_iter()
        .zip(titles)
        .map(|(text, title)| Page { text, title })
        .collect())
}

#[derive(Clone, Copy, Default, Eq, PartialEq)]
enum Turn {
    #[default]
    Upright,
    Left,
    Over,
    Right,
}

impl Turn {
    fn of(trm: &Transform) -> Self {
        if trm.m11.abs() >= trm.m12.abs() {
            if trm.m11 < 0.0 {
                Self::Over
            } else {
                Self::Upright
            }
        } else if trm.m12 > 0.0 {
            Self::Left
        } else {
            Self::Right
        }
    }
}

#[derive(Default)]
struct PageText {
    text: String,
    last_end: f64,
    last_y: f64,
    turned: Turn,
    first_char: bool,
    height: f64,
    ury: f64,
    line: String,
    line_sizes: HashMap<i64, usize>,
    line_top: Option<f64>,
    tops: Vec<TopLine>,
    sizes: HashMap<i64, usize>,
}

impl PageText {
    fn close_line(&mut self) {
        let text = clean(&self.line);
        let line_sizes = std::mem::take(&mut self.line_sizes);
        for (size, chars) in &line_sizes {
            *self.sizes.entry(*size).or_insert(0) += chars;
        }
        if let Some(top) = self.line_top
            && let Some(size) = weighted_mode(line_sizes)
            && !text.is_empty()
            && top <= KEPT_TOP
            && self.tops.len() < MAX_LINES_PER_PAGE
        {
            self.tops.push(TopLine {
                text: text.chars().take(MAX_LINE_CHARS).collect(),
                size,
                top,
            });
        }
        self.line.clear();
        self.line_top = None;
    }
}

impl OutputDev for PageText {
    fn begin_page(
        &mut self,
        _page_num: u32,
        media_box: &MediaBox,
        _: Option<(f64, f64, f64, f64)>,
    ) -> Result<(), OutputError> {
        self.last_end = 100000.;
        self.height = media_box.ury - media_box.lly;
        self.ury = media_box.ury;
        Ok(())
    }

    fn end_page(&mut self) -> Result<(), OutputError> {
        Ok(())
    }

    fn output_character(
        &mut self,
        trm: &Transform,
        width: f64,
        _spacing: f64,
        font_size: f64,
        char: &str,
    ) -> Result<(), OutputError> {
        let turned = Turn::of(trm);
        let (x, y) = match turned {
            Turn::Upright => (trm.m31, self.height - trm.m32),
            Turn::Left => (trm.m32, trm.m31),
            Turn::Over => (-trm.m31, trm.m32),
            Turn::Right => (-trm.m32, -trm.m31),
        };
        let scaled_x = font_size * trm.m11 + font_size * trm.m21;
        let scaled_y = font_size * trm.m12 + font_size * trm.m22;
        let transformed_font_size = (scaled_x * scaled_y).abs().sqrt();
        if turned != self.turned && !self.text.is_empty() {
            self.text.push('\n');
            self.close_line();
        } else if self.first_char {
            if (y - self.last_y).abs() > transformed_font_size * 1.5 {
                self.text.push('\n');
                self.close_line();
            }
            if x < self.last_end && (y - self.last_y).abs() > transformed_font_size * 0.5 {
                self.text.push('\n');
                self.close_line();
            }
            if x > self.last_end + transformed_font_size * 0.1 {
                self.text.push(' ');
                self.line.push(' ');
            }
        }
        self.text.push_str(char);
        self.line.push_str(char);
        let size = transformed_font_size;
        if size.is_finite() && size > 0.0 && !char.trim().is_empty() {
            *self.line_sizes.entry(size_key(size)).or_insert(0) += 1;
        }
        if self.line_top.is_none() && self.height > 0.0 && turned == Turn::Upright {
            let top = (self.ury - trm.m32) / self.height;
            self.line_top = top.is_finite().then_some(top);
        }
        self.first_char = false;
        self.turned = turned;
        self.last_y = y;
        self.last_end = x + width * transformed_font_size;
        Ok(())
    }

    fn begin_word(&mut self) -> Result<(), OutputError> {
        self.first_char = true;
        Ok(())
    }

    fn end_word(&mut self) -> Result<(), OutputError> {
        Ok(())
    }

    fn end_line(&mut self) -> Result<(), OutputError> {
        Ok(())
    }
}

fn size_key(size: f64) -> i64 {
    (size * 2.0).round() as i64
}

fn weighted_mode(weights: HashMap<i64, usize>) -> Option<f64> {
    weights
        .into_iter()
        .max_by_key(|(size, weight)| (*weight, -*size))
        .map(|(size, _)| size as f64 / 2.0)
}

fn clean(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn repeat_key(text: &str) -> String {
    text.chars()
        .filter(|character| !character.is_ascii_digit())
        .collect::<String>()
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn page_titles(
    mut outline: Vec<OutlineEntry>,
    tops: &[Vec<TopLine>],
    body_size: Option<f64>,
) -> Vec<Option<String>> {
    let mut seen: HashMap<String, usize> = HashMap::new();
    for page in tops {
        let keys = page.iter().map(|line| repeat_key(&line.text));
        for key in keys.collect::<HashSet<_>>() {
            *seen.entry(key).or_insert(0) += 1;
        }
    }
    let repeated = |line: &TopLine| {
        let count = seen[&repeat_key(&line.text)];
        count >= MIN_REPEATED_PAGES && count * 100 >= tops.len() * REPEATED_PAGE_PERCENT
    };
    let mut own = tops
        .iter()
        .map(|page| {
            page.iter()
                .filter(|line| line.top <= TOP_SHARE && plausible_title(&line.text))
                .filter(|line| body_size.is_some_and(|body| line.size >= body * TITLE_OVER_BODY))
                .filter(|line| !repeated(line))
                .rev()
                .max_by(|left, right| left.size.total_cmp(&right.size))
                .map(|line| line.text.as_str())
        })
        .collect::<Vec<_>>();
    let with_text = tops.iter().filter(|page| !page.is_empty()).count();
    let titled = own.iter().flatten().count();
    if titled * 100 < with_text * USABLE_PAGE_PERCENT {
        own.fill(None);
    }
    outline.sort_by_key(|entry| entry.page);
    let mut entries = outline.iter().peekable();
    let mut stack: Vec<&OutlineEntry> = Vec::new();
    own.into_iter()
        .zip(1..)
        .map(|(title, page)| {
            while let Some(entry) = entries.next_if(|entry| entry.page <= page) {
                stack.retain(|above| above.level < entry.level);
                stack.push(entry);
            }
            let mut path = stack
                .iter()
                .map(|entry| entry.title.as_str())
                .collect::<Vec<_>>();
            path.extend(title.filter(|title| {
                path.last()
                    .is_none_or(|last| repeat_key(last) != repeat_key(title))
            }));
            (!path.is_empty()).then(|| {
                path.iter()
                    .map(|title| title.replace(" > ", " › "))
                    .collect::<Vec<_>>()
                    .join(" > ")
            })
        })
        .collect()
}

fn plausible_title(text: &str) -> bool {
    let words = text.split_whitespace().count();
    (1..=MAX_TITLE_WORDS).contains(&words)
        && text.chars().count() <= MAX_TITLE_CHARS
        && text.chars().any(char::is_alphabetic)
        && !text.contains(char::is_control)
        && !text.ends_with(',')
}
