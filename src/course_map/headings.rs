use std::collections::{BTreeMap, BTreeSet};

use rusqlite::Connection;

use super::store::fail;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Named {
    pub(crate) kind: &'static str,
    pub(crate) number: Option<String>,
    pub(crate) part: Option<String>,
}

impl Named {
    fn label(&self) -> Option<String> {
        let number = self.number.as_deref()?;
        Some(format!("{number}{}", self.part.as_deref().unwrap_or("")))
    }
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

fn part_label(text: &str) -> Option<(&str, &str)> {
    let end = text
        .find(|c: char| !c.is_ascii_alphabetic())
        .unwrap_or(text.len());
    let (label, rest) = text.split_at(end);
    let roman = label.len() <= 4 && label.chars().all(|c| "ivxIVX".contains(c));
    (!label.is_empty()
        && (label.len() == 1 || roman)
        && !rest.starts_with(|c: char| c.is_alphanumeric() || "'’".contains(c)))
    .then_some((label, rest))
}

fn closed_part(text: &str) -> Option<(&str, &str)> {
    let (label, rest) = part_label(text.strip_prefix('(').unwrap_or(text))?;
    Some((label, rest.strip_prefix(')')?))
}

fn part(rest: &str) -> Option<(String, &str)> {
    let text = rest
        .trim_start_matches(|c: char| c.is_whitespace() || ".:,".contains(c))
        .trim_start();
    let called = text
        .get(..4)
        .filter(|word| word.eq_ignore_ascii_case("part"))
        .map(|_| &text[4..])
        .filter(|after| after.starts_with(|c: char| c.is_whitespace() || c == '('))
        .map(str::trim_start);
    let (label, mut rest) = match called {
        Some(after) => closed_part(after).or_else(|| part_label(after))?,
        None => closed_part(text).or_else(|| part_label(rest.strip_prefix('.')?))?,
    };
    let mut named = label.to_lowercase();
    while let Some((label, after)) = closed_part(rest.trim_start()) {
        named = format!("{named}.{}", label.to_lowercase());
        rest = after;
    }
    Some((named, rest))
}

fn numbered(kind: &'static str, number: String, rest: &str) -> Option<Named> {
    let (part, rest) = match part(rest) {
        Some((part, rest)) => (Some(part), rest),
        None => (None, rest),
    };
    (!leads_elsewhere(rest)).then_some(Named {
        kind,
        number: Some(number),
        part,
    })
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
                return numbered(kind, number, rest);
            }
            if matches!(word.as_str(), "ex" | "prob" | "q") {
                return None;
            }
            if let Some((number, rest)) = letter(named) {
                return numbered(kind, number, rest);
            }
            let rest = rest.trim_start();
            let name = rest.trim_start_matches(|c: char| !c.is_alphanumeric());
            return ((!needs_number || described > 0)
                && rest.starts_with([':', '.', '(', '-', '–', '—'])
                && name.chars().filter(|c| c.is_alphabetic()).count() >= 3
                && !leads_elsewhere(name))
            .then_some(Named {
                kind,
                number: None,
                part: None,
            });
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
    anchor: Option<i64>,
}

fn rows(conn: &Connection, file: Option<&str>) -> Result<Vec<Row>, String> {
    let mut statement = conn
        .prepare(
            "SELECT id, file, parent, kind, origin = 'extracted', title, ref, anchor_start FROM items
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
                anchor: r.get(7)?,
            })
        })
        .map_err(fail)?
        .collect::<Result<_, _>>()
        .map_err(fail)
}

fn asked(kind: &str) -> bool {
    matches!(kind, "exercise" | "question" | "example")
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Place<'a> {
    file: &'a str,
    parent: Option<&'a str>,
    kind: &'static str,
    number: String,
    part: Option<String>,
}

impl Place<'_> {
    fn whole(&self) -> Self {
        Self {
            part: None,
            ..self.clone()
        }
    }
}

struct Heading<'a> {
    row: &'a Row,
    named: Named,
    place: Place<'a>,
}

fn heading(row: &Row) -> Option<Heading<'_>> {
    let named = names(&row.title)?;
    let one_in_the_file = named.number.as_ref().is_some_and(|n| n.contains('.'));
    let place = Place {
        file: &row.file,
        parent: row.parent.as_deref().filter(|_| !one_in_the_file),
        kind: named.kind,
        number: named
            .number
            .clone()
            .unwrap_or_else(|| row.title.to_lowercase()),
        part: named.part.clone(),
    };
    Some(Heading { row, named, place })
}

