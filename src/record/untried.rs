use std::collections::{BTreeMap, BTreeSet};

use chrono::NaiveDate;
use serde_json::{Value, json};

use super::book::Book;
use crate::course_map::{File, Item, ItemKind, Map, RecordTarget};

const AFTER_THE_PLAN: usize = usize::MAX;
const REF_WORDS: [(&str, &str); 11] = [
    ("", "exercise"),
    ("e", "exercise"),
    ("ex", "exercise"),
    ("exercise", "exercise"),
    ("p", "exercise"),
    ("prob", "exercise"),
    ("problem", "exercise"),
    ("q", "exercise"),
    ("question", "exercise"),
    ("eg", "example"),
    ("example", "example"),
];

type First = (i64, NaiveDate);
pub(super) type Tried = BTreeMap<String, First>;

#[derive(Clone, Debug)]
pub(crate) struct Untried {
    pub(crate) item: String,
    pub(crate) kind: Option<ItemKind>,
    pub(crate) idea: Option<String>,
    pub(crate) by: Option<String>,
    pub(crate) block: Option<(i64, String)>,
    place: usize,
}

impl Untried {
    pub(crate) fn to_set(&self) -> &str {
        self.by.as_deref().unwrap_or(&self.item)
    }
}

type Number = (&'static str, String);

fn digits(text: &str) -> Option<&str> {
    let starts_with_digit = |text: &str| text.starts_with(|c: char| c.is_ascii_digit());
    let end = text
        .char_indices()
        .find(|(at, c)| match c {
            '.' => !starts_with_digit(&text[at + 1..]),
            _ => !c.is_ascii_digit(),
        })
        .map_or(text.len(), |(at, _)| at);
    starts_with_digit(text).then(|| &text[..end])
}

fn number_in_ref(reference: &str) -> Option<Number> {
    let at = reference.find(|c: char| c.is_ascii_digit())?;
    let word = reference[..at].trim_end_matches(['.', '-', '_', ' ']);
    let class = REF_WORDS.iter().find(|(said, _)| *said == word)?.1;
    let number = digits(&reference[at..])?;
    number.contains('.').then(|| (class, number.to_owned()))
}

fn ends_there(name: &str, rest: &str) -> bool {
    let after_a_digit = name.ends_with(|c: char| c.is_ascii_digit());
    let mut next = rest.chars();
    match next.next() {
        None => true,
        Some('.') if after_a_digit => !next.next().is_some_and(|c| c.is_ascii_digit()),
        Some(c) if c.is_alphanumeric() => after_a_digit && c.is_alphabetic(),
        Some(_) => true,
    }
}

struct Names<'a> {
    map: &'a Map,
    by_reference: BTreeMap<String, Option<&'a str>>,
    by_number: BTreeMap<Number, Vec<&'a str>>,
}

impl<'a> Names<'a> {
    fn of(map: &'a Map) -> Self {
        let mut by_reference: BTreeMap<String, Option<&str>> = BTreeMap::new();
        let mut by_number: BTreeMap<Number, Vec<&str>> = BTreeMap::new();
        for item in &map.items {
            let id = &*item.id;
            let reference = item.r#ref.as_deref().unwrap_or("").trim();
            if !reference.is_empty() {
                by_reference
                    .entry(reference.to_lowercase())
                    .and_modify(|only| *only = None)
                    .or_insert(Some(id));
            }
            if item.kind.is_problem()
                && let Some(number) = number_in_ref(&map.title(id).trim().to_lowercase())
            {
                by_number.entry(number).or_default().push(id);
            }
        }
        Self {
            map,
            by_reference,
            by_number,
        }
    }

    fn named_by(&self, reference: &str) -> Vec<&str> {
        let reference = reference.trim().to_lowercase();
        let ends = reference.char_indices().map(|(at, c)| at + c.len_utf8());
        for (name, rest) in ends.rev().map(|end| reference.split_at(end)) {
            if !ends_there(name, rest) {
                continue;
            }
            if let Some(item) = self.map.item(name) {
                return vec![&item.id];
            }
            if let Some(Some(item)) = self.by_reference.get(name) {
                return vec![item];
            }
        }
        let number = number_in_ref(&reference);
        let items = number.and_then(|number| self.by_number.get(&number));
        items.cloned().unwrap_or_default()
    }
}

fn note(tried: &mut Tried, item: &str, first: First) {
    let was = tried.entry(item.to_owned()).or_insert(first);
    *was = first.min(*was);
}

