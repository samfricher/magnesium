use std::borrow::Cow;
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::LazyLock;

use encoding_rs::WINDOWS_1252;
use regex::{Captures, Regex};
use serde_json::Value;

use super::policy::has_extension;
use crate::workspace::hex;

const MOST_BYTES: usize = 16 * 1024;
const MOST_LINES: usize = 120;
const LONGEST_TITLE: usize = 256;
const LONGEST_OPERATOR: usize = 4;

fn pattern(pattern: &str) -> Regex {
    Regex::new(pattern).expect("the pattern is valid")
}

static LIGATURE: LazyLock<Regex> = LazyLock::new(|| pattern("[\u{fb00}-\u{fb06}]"));
static NAME_PART: LazyLock<Regex> = LazyLock::new(|| pattern("[0-9]+|[A-Z]*[a-z]+|[A-Z]+"));
static PAGE_ENTRY: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(?m)^.*[^\W\d_]{3}.*[, ]\d+(?:[-–, ]+\d+)*\s*$"));
static MARKDOWN_TITLE: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"^ {0,3}(#{1,6})[ \t]+(.*?)[ \t]*#*[ \t]*(?:\{[#.][^}]*\})?\s*$"));
static FENCE: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?s)^\s*(`{3,}|~{3,})(.*)$"));
static OPERATOR: LazyLock<Regex> = LazyLock::new(|| pattern(r"[!#$%&*+./<=>@\\^|~:-]{2,}"));
static LATEX_TITLE: LazyLock<Regex> = LazyLock::new(|| {
    pattern(concat!(
        r"^[^%]*?\\(?:(part|chapter|section|subsection|subsubsection|paragraph)\*?(?:\[[^\]]*\])?",
        r"|frametitle|begin\{frame\}(?:\[[^\]]*\])?)\{((?:[^{}]|\{[^{}]*\})+)\}",
    ))
});
static HTML_CODE: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(?is)<script\b.*?</script>|<style\b.*?</style>|<!--.*?-->"));
static HTML_TITLE: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(?is)<h([1-6])(?:\s[^>]*)?>(.*?)</h[1-6]>"));
static HTML_TAG: LazyLock<Regex> = LazyLock::new(|| pattern(r"</?[A-Za-z!][^>]*>"));

pub(super) struct Passage {
    pub(super) first: u32,
    pub(super) last: u32,
    pub(super) title: Option<String>,
    pub(super) body: String,
}

pub(crate) fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(crate) fn plain_letters(text: &str) -> Cow<'_, str> {
    const PLAIN: [&str; 7] = ["ff", "fi", "fl", "ffi", "ffl", "st", "st"];
    LIGATURE.replace_all(text, |found: &Captures| {
        let letter = found[0].chars().next().unwrap_or('\u{fb00}');
        PLAIN[letter as usize - 0xfb00]
    })
}

pub(crate) fn operators(text: &str) -> BTreeSet<&str> {
    let runs = OPERATOR.find_iter(text);
    let runs = runs.map(|run| run.as_str().trim_end_matches('.'));
    runs.filter(|run| (2..=LONGEST_OPERATOR).contains(&run.len()))
        .filter(|run| run.contains(|letter| !"-./#".contains(letter)))
        .collect()
}

pub(super) fn operator_word(operator: &str) -> String {
    format!("operator{}", hex(operator.as_bytes()))
}

pub(super) fn searched_words(body: &str) -> String {
    let operators = operators(body).into_iter().map(operator_word);
    std::iter::once(plain_letters(body).into_owned())
        .chain(operators)
        .collect::<Vec<_>>()
        .join(" ")
}

pub(super) fn lists_pages(page: &str) -> bool {
    let lines = page.lines().filter(|line| !line.trim().is_empty()).count();
    lines >= 12 && PAGE_ENTRY.find_iter(page).count() * 2 >= lines
}

pub(super) fn path_words(path: &str) -> String {
    let parts = NAME_PART.find_iter(path).map(|part| part.as_str());
    std::iter::once(path)
        .chain(parts)
        .collect::<Vec<_>>()
        .join(" ")
}

pub(super) fn text_of(path: &Path, bytes: Vec<u8>) -> Option<String> {
    let text = String::from_utf8(bytes)
        .or_else(|error| windows_text(error.as_bytes()).ok_or(error))
        .ok()?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    if text.contains('\0') {
        None
    } else if has_extension(path, &["html", "htm"]) {
        Some(web_page(text))
    } else if has_extension(path, &["ipynb"]) {
        Some(notebook(text).unwrap_or_else(|| text.to_owned()))
    } else {
        Some(text.to_owned())
    }
}

fn windows_text(bytes: &[u8]) -> Option<String> {
    let (text, _) = WINDOWS_1252.decode_without_bom_handling(bytes);
    let is_text = |letter: char| letter.is_whitespace() || !letter.is_control();
    text.chars().all(is_text).then(|| text.into_owned())
}

fn web_page(html: &str) -> String {
    let text = HTML_CODE.replace_all(html, "");
    let text = HTML_TITLE.replace_all(&text, |found: &Captures| {
        let level = "#".repeat(found[1].parse().unwrap_or(1));
        let title = HTML_TAG.replace_all(&found[2], " ");
        format!("\n{level} {}\n", one_line(&title.replace('¶', " ")))
    });
    let text = HTML_TAG.replace_all(&text, " ");
    html_escape::decode_html_entities(&text).into_owned()
}

fn notebook(json: &str) -> Option<String> {
    let notebook: Value = serde_json::from_str(json).ok()?;
    let cells = notebook["cells"].as_array()?.iter().map(|cell| {
        let source = match &cell["source"] {
            Value::Array(lines) => lines.iter().filter_map(Value::as_str).collect(),
            source => source.as_str().unwrap_or_default().to_owned(),
        };
        let fence = if source.contains("```") {
            "~~~~"
        } else {
            "```"
        };
        match cell["cell_type"].as_str() {
            Some("markdown") => format!("{source}\n\n"),
            _ => format!("{fence}\n{source}\n{fence}\n\n"),
        }
    });
    Some(cells.collect())
}

