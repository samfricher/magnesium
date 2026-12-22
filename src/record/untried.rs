use std::collections::{BTreeMap, BTreeSet};

use rusqlite::Connection;
use serde_json::{Value, json};

use super::state::Moves;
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

#[derive(Clone, Debug)]
pub(crate) struct First {
    pub(crate) at: i64,
    pub(crate) day: String,
}

pub(crate) type Tried = BTreeMap<String, First>;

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

fn is_problem(kind: &str) -> bool {
    matches!(kind, "exercise" | "example" | "question")
}

fn is_idea(kind: &str) -> bool {
    matches!(kind, "idea" | "foundation")
}

fn is_form(kind: &str) -> bool {
    matches!(kind, "form" | "bridge")
}

pub(crate) fn asks_what_it_uses(kind: &str) -> bool {
    is_problem(kind) || matches!(kind, "task" | "bridge")
}

pub(crate) fn idea_of(view: &RecordView, form: &str) -> Option<String> {
    if kind(view, form) != "form" {
        return None;
    }
    let mut seen = BTreeSet::new();
    let mut on = view.places.get(form)?.parent.as_ref();
    while let Some(id) = on
        && seen.insert(id)
    {
        if !is_form(kind(view, id)) {
            return Some(id.clone());
        }
        on = view.places.get(id).and_then(|place| place.parent.as_ref());
    }
    None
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
    by_reference: BTreeMap<String, Option<&'a str>>,
    by_number: BTreeMap<Number, Vec<&'a str>>,
}

