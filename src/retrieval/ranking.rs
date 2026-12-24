use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;

use super::chunking::ChunkDraft;
use super::chunking::code::words_in_name;
use super::policy::has_extension;

const MIN_REPEATED_CHUNKS: usize = 4;
const REPEATED_CHUNK_PERCENT: usize = 60;

fn normalized_line(line: &str) -> Option<String> {
    let normalized = line
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    (!normalized.is_empty()).then_some(normalized)
}

pub(super) fn navigation_lines(bodies: &[&str]) -> HashSet<String> {
    if bodies.len() < MIN_REPEATED_CHUNKS {
        return HashSet::new();
    }
    let mut counts: HashMap<String, usize> = HashMap::new();
    for body in bodies {
        let mut seen = HashSet::new();
        for line in body.lines() {
            if let Some(normalized) = normalized_line(line)
                && seen.insert(normalized.clone())
            {
                *counts.entry(normalized).or_insert(0) += 1;
            }
        }
    }
    counts
        .into_iter()
        .filter(|(_, count)| {
            *count >= MIN_REPEATED_CHUNKS && *count * 100 >= bodies.len() * REPEATED_CHUNK_PERCENT
        })
        .map(|(line, _)| line)
        .collect()
}

fn ranking_body(body: &str, navigation: &HashSet<String>) -> String {
    body.lines()
        .filter(|line| {
            normalized_line(line).is_none_or(|normalized| !navigation.contains(&normalized))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

const LONGEST_TITLE: usize = 120;
const LONGEST_OPERATOR: usize = 4;

pub(super) struct SearchWords {
    pub(super) path: String,
    pub(super) title: Option<String>,
    pub(super) body: Option<String>,
    pub(super) names: String,
    pub(super) symbols: String,
}

pub(super) fn search_words(
    path: &str,
    passage: &ChunkDraft,
    navigation: &HashSet<String>,
) -> SearchWords {
    let mut body = ranking_body(&passage.body, navigation);
    if has_extension(Path::new(path), &["html", "htm"]) {
        body = without_tags(&body);
    }
    let body = plain_letters(&body).into_owned();
    let title = match passage.structural_path.as_deref() {
        Some(page) if is_page_number(page) => body
            .lines()
            .map(str::trim)
            .find(|line| line.chars().count() > 2)
            .map(|line| line.chars().take(LONGEST_TITLE).collect()),
        other => other.map(|title| plain_letters(title).into_owned()),
    };
    let mut names = Vec::new();
    for name in &passage.defines {
        names.push(name.as_str());
        names.extend(words_in_name(name));
    }
    let names = names.join(" ");
    let mut symbols = names.clone();
    for operator in operator_words(&body) {
        symbols.push(' ');
        symbols.push_str(&operator);
    }
    let as_stored = body.lines().eq(plain_letters(&passage.body).lines());
    SearchWords {
        path: path_words(path),
        title,
        body: (!as_stored).then_some(body),
        names,
        symbols,
    }
}

fn without_tags(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('<') {
        plain.push_str(&rest[..open]);
        let tag = &rest[open..];
        let starts_a_tag = tag[1..]
            .starts_with(|next: char| next.is_ascii_alphabetic() || matches!(next, '/' | '!'));
        match tag.find('>') {
            Some(close) if starts_a_tag => {
                plain.push(' ');
                rest = &tag[close + 1..];
            }
            _ => {
                plain.push('<');
                rest = &tag[1..];
            }
        }
    }
    plain.push_str(rest);
    plain
}

fn is_page_number(title: &str) -> bool {
    title.strip_prefix("page ").is_some_and(|number| {
        !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())
    })
}

pub(crate) fn plain_letters(text: &str) -> Cow<'_, str> {
    if !text.contains(|character| ('\u{fb00}'..='\u{fb06}').contains(&character)) {
        return Cow::Borrowed(text);
    }
    let mut plain = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '\u{fb00}' => plain.push_str("ff"),
            '\u{fb01}' => plain.push_str("fi"),
            '\u{fb02}' => plain.push_str("fl"),
            '\u{fb03}' => plain.push_str("ffi"),
            '\u{fb04}' => plain.push_str("ffl"),
            '\u{fb05}' | '\u{fb06}' => plain.push_str("st"),
            other => plain.push(other),
        }
    }
    Cow::Owned(plain)
}

fn path_words(path: &str) -> String {
    let mut words = String::with_capacity(path.len() + 8);
    let mut before = ' ';
    for character in path.chars() {
        let character = if character == '_' { ' ' } else { character };
        let joined = (before.is_alphabetic() && character.is_numeric())
            || (before.is_numeric() && character.is_alphabetic())
            || (before.is_lowercase() && character.is_uppercase());
        if joined {
            words.push(' ');
        }
        words.push(character);
        before = character;
    }
    words
}

fn in_an_operator(character: char) -> bool {
    "<>=|&*+-/.:$!@%^~\\?".contains(character)
}

pub(super) fn operator_words(text: &str) -> BTreeSet<String> {
    text.split(|character| !in_an_operator(character))
        .filter(|operator| {
            (2..=LONGEST_OPERATOR).contains(&operator.len())
                && !operator.trim_start_matches(&operator[..1]).is_empty()
                || matches!(*operator, "==" | "++" | "&&" | "||" | "::" | ">>" | "<<")
        })
        .map(|operator| {
            operator.bytes().fold("operator".to_owned(), |word, byte| {
                format!("{word}{byte:02x}")
            })
        })
        .collect()
}
