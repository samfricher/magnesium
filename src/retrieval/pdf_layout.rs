use std::collections::{HashMap, HashSet, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};

use pdf_extract::{
    Dictionary, Document, MediaBox, Object, ObjectId, OutputDev, OutputError, Toc, Transform,
    dictionary,
};

use super::pdf::{MAX_MESSAGE_BYTES, Page};
use super::text::one_line;

const TOP_SHARE: f64 = 0.34;
const KEPT_TOP: f64 = 0.4;
const MAX_LINES_PER_PAGE: usize = 12;
const MAX_TITLE_WORDS: usize = 14;
const MAX_TITLE_CHARS: usize = 90;
const MIN_REPEATED_PAGES: usize = 3;
const REPEATED_PAGE_PERCENT: usize = 50;
const USABLE_PAGE_PERCENT: usize = 50;
const TITLE_OVER_BODY: f64 = 1.15;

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
    let mut outline = document.get_toc().unwrap_or_default();
    for entry in &mut outline.toc {
        entry.title = one_line(&entry.title);
    }
    outline.toc.retain(|entry| !entry.title.is_empty());
    let pages = document.get_pages().into_values().collect::<Vec<_>>();
    let mut reader = Reader::default();
    reader.pages.resize_with(pages.len(), PageText::default);
    let mut last_failure = None;
    let tree = document.new_object_id();
    for group in pages_with_the_same_fonts(&document, &pages) {
        reader.waiting = group.into();
        while !reader.waiting.is_empty() {
            let kids = reader.waiting.iter().map(|page| pages[*page].into());
            let kids = kids.collect::<Vec<Object>>();
            let only = dictionary! {"Type"=>"Pages", "Count"=>kids.len() as i64, "Kids"=>kids};
            document.objects.insert(tree, only.into());
            document
                .catalog_mut()
                .map_err(|error| failed(error.into()))?
                .set("Pages", tree);
            let output = AssertUnwindSafe(|| {
                pdf_extract::output_doc(&document, &mut reader).map_err(failed)
            });
            match catch_unwind(output) {
                Ok(Ok(())) => break,
                Ok(Err(error)) => last_failure = Some(error),
                Err(_) => last_failure = Some("the PDF parser panicked on every page".to_owned()),
            }
            if reader.text_bytes > MAX_MESSAGE_BYTES {
                return Err("its text is too long".to_owned());
            }
            reader.waiting.pop_front();
        }
    }
    let mut texts = Vec::new();
    let mut tops = Vec::new();
    let mut sizes: HashMap<i64, usize> = HashMap::new();
    for mut page in reader.pages {
        page.close_line();
        for (size, chars) in page.sizes {
            *sizes.entry(size).or_insert(0) += chars;
        }
        tops.push(page.tops);
        texts.push(page.text);
    }
    if !reader.finished_a_page
        && texts.iter().all(|text| text.trim().is_empty())
        && let Some(failure) = last_failure
    {
        return Err(failure);
    }
    let titles = page_titles(outline, &tops, weighted_mode(sizes));
    Ok(texts
        .into_iter()
        .zip(titles)
        .map(|(text, title)| Page { text, title })
        .collect())
}

type Fonts<'a> = HashMap<&'a [u8], &'a Object>;

fn pages_with_the_same_fonts(document: &Document, pages: &[ObjectId]) -> Vec<Vec<usize>> {
    let mut groups: Vec<(Option<Fonts>, Vec<usize>)> = Vec::new();
    for (place, page) in pages.iter().enumerate() {
        let fonts = page_fonts(document, *page);
        let agreeing = groups.iter_mut().find_map(|(known, group)| {
            let (known, fonts) = (known.as_mut()?, fonts.as_ref()?);
            let agree = |(name, font)| known.get(name).is_none_or(|known| known == font);
            fonts.iter().all(agree).then_some((known, group))
        });
        if let Some((known, group)) = agreeing {
            known.extend(fonts.unwrap_or_default());
            group.push(place);
        } else {
            groups.push((fonts, vec![place]));
        }
    }
    groups.into_iter().map(|(_, group)| group).collect()
}

fn page_fonts(document: &Document, page: ObjectId) -> Option<Fonts<'_>> {
    let mut at = document.get_dictionary(page).ok()?;
    let mut above = HashSet::new();
    let resources = loop {
        if let Ok(resources) = document.get_dict_in_dict(at, b"Resources") {
            break resources;
        }
        let parent = at.get(b"Parent").and_then(Object::as_reference).ok()?;
        if !above.insert(parent) {
            return None;
        }
        at = document.get_dictionary(parent).ok()?;
    };
    let mut fonts = Fonts::new();
    let mut waiting = vec![resources];
    let mut seen: HashSet<*const Dictionary> = HashSet::new();
    while let Some(resources) = waiting.pop() {
        if !seen.insert(resources) {
            continue;
        }
        if let Ok(own) = document.get_dict_in_dict(resources, b"Font") {
            for (name, font) in own {
                if *fonts.entry(name).or_insert(font) != font {
                    return None;
                }
            }
        }
        if let Ok(forms) = document.get_dict_in_dict(resources, b"XObject") {
            let forms = forms
                .iter()
                .filter_map(|(_, form)| document.dereference(form).ok()?.1.as_stream().ok());
            waiting.extend(
                forms.filter_map(|form| document.get_dict_in_dict(&form.dict, b"Resources").ok()),
            );
        }
    }
    Some(fonts)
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
        let text = one_line(&self.line);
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
            self.tops.push(TopLine { text, size, top });
        }
        self.line.clear();
        self.line_top = None;
    }

    fn add(&mut self, trm: &Transform, width: f64, font_size: f64, char: &str) {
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
    }
}

#[derive(Default)]
struct Reader {
    pages: Vec<PageText>,
    waiting: VecDeque<usize>,
    finished_a_page: bool,
    text_bytes: usize,
}

impl Reader {
    fn page(&mut self) -> &mut PageText {
        &mut self.pages[self.waiting[0]]
    }
}

impl OutputDev for Reader {
    fn begin_page(
        &mut self,
        _page_num: u32,
        media_box: &MediaBox,
        _: Option<(f64, f64, f64, f64)>,
    ) -> Result<(), OutputError> {
        let page = self.page();
        page.last_end = 100000.;
        page.height = media_box.ury - media_box.lly;
        page.ury = media_box.ury;
        Ok(())
    }

    fn end_page(&mut self) -> Result<(), OutputError> {
        self.text_bytes += self.page().text.len();
        if self.text_bytes > MAX_MESSAGE_BYTES {
            return Err(OutputError::FormatError(std::fmt::Error));
        }
        self.waiting.pop_front();
        self.finished_a_page = true;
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
        self.page().add(trm, width, font_size, char);
        Ok(())
    }

    fn begin_word(&mut self) -> Result<(), OutputError> {
        self.page().first_char = true;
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

fn repeat_key(text: &str) -> String {
    one_line(&text.replace(|c: char| c.is_ascii_digit(), "")).to_lowercase()
}

fn page_titles(
    mut outline: Toc,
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
    outline.toc.sort_by_key(|entry| entry.page);
    let mut entries = outline.toc.iter().peekable();
    let mut stack: Vec<(usize, &str)> = Vec::new();
    own.into_iter()
        .zip(1..)
        .map(|(title, page)| {
            while let Some(entry) = entries.next_if(|entry| entry.page <= page) {
                stack.retain(|(level, _)| *level < entry.level);
                stack.push((entry.level, &entry.title));
            }
            let mut path = stack.iter().map(|(_, title)| *title).collect::<Vec<_>>();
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