impl<'a> Names<'a> {
    fn of(view: &'a RecordView) -> Self {
        let mut by_reference: BTreeMap<String, Option<&str>> = BTreeMap::new();
        let mut by_number: BTreeMap<Number, Vec<&str>> = BTreeMap::new();
        for (item, place) in &view.places {
            if let Some(reference) = place.reference.as_deref().filter(|r| !r.trim().is_empty()) {
                by_reference
                    .entry(reference.trim().to_lowercase())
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
            by_reference,
            by_number,
        }
    }

    fn named_by(&self, view: &RecordView, reference: &str) -> Vec<String> {
        let reference = reference.trim().to_lowercase();
        let ends = reference
            .char_indices()
            .map(|(at, c)| at + c.len_utf8())
            .rev();
        for end in ends {
            let (name, rest) = reference.split_at(end);
            if !ends_there(name, rest) {
                continue;
            }
            if view.places.contains_key(name) {
                return vec![name.to_owned()];
            }
            if let Some(Some(item)) = self.by_reference.get(name) {
                return vec![(*item).to_owned()];
            }
        }
        number_in_ref(&reference)
            .and_then(|number| self.by_number.get(&number))
            .into_iter()
            .flatten()
            .map(|item| (*item).to_owned())
            .collect()
    }
}

fn note(tried: &mut Tried, item: String, first: &First) {
    tried
        .entry(item)
        .and_modify(|was| {
            if first.at < was.at {
                *was = first.clone();
            }
        })
        .or_insert_with(|| first.clone());
}

pub(crate) fn tried(conn: Option<&Connection>, view: &RecordView, now_ms: i64) -> Tried {
    let before = First {
        at: 0,
        day: String::new(),
    };
    let earlier = view.tried_before.iter();
    let known = earlier.map(|item| (item.clone(), before.clone())).collect();
    tried_since(conn, view, i64::MIN, now_ms, known)
}

pub(crate) fn tried_since(
    conn: Option<&Connection>,
    view: &RecordView,
    since_ms: i64,
    now_ms: i64,
    mut tried: Tried,
) -> Tried {
    let names = Names::of(view);
    let rows = conn
        .and_then(|conn| {
            let moves = Moves::load(conn);
            conn.prepare(
                "SELECT i.item, a.ref, k.ref, a.at_ms, a.day
                   FROM marks i JOIN answers a ON a.answer_no = i.answer_no
                   LEFT JOIN tasks k ON k.task_no = a.task_no
                  WHERE a.at_ms >= ?1 AND a.at_ms <= ?2 AND i.mark <> 'blank' AND coalesce(a.guess, 0) = 0",
            )
            .and_then(|mut statement| {
                statement
                    .query_map([since_ms, now_ms], |r| {
                        Ok((
                            moves.home(&r.get::<_, String>(0)?),
                            r.get::<_, Option<String>>(1)?,
                            r.get::<_, Option<String>>(2)?,
                            First {
                                at: r.get(3)?,
                                day: r.get::<_, Option<String>>(4)?.unwrap_or_default(),
                            },
                        ))
                    })?
                    .collect::<Result<Vec<_>, _>>()
            })
            .ok()
        })
        .unwrap_or_default();
    let mut refs: Tried = Tried::new();
    for (item, own, task, first) in rows {
        note(&mut tried, item, &first);
        for reference in [own, task].into_iter().flatten() {
            note(&mut refs, reference, &first);
        }
    }
    for (reference, first) in &refs {
        for item in names.named_by(view, reference) {
            note(&mut tried, item, first);
        }
    }
    let mut through: Vec<(String, First)> = tried
        .iter()
        .filter(|(item, _)| asks_what_it_uses(kind(view, item)))
        .map(|(item, first)| (item.clone(), first.clone()))
        .collect();
    let mut seen: BTreeSet<(String, i64)> = BTreeSet::new();
    while let Some((item, first)) = through.pop() {
        if !seen.insert((item.clone(), first.at)) {
            continue;
        }
        for used in view.uses.get(&item).into_iter().flatten() {
            note(&mut tried, used.clone(), &first);
            if asks_what_it_uses(kind(view, used)) {
                through.push((used.clone(), first.clone()));
            }
        }
    }
    tried
}

fn course_places(view: &RecordView, course: &[String]) -> BTreeMap<String, usize> {
    let mut files: BTreeMap<&str, usize> = BTreeMap::new();
    let mut keyed: Vec<((usize, u32, usize), &String)> = Vec::with_capacity(course.len());
    for (at, item) in course.iter().enumerate() {
        let (mut file, mut start) = (None, None);
        let mut seen = BTreeSet::new();
        let mut on = Some(item);
        while let Some(id) = on
            && seen.insert(id)
        {
            let Some(place) = view.places.get(id) else {
                break;
            };
            file = file.or(place.file.as_deref());
            start = start.or(place.start);
            if file.is_some() && start.is_some() {
                break;
            }
            on = place.parent.as_ref();
        }
        let next = files.len();
        let file = file.map_or(usize::MAX, |file| *files.entry(file).or_insert(next));
        keyed.push(((file, start.unwrap_or(u32::MAX), at), item));
    }
    keyed.sort();
    keyed
        .into_iter()
        .enumerate()
        .map(|(at, (_, item))| (item.clone(), at))
        .collect()
}

pub(crate) struct Askable {
    items: Vec<String>,
    places: BTreeMap<String, usize>,
}

impl Askable {
    pub(crate) fn has(&self, item: &str) -> bool {
        self.places.contains_key(item) && self.items.iter().any(|one| one == item)
    }

