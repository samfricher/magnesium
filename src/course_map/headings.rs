use std::collections::{BTreeMap, BTreeSet};

use rusqlite::Connection;

use super::store::fail;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Named {
    pub(crate) kind: &'static str,
    pub(crate) number: Option<String>,
}

const DESCRIBED: &[&str] = &[
    "worked",
    "practice",
    "practise",
    "sample",
    "homework",
    "review",
    "exam",
    "midterm",
    "final",
    "test",
    "quiz",
    "tutorial",
    "lecture",
    "challenge",
    "bonus",
    "extra",
    "additional",
    "optional",
    "warm-up",
    "warmup",
    "motivating",
    "running",
    "past",
];
const ENDS_IN_A_PLACE: &[&str] = &[
    "solution",
    "solutions",
    "cont",
    "cont'd",
    "cont’d",
    "contd",
    "con't",
    "continued",
];

fn keyword(word: &str) -> Option<(&'static str, bool)> {
    Some(match word {
        "exercise" => ("exercise", false),
        "problem" => ("exercise", true),
        "example" => ("example", false),
        "question" => ("question", true),
        "ex" | "prob" => ("exercise", true),
        "q" => ("question", true),
        _ => return None,
    })
}

fn after_outline_number(text: &str) -> &str {
    let rest = text.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.');
    if rest.len() == text.len() {
        return text;
    }
    let rest = rest.strip_prefix(')').unwrap_or(rest);
    if rest.starts_with(char::is_whitespace) {
        rest.trim_start()
    } else {
        text
    }
}

fn words(text: &str) -> Vec<String> {
    text.split_whitespace()
        .map(|word| {
            word.trim_matches(|c: char| !c.is_alphanumeric())
                .to_lowercase()
        })
        .filter(|word| !word.is_empty())
        .collect()
}

fn leads_elsewhere(rest: &str) -> bool {
    let words = words(rest);
    let (Some(first), Some(last)) = (words.first(), words.last()) else {
        return false;
    };
    ENDS_IN_A_PLACE.contains(&first.as_str())
        || ENDS_IN_A_PLACE.contains(&last.as_str())
        || (words.len() <= 2
            && matches!(
                first.as_str(),
                "answer" | "answers" | "hint" | "hints" | "proof"
            ))
}

fn number(text: &str) -> Option<(String, &str)> {
    let mut end = 0;
    let bytes = text.as_bytes();
    while end < bytes.len() {
        let byte = bytes[end];
        let joins = matches!(byte, b'.' | b'-')
            && end > 0
            && bytes.get(end + 1).is_some_and(u8::is_ascii_digit);
        if !byte.is_ascii_digit() && !joins {
            break;
        }
        end += 1;
    }
    if end == 0 {
        return None;
    }
    let mut after = text[end..].chars();
    if let Some(letter) = after.next().filter(char::is_ascii_alphabetic)
        && !after.next().is_some_and(char::is_alphanumeric)
    {
        end += letter.len_utf8();
    }
    let rest = &text[end..];
    (!rest.starts_with(char::is_alphanumeric)).then(|| (text[..end].to_lowercase(), rest))
}

fn letter(text: &str) -> Option<(String, &str)> {
    let end = text
        .find(|c: char| !c.is_ascii_uppercase())
        .unwrap_or(text.len());
    let (name, rest) = text.split_at(end);
    let known = name.len() == 1 || (!name.is_empty() && name.chars().all(|c| "IVX".contains(c)));
    let closed = rest.trim_start();
    (known
        && !rest.starts_with(char::is_alphanumeric)
        && (closed.is_empty() || closed.starts_with(['.', ':', ')', '(', '[', '-', '–', '—', ','])))
    .then(|| (name.to_lowercase(), rest))
}