fn around<'a>(parents: &BTreeMap<&'a str, &'a str>, id: &'a str) -> Vec<&'a str> {
    let mut found = Vec::new();
    let mut at = id;
    while let Some(parent) = parents.get(at)
        && !found.contains(parent)
    {
        found.push(*parent);
        at = parent;
    }
    found
}

fn read_by_hand<'a>(
    rows: &'a [Row],
    headings: &[Heading<'a>],
    wholes: &BTreeSet<Place<'a>>,
    parents: &BTreeMap<&'a str, &'a str>,
) -> BTreeSet<Place<'a>> {
    let mut by_hand: Vec<&Row> = rows
        .iter()
        .filter(|row| !row.extracted && asked(&row.kind))
        .collect();
    by_hand.sort_by_key(|row| (row.parent.is_none(), row.anchor.is_none()));
    let mut taken: BTreeSet<Place<'a>> = BTreeSet::new();
    for row in by_hand {
        let titled = names(&row.title).filter(|named| named.number.is_some());
        let kind = titled
            .as_ref()
            .map_or(row.kind.as_str(), |named| named.kind);
        let Some(label) = titled.as_ref().and_then(Named::label).or_else(|| {
            let reference = row.reference.as_deref()?;
            let number = reference.trim_start_matches(|c: char| !c.is_ascii_digit());
            (!number.is_empty()).then(|| number.to_lowercase())
        }) else {
            continue;
        };
        let within = around(parents, &row.id);
        let best = headings
            .iter()
            .filter(|heading| {
                heading.row.file == row.file
                    && (heading.named.kind == "example") == (kind == "example")
            })
            .filter_map(|heading| {
                let place = if heading.named.label().as_ref() == Some(&label) {
                    heading.place.clone()
                } else if heading.named.part.is_some()
                    && heading.named.number.as_ref() == Some(&label)
                    && !wholes.contains(&heading.place.whole())
                {
                    heading.place.whole()
                } else {
                    return None;
                };
                let apart = match place.parent {
                    _ if within.contains(&heading.row.id.as_str()) => 0,
                    Some(parent) if within.contains(&parent) => 1,
                    Some(_) if row.parent.is_some() => return None,
                    _ => 2,
                };
                let far = row
                    .anchor
                    .zip(heading.row.anchor)
                    .map_or(i64::MAX, |(a, b)| (a - b).abs());
                (!taken.contains(&place))
                    .then_some(((apart, heading.named.kind != kind, far), place))
            })
            .min_by(|a, b| a.0.cmp(&b.0));
        taken.extend(best.map(|(_, place)| place));
    }
    taken
}

pub(crate) fn become_items(
    conn: &Connection,
    file: Option<&str>,
    among: Option<&BTreeSet<String>>,
) -> Result<usize, String> {
    let rows = rows(conn, file)?;
    let parents: BTreeMap<&str, &str> = rows
        .iter()
        .filter_map(|row| Some((row.id.as_str(), row.parent.as_deref()?)))
        .collect();
    let headings: Vec<Heading<'_>> = rows
        .iter()
        .filter(|row| row.extracted)
        .filter_map(heading)
        .collect();
    let wholes: BTreeSet<Place<'_>> = headings
        .iter()
        .filter(|heading| heading.named.part.is_none())
        .map(|heading| heading.place.clone())
        .collect();
    let by_id: BTreeMap<&str, &Named> = headings
        .iter()
        .map(|heading| (heading.row.id.as_str(), &heading.named))
        .collect();
    let in_a_whole = |heading: &Heading<'_>| {
        heading.named.part.is_some()
            && (wholes.contains(&heading.place.whole())
                || around(&parents, &heading.row.id).iter().any(|id| {
                    by_id.get(id).is_some_and(|named| {
                        named.part.is_none()
                            && named.kind == heading.named.kind
                            && named.number == heading.named.number
                    })
                }))
    };
    let by_hand = read_by_hand(&rows, &headings, &wholes, &parents);
    let mut seen: BTreeSet<&Place<'_>> = headings
        .iter()
        .filter(|heading| asked(&heading.row.kind))
        .map(|heading| &heading.place)
        .collect();
    let mut made = 0;
    for heading in &headings {
        let row = heading.row;
        if row.kind != "section"
            || among.is_some_and(|among| !among.contains(&row.id))
            || in_a_whole(heading)
            || by_hand.contains(&heading.place)
            || by_hand.contains(&heading.place.whole())
            || !seen.insert(&heading.place)
        {
            continue;
        }
        made += conn
            .execute(
                "UPDATE items SET kind = ?2 WHERE id = ?1",
                [row.id.as_str(), heading.named.kind],
            )
            .map_err(fail)?;
    }
    Ok(made)
}