type TitleOf = fn(&str) -> Option<(usize, String)>;

fn markdown_title(line: &str) -> Option<(usize, String)> {
    let found = MARKDOWN_TITLE.captures(line)?;
    Some((found[1].len(), found[2].to_owned()))
}

fn latex_title(line: &str) -> Option<(usize, String)> {
    const LEVELS: &str = "part chapter section subsection subsubsection paragraph";
    let found = LATEX_TITLE.captures(line)?;
    let level = found.get(1).and_then(|name| {
        let mut levels = LEVELS.split(' ');
        levels.position(|level| level == name.as_str())
    });
    Some((level.unwrap_or(usize::MAX), found[2].to_owned()))
}

fn fence_after<'a>(open: Option<&'a str>, line: &'a str) -> Option<&'a str> {
    let Some((_, [run, rest])) = FENCE.captures(line).map(|found| found.extract()) else {
        return open;
    };
    match open {
        None if run.starts_with('~') || !rest.contains('`') => Some(run),
        Some(open) if run.starts_with(open) && rest.trim().is_empty() => None,
        _ => open,
    }
}

pub(super) fn cut(path: &Path, text: &str) -> Vec<Passage> {
    let marked = [
        "md", "markdown", "mdx", "qmd", "rmd", "html", "htm", "ipynb",
    ];
    let is_marked = has_extension(path, &marked);
    let title_of: TitleOf = if is_marked {
        markdown_title
    } else if has_extension(path, &["tex"]) {
        latex_title
    } else {
        |_| None
    };
    let lines = short_lines(text);
    let mut passages = Vec::new();
    let mut above: Vec<(usize, String)> = Vec::new();
    let (mut start, mut fence) = (0, None);
    for (at, (_, line)) in lines.iter().enumerate() {
        if is_marked {
            fence = fence_after(fence, line);
        }
        let title = title_of(line).filter(|(_, title)| fence.is_none() && !title.is_empty());
        if let Some((level, title)) = title {
            cut_section(&lines[start..at], &above, &mut passages);
            above.retain(|(higher, _)| *higher < level);
            let title = &title[..title.floor_char_boundary(LONGEST_TITLE)];
            above.push((level, title.replace(" > ", " › ")));
            start = at;
        }
    }
    cut_section(&lines[start..], &above, &mut passages);
    passages
}

fn short_lines(text: &str) -> Vec<(u32, &str)> {
    let mut lines = Vec::new();
    for (mut line, number) in text.split_inclusive('\n').zip(1..) {
        while line.len() > MOST_BYTES {
            let (piece, rest) = line.split_at(line.floor_char_boundary(MOST_BYTES));
            lines.push((number, piece));
            line = rest;
        }
        lines.push((number, line));
    }
    lines
}

fn cut_section(mut lines: &[(u32, &str)], above: &[(usize, String)], into: &mut Vec<Passage>) {
    let titles = above.iter().map(|(_, title)| title.as_str());
    let title = titles.collect::<Vec<_>>().join(" > ");
    while !lines.is_empty() {
        let mut bytes = 0;
        let fitting = lines.iter().take(MOST_LINES).take_while(|(_, line)| {
            bytes += line.len();
            bytes <= MOST_BYTES
        });
        let most = fitting.count();
        let blank = |at: &usize| lines[*at - 1].1.trim().is_empty();
        let end = match most < lines.len() {
            true => (most / 2 + 1..=most).rev().find(blank).unwrap_or(most),
            false => most,
        };
        let (piece, rest) = lines.split_at(end);
        into.push(Passage {
            first: piece[0].0,
            last: piece[end - 1].0,
            title: Some(title.clone()).filter(|title| !title.is_empty()),
            body: piece.iter().map(|(_, line)| *line).collect(),
        });
        lines = rest;
    }
}