pub(crate) fn names(title: &str) -> Option<Named> {
    let text = title.trim().trim_matches(['*', '_', '`', '#', '•']).trim();
    let mut text = after_outline_number(text);
    let mut described = 0;
    loop {
        let end = text
            .find(|c: char| !c.is_alphabetic() && c != '-')
            .unwrap_or(text.len());
        let end = text[..end].trim_end_matches('-').len();
        let word = text[..end].to_lowercase();
        let rest = &text[end..];
        if let Some((kind, needs_number)) = keyword(&word) {
            let named = rest.trim_start_matches(|c: char| c.is_whitespace() || ".#".contains(c));
            if let Some((number, rest)) = number(named) {
                return (!leads_elsewhere(rest)).then_some(Named {
                    kind,
                    number: Some(number),
                });
            }
            if matches!(word.as_str(), "ex" | "prob" | "q") {
                return None;
            }
            if let Some((number, rest)) = letter(named) {
                return (!leads_elsewhere(rest)).then_some(Named {
                    kind,
                    number: Some(number),
                });
            }
            let rest = rest.trim_start();
            let name = rest.trim_start_matches(|c: char| !c.is_alphanumeric());
            return ((!needs_number || described > 0)
                && rest.starts_with([':', '.', '(', '-', '–', '—'])
                && name.chars().filter(|c| c.is_alphabetic()).count() >= 3
                && !leads_elsewhere(name))
            .then_some(Named { kind, number: None });
        }
        if described == 2
            || !DESCRIBED.contains(&word.as_str())
            || !rest.starts_with(char::is_whitespace)
        {
            return None;
        }
        described += 1;
        text = rest.trim_start();
    }
}

struct Row {
    id: String,
    file: String,
    parent: Option<String>,
    kind: String,
    extracted: bool,
    title: String,
    reference: Option<String>,
}

fn rows(conn: &Connection, file: Option<&str>) -> Result<Vec<Row>, String> {
    let mut statement = conn
        .prepare(
            "SELECT id, file, parent, kind, origin = 'extracted', title, ref FROM items
              WHERE file IS NOT NULL AND (?1 IS NULL OR file = ?1) ORDER BY file, position, id",
        )
        .map_err(fail)?;
    statement
        .query_map([file], |r| {
            Ok(Row {
                id: r.get(0)?,
                file: r.get(1)?,
                parent: r.get(2)?,
                kind: r.get(3)?,
                extracted: r.get(4)?,
                title: r.get(5)?,
                reference: r.get(6)?,
            })
        })
        .map_err(fail)?
        .collect::<Result<_, _>>()
        .map_err(fail)
}

fn asked(kind: &str) -> bool {
    matches!(kind, "exercise" | "question" | "example")
}

pub(crate) fn become_items(
    conn: &Connection,
    file: Option<&str>,
    among: Option<&BTreeSet<String>>,
) -> Result<usize, String> {
    let rows = rows(conn, file)?;
    let mut by_hand: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
    for row in rows.iter().filter(|r| !r.extracted && asked(&r.kind)) {
        let numbers = by_hand.entry(&row.file).or_default();
        if let Some(reference) = &row.reference {
            numbers.insert(
                reference
                    .trim_start_matches(|c: char| !c.is_ascii_digit())
                    .to_owned(),
            );
        }
        numbers.extend(names(&row.title).and_then(|named| named.number));
    }
    let mut seen: BTreeSet<(&str, Option<&str>, &str, String)> = BTreeSet::new();
    let mut made = 0;
    for row in rows.iter().filter(|r| r.extracted) {
        let Some(named) = names(&row.title) else {
            continue;
        };
        let whole_file = named.number.as_ref().is_some_and(|n| n.contains('.'));
        let key = (
            row.file.as_str(),
            row.parent.as_deref().filter(|_| !whole_file),
            named.kind,
            named
                .number
                .clone()
                .unwrap_or_else(|| row.title.to_lowercase()),
        );
        if asked(&row.kind) {
            seen.insert(key);
            continue;
        }
        if row.kind != "section"
            || among.is_some_and(|among| !among.contains(&row.id))
            || named.number.as_ref().is_some_and(|number| {
                by_hand
                    .get(row.file.as_str())
                    .is_some_and(|numbers| numbers.contains(number))
            })
            || !seen.insert(key)
        {
            continue;
        }
        made += conn
            .execute(
                "UPDATE items SET kind = ?2 WHERE id = ?1",
                [row.id.as_str(), named.kind],
            )
            .map_err(fail)?;
    }
    Ok(made)
}