    pub(crate) fn items(&self) -> &[String] {
        &self.items
    }
}

pub(crate) fn askable(view: &RecordView, target: &RecordTarget, cut: &BTreeSet<String>) -> Askable {
    leaves(view, &target.slug, &|item| {
        !target.cut.contains(item) && !cut.contains(item)
    })
}

pub(crate) fn leaves(view: &RecordView, slug: &str, keep: &dyn Fn(&str) -> bool) -> Askable {
    let scope: Vec<String> = view
        .course
        .get(slug)
        .into_iter()
        .flatten()
        .filter(|item| keep(item))
        .cloned()
        .collect();
    let places = course_places(view, &scope);
    let uses = |item: &str| view.uses.get(item).into_iter().flatten();
    let mut split: BTreeSet<&str> = BTreeSet::new();
    let mut with_problems: BTreeSet<&str> = BTreeSet::new();
    for item in &scope {
        let own = kind(view, item);
        let parent = view.places.get(item).and_then(|p| p.parent.as_deref());
        let above = parent.map_or("", |parent| kind(view, parent));
        let same = is_problem(own) && is_problem(above)
            || own == "form" && (is_idea(above) || is_form(above))
            || is_idea(own) && is_idea(above);
        split.extend(parent.filter(|_| same));
        if is_problem(own) {
            with_problems.extend(uses(item).map(String::as_str));
            with_problems.extend(parent);
        }
    }
    let with_forms: BTreeSet<String> = scope
        .iter()
        .filter_map(|item| idea_of(view, item))
        .collect();
    let stood_for = |item: &str| {
        let mut ideas = uses(item)
            .filter(|used| is_idea(kind(view, used)))
            .peekable();
        uses(item).any(|used| is_form(kind(view, used)))
            || (ideas.peek().is_some() && ideas.all(|idea| with_forms.contains(idea)))
    };
    let mut items: Vec<String> = scope
        .iter()
        .filter(|item| !split.contains(item.as_str()))
        .filter(|item| match kind(view, item) {
            "form" | "bridge" => true,
            own if is_idea(own) => !with_problems.contains(item.as_str()),
            own => is_problem(own) && !stood_for(item),
        })
        .cloned()
        .collect();
    items.sort_by_key(|item| places[item]);
    Askable { items, places }
}

pub(crate) fn list(
    view: &RecordView,
    target: &RecordTarget,
    askable: &Askable,
    tried: &Tried,
) -> Vec<Untried> {
    let blocks = view
        .ahead
        .get(&target.slug)
        .map(Vec::as_slice)
        .unwrap_or_default();
    let mut children: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (item, place) in &view.places {
        if let Some(parent) = &place.parent {
            children.entry(parent).or_default().push(item);
        }
    }
    let mut set: BTreeMap<String, (usize, usize, Option<&str>)> = BTreeMap::new();
    let mut near: BTreeMap<&str, usize> = BTreeMap::new();
    for (rank, block) in blocks.iter().enumerate() {
        for (at, task) in block.tasks.iter().enumerate() {
            set.entry(task.clone()).or_insert((rank, at, None));
            near.entry(task).or_insert(rank);
            let mut asks = vec![task];
            let mut seen = BTreeSet::new();
            while let Some(item) = asks.pop() {
                for used in view.uses.get(item).into_iter().flatten() {
                    set.entry(used.clone()).or_insert((rank, at, Some(task)));
                    near.entry(used).or_insert(rank);
                    if is_form(kind(view, used)) && seen.insert(used) {
                        asks.push(used);
                    }
                }
            }
        }
        for section in &block.sections {
            set.entry(section.clone())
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
        let idea = idea_of(view, item);
        near.get(item)
            .or_else(|| near.get(idea.as_deref()?))
            .copied()
            .or_else(|| {
                view.uses
                    .get(item)
                    .into_iter()
                    .flatten()
                    .filter_map(|used| near.get(used.as_str()).copied())
                    .max()
            })
    };
    let mut found: Vec<((usize, usize, usize), Untried)> = Vec::new();
    for item in askable
        .items
        .iter()
        .filter(|item| !tried.contains_key(*item))
    {
        let place = askable.places[item];
        let (key, by, block) = match set.get(item) {
            Some((rank, at, by)) => ((*rank, *at, place), *by, Some(&blocks[*rank])),
            None => (
                (
                    near_by_use(item).unwrap_or(AFTER_THE_PLAN),
                    usize::MAX,
                    place,
                ),
                None,
                None,
            ),
        };
        found.push((
            key,
            Untried {
                item: item.clone(),
                kind: kind(view, item).to_owned(),
                idea: idea_of(view, item),
                by: by.map(str::to_owned),
                block: block.map(|block| (block.n, block.title.clone())),
                place,
            },
        ));
    }
    for (rank, block) in blocks.iter().enumerate() {
        for (at, task) in block.tasks.iter().enumerate() {
            let can_be_set = kind(view, task) == "task" || is_problem(kind(view, task));
            let there = found
                .iter()
                .any(|(_, other)| other.item == *task || other.by.as_ref() == Some(task));
            if !can_be_set || there || tried.contains_key(task) || target.cut.contains(task) {
                continue;
            }
            found.push((
                (rank, at, 0),
                Untried {
                    item: task.clone(),
                    kind: kind(view, task).to_owned(),
                    idea: None,
                    by: None,
                    block: Some((block.n, block.title.clone())),
                    place: askable
                        .places
                        .get(task)
                        .copied()
                        .unwrap_or(usize::MAX - blocks.len() + rank),
                },
            ));
        }
    }
    found.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.item.cmp(&b.1.item)));
    found.into_iter().map(|(_, untried)| untried).collect()
}