pub(super) fn tried(book: &Book) -> Tried {
    let map = &*book.course.map;
    let names = Names::of(map);
    let mut tried = Tried::new();
    for (answer, part) in book.marks() {
        if answer.guess || part.mark == super::turn::Mark::Blank {
            continue;
        }
        let first = (answer.at, answer.day);
        note(&mut tried, &part.home, first);
        let task = book.task(answer.task).map(|task| &task.reference);
        for reference in answer.reference.iter().chain(task) {
            for item in names.named_by(reference) {
                note(&mut tried, item, first);
            }
        }
    }
    let whole = |item: &str| map.asks_what_it_uses(item);
    let direct = tried.iter().filter(|(item, _)| whole(item));
    let mut through: Vec<(String, First)> = direct.map(|(item, at)| (item.clone(), *at)).collect();
    let mut seen: BTreeSet<(String, First)> = BTreeSet::new();
    while let Some((item, first)) = through.pop() {
        for used in map.uses(&item) {
            note(&mut tried, used, first);
            if whole(used) && seen.insert((used.to_owned(), first)) {
                through.push((used.to_owned(), first));
            }
        }
    }
    tried
}

fn course_places(map: &Map, course: &[String]) -> BTreeMap<String, usize> {
    let mut files: BTreeMap<&str, usize> = BTreeMap::new();
    let mut keyed: Vec<((usize, u32, usize), &String)> = Vec::with_capacity(course.len());
    for (at, item) in course.iter().enumerate() {
        let on = std::iter::once(&**item).chain(map.above(item));
        let on: Vec<&Item> = on.filter_map(|id| map.item(id)).collect();
        let file = on.iter().find_map(|item| map.file_of(item));
        let file = file.map(|file| &*file.path);
        let start = on.iter().find_map(|item| item.anchor_start);
        let next = files.len();
        let file = file.map_or(usize::MAX, |file| *files.entry(file).or_insert(next));
        keyed.push(((file, start.unwrap_or(u32::MAX), at), item));
    }
    keyed.sort();
    let places = keyed.into_iter().enumerate();
    places.map(|(at, (_, item))| (item.clone(), at)).collect()
}

pub(crate) struct Askable {
    items: Vec<String>,
    places: BTreeMap<String, usize>,
}

impl Askable {
    pub(crate) fn has(&self, item: &str) -> bool {
        self.items.iter().any(|one| one == item)
    }
}

pub(crate) fn askable(map: &Map, target: &RecordTarget, cut: &BTreeSet<&str>) -> Askable {
    let scope: Vec<String> = target
        .in_order
        .iter()
        .filter(|item| !target.cut.contains(*item) && !cut.contains(&***item))
        .cloned()
        .collect();
    let places = course_places(map, &scope);
    let mut split: BTreeSet<&str> = BTreeSet::new();
    let mut with_problems: BTreeSet<&str> = BTreeSet::new();
    for item in &scope {
        let parent = map.item(item).and_then(|item| item.parent.as_deref());
        let same = parent.is_some_and(|over| {
            map.is_problem(item) && map.is_problem(over)
                || map.is(item, ItemKind::Form) && (map.is_idea(over) || map.is_form(over))
                || map.is_idea(item) && map.is_idea(over)
        });
        split.extend(parent.filter(|_| same));
        if map.is_problem(item) {
            with_problems.extend(map.uses(item));
            with_problems.extend(parent);
        }
    }
    let ideas = scope.iter().filter_map(|item| map.idea_of(item));
    let with_forms: BTreeSet<&str> = ideas.collect();
    let stood_for = |item: &str| {
        let mut ideas = map.uses(item).filter(|used| map.is_idea(used)).peekable();
        map.uses(item).any(|used| map.is_form(used))
            || (ideas.peek().is_some() && ideas.all(|idea| with_forms.contains(idea)))
    };
    let mut items: Vec<String> = scope
        .iter()
        .filter(|item| !split.contains(item.as_str()))
        .filter(|item| {
            map.is_form(item)
                || map.is_idea(item) && !with_problems.contains(item.as_str())
                || map.is_problem(item) && !stood_for(item)
        })
        .cloned()
        .collect();
    items.sort_by_key(|item| places[item]);
    Askable { items, places }
}

