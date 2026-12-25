use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag};

use super::{LineRange, Outline, kept_lines, line_at};

pub(super) fn outline(text: &str, lines: &[LineRange]) -> Outline {
    let mut outline = Outline {
        headings: vec![None; lines.len()],
        keep: Vec::new(),
    };
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_HEADING_ATTRIBUTES
        | Options::ENABLE_MATH;
    let body = front_matter(text);
    if body > 0 {
        outline.keep.push(kept_lines(lines, 0, body));
    }
    let mut depth = 0_usize;
    for (event, range) in Parser::new_ext(&text[body..], options).into_offset_iter() {
        let range = range.start + body..range.end + body;
        match event {
            Event::Start(tag) => {
                match tag {
                    Tag::Heading { level, .. } if depth == 0 => {
                        let line = line_at(lines, range.start);
                        if outline.headings[line].is_none() {
                            outline.headings[line] =
                                title(&text[range.clone()]).map(|title| (rank(level), title));
                        }
                    }
                    Tag::CodeBlock(_) | Tag::Table(_) => {
                        outline.keep.push(kept_lines(lines, range.start, range.end));
                    }
                    _ => {}
                }
                depth += 1;
            }
            Event::End(_) => depth = depth.saturating_sub(1),
            Event::DisplayMath(_) => outline.keep.push(kept_lines(lines, range.start, range.end)),
            _ => {}
        }
    }
    outline
}

fn front_matter(text: &str) -> usize {
    let mut lines = text.split_inclusive('\n');
    let Some(first) = lines.next() else {
        return 0;
    };
    let open = first.trim_end();
    if open != "---" && open != "+++" {
        return 0;
    }
    let mut end = first.len();
    for (index, line) in lines.enumerate() {
        end += line.len();
        let mark = line.trim_end();
        if index == 0 && mark.is_empty() {
            return 0;
        }
        if mark == open || (open == "---" && mark == "...") {
            return end;
        }
    }
    0
}

fn rank(level: HeadingLevel) -> usize {
    match level {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

fn are_attributes(braced: &str) -> bool {
    !braced.trim().is_empty()
        && braced.split_whitespace().all(|item| {
            item == "-"
                || item.starts_with(['#', '.'])
                || item.split_once('=').is_some_and(|(name, value)| {
                    let is_name =
                        |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ':');
                    !name.is_empty() && name.chars().all(is_name) && !value.is_empty()
                })
        })
}

fn title(source: &str) -> Option<String> {
    let source = source.trim_end_matches(['\r', '\n']);
    let first = source.lines().next().unwrap_or("").trim_start();
    let marks = first.bytes().take_while(|byte| *byte == b'#').count();
    let atx = (1..=6).contains(&marks)
        && first
            .as_bytes()
            .get(marks)
            .is_none_or(|next| matches!(next, b' ' | b'\t'));
    let mut heading = if atx {
        first[marks..].trim().to_owned()
    } else {
        let mut content = source.lines().collect::<Vec<_>>();
        if content.len() > 1 {
            content.pop();
        }
        content
            .iter()
            .map(|line| line.trim())
            .filter(|line| !line.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    };
    if heading.ends_with('}')
        && let Some(open) = heading.rfind(" {")
        && are_attributes(&heading[open + 2..heading.len() - 1])
    {
        heading.truncate(open);
        heading.truncate(heading.trim_end().len());
    }
    if atx {
        let unclosed = heading.trim_end_matches('#');
        if unclosed.len() < heading.len() && (unclosed.is_empty() || unclosed.ends_with(' ')) {
            heading.truncate(unclosed.trim_end().len());
        }
    }
    (!heading.is_empty()).then_some(heading)
}
