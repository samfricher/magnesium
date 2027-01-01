use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{self, Read, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::process::{Command, ExitCode, Stdio, exit};
use std::thread;
use std::time::Duration;

use pdf_extract::{
    Document, MediaBox, Object, ObjectId, OutputDev, OutputError, Toc, Transform, dictionary,
    output_doc,
};

use super::text::{Passage, one_line};

const LONGEST: Duration = Duration::from_secs(30);
const MOST_ANSWER_BYTES: u64 = 32 * 1024 * 1024;

const TOP_SHARE: f64 = 0.34;
const TITLE_OVER_BODY: f64 = 1.15;
const MOST_TITLE_WORDS: usize = 14;
const MOST_TITLE_CHARS: usize = 90;
const HEADER_PAGES: usize = 3;

type Page = (Option<String>, String);

pub(super) enum Extracted {
    Pages(Vec<Passage>),
    Failed(String),
    NotStarted,
}

pub(super) fn extract(bytes: &[u8]) -> Extracted {
    let started = std::env::current_exe().and_then(|program| {
        Command::new(program)
            .args(["_internal", "extract-pdf"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
    });
    let Ok(mut child) = started else {
        return Extracted::NotStarted;
    };
    let mut open_while_wanted = child.stdin.take().expect("the input is piped");
    let answer = child.stdout.take().expect("the output is piped");
    let mut text = String::new();
    let _ = open_while_wanted
        .write_all(&(bytes.len() as u64).to_le_bytes())
        .and_then(|()| open_while_wanted.write_all(bytes))
        .and_then(|()| answer.take(MOST_ANSWER_BYTES).read_to_string(&mut text));
    drop(open_while_wanted);
    let _ = child.wait();
    match serde_json::from_str(text.lines().last().unwrap_or_default()) {
        Ok(Ok(pages)) => Extracted::Pages(passages(pages)),
        Ok(Err(why)) => Extracted::Failed(why),
        Err(_) => Extracted::Failed("the PDF reader stopped or took too long on it".to_owned()),
    }
}

fn passages(pages: Vec<Page>) -> Vec<Passage> {
    let passage = |((title, body), page)| Passage {
        first: page,
        last: page,
        title,
        body,
    };
    pages.into_iter().zip(1..).map(passage).collect()
}

pub(crate) fn run_pdf_extractor() -> ExitCode {
    thread::spawn(|| {
        thread::sleep(LONGEST);
        exit(1);
    });
    let mut length = [0; 8];
    let mut bytes = Vec::new();
    let mut input = io::stdin();
    let read = input.read_exact(&mut length).and_then(|()| {
        let length = u64::from_le_bytes(length);
        input.by_ref().take(length).read_to_end(&mut bytes)
    });
    if read.is_err() {
        return ExitCode::FAILURE;
    }
    thread::spawn(move || {
        let _ = input.read(&mut [0]);
        exit(1);
    });
    let answer = serde_json::to_string(&pages_of(&bytes)).expect("pages are plain JSON");
    println!("\n{answer}");
    ExitCode::SUCCESS
}

fn pages_of(bytes: &[u8]) -> Result<Vec<Page>, String> {
    let failed = |error: OutputError| error.to_string();
    let mut document = Document::load_mem(bytes).map_err(|error| failed(error.into()))?;
    if document.is_encrypted() {
        document.decrypt("").map_err(|error| failed(error.into()))?;
    }
    let outline = document.get_toc().unwrap_or_default();
    let ids: Vec<_> = document.get_pages().into_values().collect();
    let mut groups = pages_with_the_same_fonts(&document, &ids);
    let mut pages: Vec<_> = ids.iter().map(|_| Vec::new()).collect();
    let mut finished = 0;
    let mut failure = None;
    while let Some(group) = groups.pop() {
        let mut read = Pages::default();
        let kids = group.iter().map(|page| ids[*page].into()).collect();
        let done = catch_unwind(AssertUnwindSafe(|| {
            only_these_pages(&mut document, kids)?;
            output_doc(&document, &mut read)
        }));
        let begun = read.0.len().max(1);
        for (page, read) in group.iter().zip(read.0) {
            pages[*page] = read.lines;
        }
        let done = done.unwrap_or(Err(OutputError::FormatError(std::fmt::Error)));
        finished += begun - usize::from(done.is_err());
        if let Err(error) = done {
            failure = Some(failed(error));
            groups.extend(
                group
                    .get(begun..)
                    .filter(|rest| !rest.is_empty())
                    .map(<[_]>::to_vec),
            );
        }
    }
    if let Some(failure) = failure.filter(|_| finished == 0 && pages.iter().all(Vec::is_empty)) {
        return Err(failure);
    }
    let titles = titles(outline, &pages);
    let text = |lines: Vec<Line>| {
        let lines = lines.into_iter().map(|line| line.text + "\n");
        lines.collect::<String>()
    };
    Ok(titles
        .into_iter()
        .zip(pages.into_iter().map(text))
        .collect())
}

fn only_these_pages(document: &mut Document, kids: Vec<Object>) -> Result<(), OutputError> {
    let tree = dictionary! {"Type" => "Pages", "Count" => kids.len() as i64, "Kids" => kids};
    let tree = document.add_object(tree);
    document.catalog_mut()?.set("Pages", tree);
    Ok(())
}

fn pages_with_the_same_fonts(document: &Document, ids: &[ObjectId]) -> Vec<Vec<usize>> {
    let mut groups: Vec<(BTreeMap<_, _>, Vec<usize>)> = Vec::new();
    let mut alone = Vec::new();
    for (page, id) in ids.iter().enumerate() {
        if has_forms_with_fonts(document, *id) {
            alone.push(vec![page]);
            continue;
        }
        let fonts = document.get_page_fonts(*id).unwrap_or_default();
        let agree = |known: &BTreeMap<_, _>| {
            let same = |(name, font)| known.get(name).is_none_or(|known| known == font);
            fonts.iter().all(same)
        };
        match groups.iter_mut().find(|(known, _)| agree(known)) {
            Some((known, pages)) => {
                known.extend(fonts);
                pages.push(page);
            }
            None => groups.push((fonts, vec![page])),
        }
    }
    alone.extend(groups.into_iter().map(|(_, pages)| pages));
    alone
}

fn has_forms_with_fonts(document: &Document, page: ObjectId) -> bool {
    let (own, shared) = document.get_page_resources(page).unwrap_or_default();
    let shared = shared
        .into_iter()
        .filter_map(|id| document.get_dictionary(id).ok());
    let forms = own
        .into_iter()
        .chain(shared)
        .filter_map(|resources| document.get_dict_in_dict(resources, b"XObject").ok())
        .flatten()
        .filter_map(|(_, form)| document.dereference(form).ok()?.1.as_stream().ok());
    forms
        .filter_map(|form| document.get_dict_in_dict(&form.dict, b"Resources").ok())
        .any(|resources| resources.has(b"Font") || resources.has(b"XObject"))
}

#[derive(Default)]
struct Pages(Vec<PageLines>);

struct Line {
    text: String,
    sizes: f64,
    letters: f64,
    top: f64,
}

impl Line {
    fn size(&self) -> f64 {
        (2.0 * self.sizes / self.letters).round() / 2.0
    }
}

#[derive(Default)]
struct PageLines {
    lines: Vec<Line>,
    top: f64,
    height: f64,
    end: f64,
    across: f64,
    word_starts: bool,
}

impl Pages {
    fn page(&mut self) -> &mut PageLines {
        self.0.last_mut().expect("a page begins before its text")
    }
}

impl OutputDev for Pages {
    fn begin_page(
        &mut self,
        _: u32,
        media_box: &MediaBox,
        _: Option<(f64, f64, f64, f64)>,
    ) -> Result<(), OutputError> {
        self.0.push(PageLines {
            top: media_box.ury,
            height: media_box.ury - media_box.lly,
            ..PageLines::default()
        });
        Ok(())
    }

    fn output_character(
        &mut self,
        at: &Transform,
        width: f64,
        _: f64,
        font_size: f64,
        text: &str,
    ) -> Result<(), OutputError> {
        let page = self.page();
        let length = at.m11.hypot(at.m12).max(f64::MIN_POSITIVE);
        let (right, up) = (at.m11 / length, at.m12 / length);
        let along = at.m31 * right + at.m32 * up;
        let across = at.m31 * up - at.m32 * right;
        let size = font_size * at.determinant().abs().sqrt();
        let moved = (across - page.across).abs();
        let next_line =
            page.word_starts && (moved > size * 1.5 || moved > size * 0.5 && along < page.end);
        match page.lines.last_mut() {
            Some(line) if !next_line => {
                if page.word_starts && along > page.end + size * 0.1 {
                    line.text.push(' ');
                }
                line.text.push_str(text);
                line.sizes += size;
                line.letters += 1.0;
            }
            _ => page.lines.push(Line {
                text: text.to_owned(),
                sizes: size,
                letters: 1.0,
                top: (page.top - at.m32) / page.height,
            }),
        }
        page.word_starts = false;
        page.across = across;
        page.end = along + width * size;
        Ok(())
    }

    fn begin_word(&mut self) -> Result<(), OutputError> {
        self.page().word_starts = true;
        Ok(())
    }

    fn end_word(&mut self) -> Result<(), OutputError> {
        Ok(())
    }

    fn end_line(&mut self) -> Result<(), OutputError> {
        Ok(())
    }

    fn end_page(&mut self) -> Result<(), OutputError> {
        Ok(())
    }
}

fn without_numbers(text: &str) -> String {
    one_line(&text.replace(|c: char| c.is_ascii_digit(), "")).to_lowercase()
}

fn titles(mut outline: Toc, pages: &[Vec<Line>]) -> Vec<Option<String>> {
    let mut sizes: HashMap<i64, usize> = HashMap::new();
    let mut on_pages: HashMap<String, usize> = HashMap::new();
    for page in pages {
        for line in page {
            *sizes.entry((line.size() * 2.0) as i64).or_default() += line.text.len();
        }
        let near_the_top = page.iter().filter(|line| line.top <= TOP_SHARE);
        let distinct: HashSet<_> = near_the_top
            .map(|line| without_numbers(&line.text))
            .collect();
        for line in distinct {
            *on_pages.entry(line).or_default() += 1;
        }
    }
    let body = sizes
        .into_iter()
        .max_by_key(|(size, letters)| (*letters, -size));
    let body = body.map_or(0.0, |(size, _)| size as f64 / 2.0);
    let could_be_one = |line: &&Line| {
        let words = line.text.split_whitespace().count();
        line.top <= TOP_SHARE
            && line.size() >= body * TITLE_OVER_BODY
            && (1..=MOST_TITLE_WORDS).contains(&words)
            && line.text.chars().count() <= MOST_TITLE_CHARS
            && line.text.contains(char::is_alphabetic)
            && !line.text.contains(char::is_control)
            && !line.text.trim_end().ends_with(',')
            && on_pages[&without_numbers(&line.text)] < HEADER_PAGES.max(pages.len() / 2)
    };
    let largest = |page: &Vec<Line>| {
        let lines = page.iter().rev().filter(could_be_one);
        let line = lines.max_by(|a, b| a.size().total_cmp(&b.size()));
        line.map(|line| one_line(&line.text))
    };
    let mut own: Vec<_> = pages.iter().map(largest).collect();
    let has_a_top = |page: &&Vec<Line>| page.iter().any(|line| line.top <= TOP_SHARE);
    let with_text = pages.iter().filter(has_a_top).count();
    if own.iter().flatten().count() * 2 < with_text {
        own.fill(None);
    }
    outline.toc.sort_by_key(|entry| entry.page);
    let mut entries = outline.toc.into_iter().peekable();
    let mut above: Vec<(usize, String)> = Vec::new();
    let path_to = |(own, page): (Option<String>, usize)| {
        while let Some(entry) = entries.next_if(|entry| entry.page <= page) {
            above.retain(|(level, _)| *level < entry.level);
            above.push((entry.level, one_line(&entry.title)));
        }
        let mut path: Vec<_> = above.iter().map(|(_, title)| title.clone()).collect();
        let same = |last: &String, title: &str| without_numbers(last) == without_numbers(title);
        path.extend(own.filter(|own| !path.last().is_some_and(|last| same(last, own))));
        path.retain(|title| !title.is_empty());
        let path: Vec<_> = path
            .iter()
            .map(|title| title.replace(" > ", " › "))
            .collect();
        (!path.is_empty()).then(|| path.join(" > "))
    };
    own.into_iter().zip(1..).map(path_to).collect()
}
