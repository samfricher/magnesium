use std::collections::{BTreeMap, BTreeSet};

use super::map::{Item, Map};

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

fn asked(kind: &str) -> bool {
    matches!(kind, "exercise" | "question" | "example")
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Place<'a> {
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
    item: &'a Item,
    named: Named,
    place: Place<'a>,
}

fn heading(item: &Item) -> Option<Heading<'_>> {
    let named = names(&item.title)?;
    let one_in_the_file = named.number.as_ref().is_some_and(|n| n.contains('.'));
    let number = named.number.clone();
    let place = Place {
        parent: item.parent.as_deref().filter(|_| !one_in_the_file),
        kind: named.kind,
        number: number.unwrap_or_else(|| item.title.to_lowercase()),
        part: named.part.clone(),
    };
    Some(Heading { item, named, place })
}

fn read_by_hand<'a>(
    map: &Map,
    items: &[&'a Item],
    headings: &[Heading<'a>],
    wholes: &BTreeSet<Place<'a>>,
) -> BTreeSet<Place<'a>> {
    let by_hand = |item: &&&Item| item.origin != "extracted" && asked(&item.kind);
    let mut by_hand = items.iter().filter(by_hand).collect::<Vec<_>>();
    by_hand.sort_by_key(|item| (item.parent.is_none(), item.anchor_start.is_none()));
    let mut taken = BTreeSet::new();
    for item in by_hand {
        let titled = names(&item.title).filter(|named| named.number.is_some());
        let kind = titled.as_ref().map_or(&*item.kind, |named| named.kind);
        let from_ref = || {
            let reference = item.r#ref.as_deref()?;
            let number = reference.trim_start_matches(|c: char| !c.is_ascii_digit());
            (!number.is_empty()).then(|| number.to_lowercase())
        };
        let Some(label) = titled.as_ref().and_then(Named::label).or_else(from_ref) else {
            continue;
        };
        let within = map.above(&item.id);
        let alike = headings
            .iter()
            .filter(|heading| (heading.named.kind == "example") == (kind == "example"));
        let best = alike
            .filter_map(|heading| {
                let whole = heading.place.whole();
                let place = if heading.named.label().as_ref() == Some(&label) {
                    heading.place.clone()
                } else if heading.named.part.is_some()
                    && heading.named.number.as_ref() == Some(&label)
                    && !wholes.contains(&whole)
                {
                    whole
                } else {
                    return None;
                };
                let apart = match place.parent {
                    _ if within.contains(&&*heading.item.id) => 0,
                    Some(parent) if within.contains(&parent) => 1,
                    Some(_) if item.parent.is_some() => return None,
                    _ => 2,
                };
                let anchors = item.anchor_start.zip(heading.item.anchor_start);
                let far = anchors.map_or(u32::MAX, |(a, b)| a.abs_diff(b));
                let rank = (apart, heading.named.kind != kind, far);
                (!taken.contains(&place)).then_some((rank, place))
            })
            .min_by_key(|(rank, _)| *rank);
        taken.extend(best.map(|(_, place)| place));
    }
    taken
}

pub(crate) fn become_items(
    map: &Map,
    code: &str,
    made: &BTreeSet<String>,
) -> Vec<(String, &'static str)> {
    let mut items = map.in_file(code).collect::<Vec<_>>();
    items.sort_by_key(|item| (item.position, &item.id));
    let extracted = items.iter().filter(|item| item.origin == "extracted");
    let headings = extracted
        .filter_map(|item| heading(item))
        .collect::<Vec<_>>();
    let wholes = headings
        .iter()
        .filter(|heading| heading.named.part.is_none())
        .map(|heading| heading.place.clone())
        .collect::<BTreeSet<_>>();
    let by_id: BTreeMap<&str, &Named> = headings
        .iter()
        .map(|heading| (&*heading.item.id, &heading.named))
        .collect();
    let in_a_whole = |heading: &Heading<'_>| {
        let whole_of_it = |id: &&str| {
            by_id.get(id).is_some_and(|named| {
                named.part.is_none()
                    && named.kind == heading.named.kind
                    && named.number == heading.named.number
            })
        };
        heading.named.part.is_some()
            && (wholes.contains(&heading.place.whole())
                || map.above(&heading.item.id).iter().any(whole_of_it))
    };
    let by_hand = read_by_hand(map, &items, &headings, &wholes);
    let mut seen: BTreeSet<&Place<'_>> = headings
        .iter()
        .filter(|heading| asked(&heading.item.kind))
        .map(|heading| &heading.place)
        .collect();
    let mut found = Vec::new();
    for heading in &headings {
        if heading.item.kind == "section"
            && made.contains(&heading.item.id)
            && !in_a_whole(heading)
            && !by_hand.contains(&heading.place)
            && !by_hand.contains(&heading.place.whole())
            && seen.insert(&heading.place)
        {
            found.push((heading.item.id.clone(), heading.named.kind));
        }
    }
    found
}
