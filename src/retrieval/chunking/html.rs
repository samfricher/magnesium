use super::{Heading, LineRange};
use crate::retrieval::text::one_line;

pub(super) fn plain_text(html: &str) -> String {
    decode_entities(&without_tags(html))
}

pub(crate) fn without_tags(html: &str) -> String {
    let mut text = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(open) = rest.find('<') {
        text.push_str(&rest[..open]);
        let tag = &rest[open..];
        let starts_a_tag = tag[1..]
            .starts_with(|next: char| next.is_ascii_alphabetic() || matches!(next, '/' | '!'));
        match starts_a_tag.then(|| tag.find('>')) {
            Some(Some(close)) => {
                text.extend(tag[..close].chars().filter(|next| *next == '\n'));
                text.push(' ');
                rest = &tag[close + 1..];
            }
            Some(None) => {
                rest = tag;
                break;
            }
            None => {
                text.push('<');
                rest = &tag[1..];
            }
        }
    }
    text.push_str(rest);
    text
}

pub(super) fn headings(text: &str, lines: &[LineRange]) -> Vec<Heading> {
    let mut headings = vec![None; lines.len()];
    let lower = text.to_ascii_lowercase();
    let mut never_closed = [false; 7];
    let mut at = 0;
    while let Some(found) = lower[at..].find('<') {
        let open = at + found;
        let rest = &lower[open..];
        if let Some(skip) = ["<script", "<style", "<!--"]
            .iter()
            .find(|tag| rest.starts_with(**tag))
        {
            let close = match *skip {
                "<script" => "</script",
                "<style" => "</style",
                _ => "-->",
            };
            at = lower[open..]
                .find(close)
                .map_or(lower.len(), |end| open + end + close.len());
            continue;
        }
        let level = rest
            .as_bytes()
            .get(1)
            .filter(|byte| **byte == b'h')
            .and(rest.as_bytes().get(2))
            .filter(|digit| (b'1'..=b'6').contains(*digit))
            .filter(|_| {
                rest.as_bytes()
                    .get(3)
                    .is_some_and(|next| *next == b'>' || next.is_ascii_whitespace())
            })
            .map(|digit| usize::from(digit - b'0'));
        let Some(level) = level else {
            at = open + 1;
            continue;
        };
        let Some(body_start) = lower[open..].find('>').map(|end| open + end + 1) else {
            break;
        };
        let close = format!("</h{level}");
        let Some(body_end) = (!never_closed[level])
            .then(|| lower[body_start..].find(&close))
            .flatten()
            .map(|end| body_start + end)
        else {
            never_closed[level] = true;
            at = body_start;
            continue;
        };
        let inner = &lower[body_start..body_end];
        let cut = [
            "<div", "<p", "<ul", "<ol", "<button", "<table", "<form", "<nav",
        ]
        .iter()
        .filter_map(|tag| inner.find(tag))
        .min()
        .map_or(body_end, |offset| body_start + offset);
        let title = title_text(&text[body_start..cut]);
        let line = lines.partition_point(|line| line.end <= open);
        if !title.is_empty() && line < headings.len() && headings[line].is_none() {
            headings[line] = Some((level, title));
        }
        at = body_end;
    }
    headings
}

fn title_text(fragment: &str) -> String {
    one_line(&plain_text(fragment).replace(['¶', '#'], " "))
}

fn decode_entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        rest = &rest[amp..];
        let Some(semi) = rest.bytes().take(12).position(|byte| byte == b';') else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let name = &rest[1..semi];
        let decoded = match name {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            "lsquo" => Some('‘'),
            "rsquo" => Some('’'),
            "ldquo" => Some('“'),
            "rdquo" => Some('”'),
            "ndash" => Some('–'),
            "mdash" => Some('—'),
            "hellip" => Some('…'),
            _ => name
                .strip_prefix("#x")
                .or_else(|| name.strip_prefix("#X"))
                .and_then(|hex| u32::from_str_radix(hex, 16).ok())
                .or_else(|| name.strip_prefix('#').and_then(|dec| dec.parse().ok()))
                .and_then(char::from_u32),
        };
        match decoded {
            Some(character) => {
                out.push(character);
                rest = &rest[semi + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}
