use std::collections::{BTreeMap, BTreeSet};

use chrono::NaiveDate;
use serde_json::{Value, json};

use super::book::Book;
use crate::course_map::{RecordTarget, RecordView};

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
    pub(crate) kind: String,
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

fn digits(text: &str) -> Option<(&str, &str)> {
    let starts_with_digit = |text: &str| text.starts_with(|c: char| c.is_ascii_digit());
    let end = text
        .char_indices()
        .find(|(at, c)| match c {
            '.' => !starts_with_digit(&text[at + 1..]),
            _ => !c.is_ascii_digit(),
        })
        .map_or(text.len(), |(at, _)| at);
    starts_with_digit(text).then(|| (&text[..end], &text[end..]))
}

fn number_in_title(title: &str) -> Option<Number> {
    let lower = title.trim().to_lowercase();
    let (word, rest) = lower.split_once(char::is_whitespace)?;
    let class = match word {
        "exercise" | "problem" | "question" => "exercise",
        "example" => "example",
        _ => return None,
    };
    let (number, _) = digits(rest.trim_start())?;
    number.contains('.').then(|| (class, number.to_owned()))
}

fn number_in_ref(reference: &str) -> Option<Number> {
    let at = reference.find(|c: char| c.is_ascii_digit())?;
    let word = reference[..at].trim_end_matches(['.', '-', '_', ' ']);
    let class = REF_WORDS.iter().find(|(said, _)| *said == word)?.1;
    let (number, _) = digits(&reference[at..])?;
    number.contains('.').then(|| (class, number.to_owned()))
}

fn kind<'a>(view: &'a RecordView, item: &str) -> &'a str {
    view.item_kinds.get(item).map_or("", String::as_str)
}

pub(crate) fn is_problem(kind: &str) -> bool {
    matches!(kind, "exercise" | "example" | "question")
}

pub(super) fn is_idea(kind: &str) -> bool {
    matches!(kind, "idea" | "foundation")
}

fn is_form(kind: &str) -> bool {
    matches!(kind, "form" | "bridge")
}

pub(crate) fn asks_what_it_uses(kind: &str) -> bool {
    is_problem(kind) || matches!(kind, "task" | "bridge")
}

fn above<'a>(view: &'a RecordView, item: &'a str) -> impl Iterator<Item = &'a str> {
    let mut seen = BTreeSet::new();
    let parent = |id: &&str| view.places.get(*id)?.parent.as_deref();
    std::iter::successors(parent(&item), parent).take_while(move |id| seen.insert(*id))
}

pub(crate) fn idea_of(view: &RecordView, form: &str) -> Option<String> {
    if kind(view, form) != "form" {
        return None;
    }
    let mut above = above(view, form);
    above.find(|id| !is_form(kind(view, id))).map(str::to_owned)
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
    view: &'a RecordView,
    by_reference: BTreeMap<String, Option<&'a str>>,
    by_number: BTreeMap<Number, Vec<&'a str>>,
}