pub(crate) fn first_tried_on(askable: &Askable, tried: &Tried, day: &str) -> Vec<String> {
    let mut found: Vec<(i64, &String)> = askable
        .items
        .iter()
        .filter_map(|item| {
            let first = tried.get(item)?;
            (first.day == day).then_some((first.at, item))
        })
        .collect();
    found.sort();
    found.into_iter().map(|(_, item)| item.clone()).collect()
}

pub(crate) fn title(view: &RecordView, item: &str) -> String {
    view.places
        .get(item)
        .map(|place| place.title.clone())
        .or_else(|| view.items.get(item).cloned())
        .unwrap_or_else(|| item.to_owned())
}

pub(crate) fn full_title(view: &RecordView, item: &str) -> String {
    match idea_of(view, item) {
        Some(idea) => format!("{}: {}", title(view, &idea), title(view, item)),
        None => title(view, item),
    }
}

fn section_of(view: &RecordView, item: &str) -> Option<String> {
    let is_section = |id: &str| kind(view, id) == "section";
    let mut seen = BTreeSet::new();
    let mut on = view.places.get(item)?.parent.clone();
    while let Some(id) = on
        && seen.insert(id.clone())
    {
        if is_section(&id) {
            return Some(id);
        }
        on = view.places.get(&id).and_then(|place| place.parent.clone());
    }
    let own = view.places.get(item)?;
    let (file, start) = (own.file.as_ref()?, own.start?);
    let parents: BTreeSet<&String> = view
        .places
        .values()
        .filter_map(|place| place.parent.as_ref())
        .collect();
    view.places
        .iter()
        .filter(|(id, place)| {
            place.file.as_ref() == Some(file) && parents.contains(id) && is_section(id)
        })
        .filter_map(|(id, place)| {
            let (from, to) = (place.start?, place.end.or(place.start)?);
            (from <= start && start <= to).then_some((to - from, id))
        })
        .min()
        .map(|(_, id)| id.clone())
}

pub(crate) fn to_json(view: &RecordView, target: &RecordTarget, found: &[Untried]) -> Value {
    let mut in_course_order: Vec<&Untried> = found.iter().collect();
    in_course_order.sort_by_key(|untried| untried.place);
    let rows = in_course_order
        .into_iter()
        .map(|untried| {
            let first_used = || {
                view.uses
                    .get(&untried.item)
                    .into_iter()
                    .flatten()
                    .find_map(|used| section_of(view, used))
            };
            let section = section_of(view, &untried.item)
                .or_else(|| (untried.kind == "task").then(first_used).flatten());
            let mut place = view.places.get(&untried.item).cloned().unwrap_or_default();
            let above = untried
                .idea
                .as_ref()
                .and_then(|idea| view.places.get(idea))
                .cloned()
                .unwrap_or_default();
            if place.file.is_none() || place.file == above.file {
                place.start = place.start.or(above.start);
            }
            place.file = place.file.or(above.file);
            let page = place.start.filter(|_| {
                place
                    .file
                    .as_deref()
                    .is_some_and(|file| file.to_lowercase().ends_with(".pdf"))
            });
            json!({
                "item": untried.item,
                "title": title(view, &untried.item),
                "kind": untried.kind,
                "idea": untried.idea.as_ref().map(|idea| title(view, idea)),
                "section": section.map(|id| json!({"id": id, "title": title(view, &id)})),
                "file": place.file,
                "page": page,
                "coming_up": untried.block.as_ref().map(|(n, title)| json!({"n": n, "title": title})),
            })
        })
        .collect::<Vec<_>>();
    json!({
        "count": rows.len(),
        "planned": view.ahead.get(&target.slug).is_some_and(|blocks| !blocks.is_empty()),
        "items": rows,
    })
}