pub(super) fn list(
    map: &Map,
    target: &RecordTarget,
    askable: &Askable,
    tried: &Tried,
) -> Vec<Untried> {
    let blocks = &target.ahead;
    let mut set: BTreeMap<&str, (usize, usize, Option<&str>)> = BTreeMap::new();
    let mut near: BTreeMap<&str, usize> = BTreeMap::new();
    for (rank, block) in blocks.iter().enumerate() {
        for (at, task) in block.tasks.iter().enumerate() {
            set.entry(task).or_insert((rank, at, None));
            near.entry(task).or_insert(rank);
            let mut asks = vec![&**task];
            let mut seen = BTreeSet::new();
            while let Some(item) = asks.pop() {
                for used in map.uses(item) {
                    set.entry(used).or_insert((rank, at, Some(task)));
                    near.entry(used).or_insert(rank);
                    if map.is_form(used) && seen.insert(used) {
                        asks.push(used);
                    }
                }
            }
        }
        for section in block.sections.iter() {
            set.entry(section)
                .or_insert((rank, block.tasks.len(), None));
            for item in map.under(section) {
                near.entry(item).or_insert(rank);
            }
        }
    }
    let near_by_use = |item: &str| {
        let uses = map.uses(item);
        near.get(item)
            .or_else(|| near.get(map.idea_of(item)?))
            .or_else(|| uses.filter_map(|used| near.get(used)).max())
            .copied()
    };
    let new = |item: &str, by: Option<&str>, rank: Option<usize>, place| Untried {
        item: item.to_owned(),
        kind: map.kind(item),
        idea: map.idea_of(item).map(str::to_owned),
        by: by.map(str::to_owned),
        block: rank.map(|rank| (blocks[rank].n, blocks[rank].title.clone())),
        place,
    };
    let mut found: Vec<((usize, usize, usize), Untried)> = Vec::new();
    for item in &askable.items {
        if tried.contains_key(item) {
            continue;
        }
        let place = askable.places[item];
        let planned = set.get(&**item);
        let key = match planned {
            Some((rank, at, _)) => (*rank, *at),
            None => (near_by_use(item).unwrap_or(AFTER_THE_PLAN), usize::MAX),
        };
        let by = planned.and_then(|(_, _, by)| *by);
        let rank = planned.map(|(rank, ..)| *rank);
        let one = new(item, by, rank, place);
        found.push(((key.0, key.1, place), one));
    }
    for (rank, block) in blocks.iter().enumerate() {
        for (at, task) in block.tasks.iter().enumerate() {
            let mut others = found.iter();
            if !(map.is(task, ItemKind::Task) || map.is_problem(task))
                || others.any(|(_, other)| other.item == *task || other.by.as_ref() == Some(task))
                || tried.contains_key(task)
                || target.cut.contains(task)
            {
                continue;
            }
            let place = askable.places.get(task).copied();
            let place = place.unwrap_or(usize::MAX - blocks.len() + rank);
            found.push(((rank, at, 0), new(task, None, Some(rank), place)));
        }
    }
    found.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.item.cmp(&b.1.item)));
    found.into_iter().map(|(_, untried)| untried).collect()
}

pub(super) fn first_tried_on(askable: &Askable, tried: &Tried, day: NaiveDate) -> Vec<String> {
    let first = |item| Some((tried.get(item).filter(|first| first.1 == day)?.0, item));
    let mut found: Vec<(i64, &String)> = askable.items.iter().filter_map(first).collect();
    found.sort();
    found.into_iter().map(|(_, item)| item.clone()).collect()
}

pub(crate) fn full_title(map: &Map, item: &str) -> String {
    match map.idea_of(item) {
        Some(idea) => format!("{}: {}", map.title(idea), map.title(item)),
        None => map.title(item),
    }
}

fn section_of<'a>(map: &'a Map, item: &'a str) -> Option<&'a str> {
    let mut above = map.above(item).into_iter();
    if let Some(section) = above.find(|id| map.is(id, ItemKind::Section)) {
        return Some(section);
    }
    let own = map.item(item)?;
    let start = own.anchor_start?;
    let around = map.in_file(own.file.as_ref()?).filter_map(|item| {
        let from = item.anchor_start?;
        let to = item.anchor_end.unwrap_or(from);
        let holds = item.kind == ItemKind::Section && map.children(&item.id).next().is_some();
        (holds && (from..=to).contains(&start)).then_some((to - from, &*item.id))
    });
    around.min().map(|(_, id)| id)
}

pub(crate) fn to_json(map: &Map, target: &RecordTarget, found: &[Untried]) -> Value {
    let mut in_course_order: Vec<&Untried> = found.iter().collect();
    in_course_order.sort_by_key(|untried| untried.place);
    let row = |untried: &Untried| {
        let first_used = || {
            let mut uses = map.uses(&untried.item);
            uses.find_map(|used| section_of(map, used))
        };
        let section = section_of(map, &untried.item).or_else(|| {
            (untried.kind == Some(ItemKind::Task))
                .then(first_used)
                .flatten()
        });
        let idea = untried.idea.as_ref();
        let place = |id: &String| {
            let item = map.item(id);
            let file = item.and_then(|item| map.file_of(item));
            (file, item.and_then(|item| item.anchor_start))
        };
        let (own, start) = place(&untried.item);
        let (above, above_start) = idea.map_or((None, None), place);
        let same = own.is_none_or(|own| above.is_some_and(|above| above.code == own.code));
        let start = start.or(above_start.filter(|_| same));
        let file = own.or(above);
        json!({
            "item": untried.item,
            "title": map.title(&untried.item),
            "idea": idea.map(|idea| map.title(idea)),
            "section": section.map(|id| json!({"id": id, "title": map.title(id)})),
            "file": file.map(|file| &file.path),
            "page": start.filter(|_| file.is_some_and(File::pdf)),
            "coming_up": untried.block.as_ref().map(|(n, title)| json!({"n": n, "title": title})),
        })
    };
    json!({
        "count": found.len(),
        "planned": !target.ahead.is_empty(),
        "items": in_course_order.into_iter().map(row).collect::<Vec<_>>(),
    })
}