impl<'a> Names<'a> {
    fn of(view: &'a RecordView) -> Self {
        let mut by_reference: BTreeMap<String, Option<&str>> = BTreeMap::new();
        let mut by_number: BTreeMap<Number, Vec<&str>> = BTreeMap::new();
        for (item, place) in &view.places {
            let reference = place.reference.as_deref().unwrap_or("").trim();
            if !reference.is_empty() {
                by_reference
                    .entry(reference.to_lowercase())
                    .and_modify(|only| *only = None)
                    .or_insert(Some(item));
            }
            if is_problem(kind(view, item))
                && let Some(number) = number_in_title(&place.title)
            {
                by_number.entry(number).or_default().push(item);
            }
        }
        Self {
            view,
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
            if let Some((item, _)) = self.view.places.get_key_value(name) {
                return vec![item];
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
    let view = book.view;
    let names = Names::of(view);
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
    let whole = |item: &str| asks_what_it_uses(kind(view, item));
    let direct = tried.iter().filter(|(item, _)| whole(item));
    let mut through: Vec<(String, First)> = direct.map(|(item, at)| (item.clone(), *at)).collect();
    let mut seen: BTreeSet<(String, First)> = BTreeSet::new();
    while let Some((item, first)) = through.pop() {
        for used in view.uses(&item) {
            note(&mut tried, used, first);
            if whole(used) && seen.insert((used.clone(), first)) {
                through.push((used.clone(), first));
            }
        }
    }
    tried
}

fn course_places(view: &RecordView, course: &[String]) -> BTreeMap<String, usize> {
    let mut files: BTreeMap<&str, usize> = BTreeMap::new();
    let mut keyed: Vec<((usize, u32, usize), &String)> = Vec::with_capacity(course.len());
    for (at, item) in course.iter().enumerate() {
        let on = || std::iter::once(&**item).chain(above(view, item));
        let places = || on().map_while(|id| view.places.get(id));
        let file = places().find_map(|place| place.file.as_deref());
        let start = places().find_map(|place| place.start);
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

pub(crate) fn askable(view: &RecordView, target: &RecordTarget, cut: &BTreeSet<&str>) -> Askable {
    let course = view.course.get(&target.slug).into_iter().flatten();
    let scope: Vec<String> = course
        .filter(|item| !target.cut.contains(*item) && !cut.contains(&***item))
        .cloned()
        .collect();
    let places = course_places(view, &scope);
    let mut split: BTreeSet<&str> = BTreeSet::new();
    let mut with_problems: BTreeSet<&str> = BTreeSet::new();
    for item in &scope {
        let own = kind(view, item);
        let parent = above(view, item).next();
        let over = parent.map_or("", |parent| kind(view, parent));
        let same = is_problem(own) && is_problem(over)
            || own == "form" && (is_idea(over) || is_form(over))
            || is_idea(own) && is_idea(over);
        split.extend(parent.filter(|_| same));
        if is_problem(own) {
            with_problems.extend(view.uses(item).iter().map(String::as_str));
            with_problems.extend(parent);
        }
    }
    let with_forms: BTreeSet<String> = scope
        .iter()
        .filter_map(|item| idea_of(view, item))
        .collect();
    let stood_for = |item: &str| {
        let uses = view.uses(item).iter();
        let mut ideas = uses.filter(|used| is_idea(kind(view, used))).peekable();
        view.uses(item).iter().any(|used| is_form(kind(view, used)))
            || (ideas.peek().is_some() && ideas.all(|idea| with_forms.contains(idea)))
    };
    let mut items: Vec<String> = scope
        .iter()
        .filter(|item| !split.contains(item.as_str()))
        .filter(|item| match kind(view, item) {
            own if is_form(own) => true,
            own if is_idea(own) => !with_problems.contains(item.as_str()),
            own => is_problem(own) && !stood_for(item),
        })
        .cloned()
        .collect();
    items.sort_by_key(|item| places[item]);
    Askable { items, places }
}

pub(super) fn list(
    view: &RecordView,
    target: &RecordTarget,
    askable: &Askable,
    tried: &Tried,
) -> Vec<Untried> {
    let blocks = view.ahead.get(&target.slug).map_or(&[][..], Vec::as_slice);
    let mut children: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (item, place) in &view.places {
        if let Some(parent) = &place.parent {
            children.entry(parent).or_default().push(item);
        }
    }
    let mut set: BTreeMap<&str, (usize, usize, Option<&str>)> = BTreeMap::new();
    let mut near: BTreeMap<&str, usize> = BTreeMap::new();
    for (rank, block) in blocks.iter().enumerate() {
        for (at, task) in block.tasks.iter().enumerate() {
            set.entry(task).or_insert((rank, at, None));
            near.entry(task).or_insert(rank);
            let mut asks = vec![task];
            let mut seen = BTreeSet::new();
            while let Some(item) = asks.pop() {
                for used in view.uses(item) {
                    set.entry(used).or_insert((rank, at, Some(task)));
                    near.entry(used).or_insert(rank);
                    if is_form(kind(view, used)) && seen.insert(used) {
                        asks.push(used);
                    }
                }
            }
        }
        for section in block.sections.iter() {
            set.entry(section)
                .or_insert((rank, block.tasks.len(), None));
            let mut under = vec![section.as_str()];
            let mut seen = BTreeSet::new();
            while let Some(item) = under.pop() {
                if seen.insert(item) {
                    near.entry(item).or_insert(rank);
                    under.extend(children.get(item).into_iter().flatten());
                }
            }
        }
    }
    let near_by_use = |item: &str| {
        let uses = view.uses(item).iter();
        near.get(item)
            .or_else(|| near.get(&*idea_of(view, item)?))
            .or_else(|| uses.filter_map(|used| near.get(&**used)).max())
            .copied()
    };
    let new = |item: &str, idea, by: Option<&str>, rank: Option<usize>, place| Untried {
        item: item.to_owned(),
        kind: kind(view, item).to_owned(),
        idea,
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
        let one = new(item, idea_of(view, item), by, rank, place);
        found.push(((key.0, key.1, place), one));
    }
    for (rank, block) in blocks.iter().enumerate() {
        for (at, task) in block.tasks.iter().enumerate() {
            let own = kind(view, task);
            let mut others = found.iter();
            if !(own == "task" || is_problem(own))
                || others.any(|(_, other)| other.item == *task || other.by.as_ref() == Some(task))
                || tried.contains_key(task)
                || target.cut.contains(task)
            {
                continue;
            }
            let place = askable.places.get(task).copied();
            let place = place.unwrap_or(usize::MAX - blocks.len() + rank);
            found.push(((rank, at, 0), new(task, None, None, Some(rank), place)));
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

pub(crate) fn title(view: &RecordView, item: &str) -> String {
    let place = view.places.get(item).map(|place| &place.title);
    let title = place.or_else(|| view.items.get(item));
    title.map_or(item, String::as_str).to_owned()
}

pub(crate) fn full_title(view: &RecordView, item: &str) -> String {
    match idea_of(view, item) {
        Some(idea) => format!("{}: {}", title(view, &idea), title(view, item)),
        None => title(view, item),
    }
}

fn section_of<'a>(view: &'a RecordView, item: &'a str) -> Option<&'a str> {
    let is_section = |id: &str| kind(view, id) == "section";
    if let Some(section) = above(view, item).find(|id| is_section(id)) {
        return Some(section);
    }
    let own = view.places.get(item)?;
    let (file, start) = (own.file.as_ref()?, own.start?);
    let places = view.places.values();
    let parents: BTreeSet<&String> = places.filter_map(|place| place.parent.as_ref()).collect();
    let mut around: Vec<(u32, &str)> = Vec::new();
    for (id, place) in &view.places {
        let Some((from, to)) = place.start.zip(place.end.or(place.start)) else {
            continue;
        };
        let here = place.file.as_ref() == Some(file) && (from..=to).contains(&start);
        if here && parents.contains(id) && is_section(id) {
            around.push((to - from, id));
        }
    }
    around.into_iter().min().map(|(_, id)| id)
}

pub(crate) fn to_json(view: &RecordView, target: &RecordTarget, found: &[Untried]) -> Value {
    let mut in_course_order: Vec<&Untried> = found.iter().collect();
    in_course_order.sort_by_key(|untried| untried.place);
    let row = |untried: &Untried| {
        let mut uses = view.uses(&untried.item).iter();
        let first_used = || uses.find_map(|used| section_of(view, used));
        let section = section_of(view, &untried.item)
            .or_else(|| (untried.kind == "task").then(first_used).flatten());
        let mut place = view.places.get(&untried.item).cloned().unwrap_or_default();
        let idea = untried.idea.as_ref();
        let above = idea
            .and_then(|idea| view.places.get(idea))
            .cloned()
            .unwrap_or_default();
        if place.file.is_none() || place.file == above.file {
            place.start = place.start.or(above.start);
        }
        place.file = place.file.or(above.file);
        let pdf = place
            .file
            .as_ref()
            .is_some_and(|file| file.to_lowercase().ends_with(".pdf"));
        json!({
            "item": untried.item,
            "title": title(view, &untried.item),
            "kind": untried.kind,
            "idea": idea.map(|idea| title(view, idea)),
            "section": section.map(|id| json!({"id": id, "title": title(view, id)})),
            "file": place.file,
            "page": place.start.filter(|_| pdf),
            "coming_up": untried.block.as_ref().map(|(n, title)| json!({"n": n, "title": title})),
        })
    };
    json!({
        "count": found.len(),
        "planned": view.ahead.get(&target.slug).is_some_and(|blocks| !blocks.is_empty()),
        "items": in_course_order.into_iter().map(row).collect::<Vec<_>>(),
    })
}
