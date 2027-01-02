use std::collections::{BTreeMap, BTreeSet};

use chrono::NaiveDate;
use serde_json::{Value, json};

use super::book::Book;
use crate::course_map::{Block, File, ItemKind, Map, RecordTarget};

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

#[derive(PartialEq)]
struct Number<'a> {
    example: bool,
    number: &'a str,
}

fn numbered(text: &str) -> Option<(Number<'_>, Option<char>)> {
    let (word, rest) = text.split_at(text.find(|c: char| c.is_ascii_digit())?);
    let example = match word.trim_end_matches(['.', '-', '_', ' ']) {
        "eg" | "example" => true,
        "" | "e" | "ex" | "exercise" | "p" | "prob" | "problem" | "q" | "question" => false,
        _ => return None,
    };
    let past = |c: char| !c.is_ascii_digit() && c != '.';
    let number = rest.split(past).next()?;
    let after = &rest[number.len()..];
    let mut after = after
        .trim_start()
        .strip_prefix('(')
        .unwrap_or(after)
        .chars();
    let letter = after.next().filter(|c| c.is_alphabetic());
    let letter = letter.filter(|_| !after.next().is_some_and(char::is_alphanumeric));
    let number = number.trim_end_matches('.');
    number
        .contains('.')
        .then_some((Number { example, number }, letter))
}

fn ends_there(name: &str, rest: &str) -> bool {
    let after_a_digit = name.ends_with(|c: char| c.is_ascii_digit());
    let mut next = rest.chars();
    match next.next() {
        Some('.') if after_a_digit => !next.next().is_some_and(|c| c.is_ascii_digit()),
        Some(c) if c.is_alphanumeric() => after_a_digit && c.is_alphabetic(),
        _ => true,
    }
}

struct Names<'a> {
    map: &'a Map,
    by_reference: BTreeMap<String, Option<&'a str>>,
    titles: Vec<(&'a str, String)>,
}

impl<'a> Names<'a> {
    fn of(map: &'a Map) -> Self {
        let mut by_reference = BTreeMap::new();
        for item in &map.items {
            let reference = item.r#ref.as_deref().unwrap_or("").trim();
            let named = by_reference.entry(reference.to_lowercase());
            named
                .and_modify(|only| *only = None)
                .or_insert(Some(&*item.id));
        }
        let problems = map.items.iter().filter(|item| item.kind.is_problem());
        Self {
            map,
            by_reference,
            titles: problems
                .map(|item| (&*item.id, item.title.trim().to_lowercase()))
                .collect(),
        }
    }

    fn named_by(&self, reference: &str) -> Vec<&'a str> {
        let reference = reference.trim().to_lowercase();
        let ends = reference.char_indices().map(|(at, c)| at + c.len_utf8());
        let mut names = ends.rev().map(|end| reference.split_at(end));
        let own = names.find_map(|(name, rest)| {
            let item = self.map.item(name).map(|item| &*item.id);
            let is_whole = rest.is_empty() || name.contains(|c: char| c.is_ascii_digit());
            item.or_else(|| *self.by_reference.get(name).filter(|_| is_whole)?)
                .filter(|_| ends_there(name, rest))
        });
        let by_number = || {
            let (number, letter) = numbered(&reference)?;
            let same = self.titles.iter().filter(|(_, title)| {
                numbered(title).is_some_and(|(own, part)| {
                    own == number && (letter.is_none() || part.is_none() || part == letter)
                })
            });
            Some(same.map(|(item, _)| *item).collect())
        };
        own.map(|item| vec![item])
            .or_else(by_number)
            .unwrap_or_default()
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

pub(crate) fn askable<'a>(
    map: &Map,
    target: &'a RecordTarget,
    cut: &BTreeSet<&str>,
) -> Vec<&'a str> {
    let scope: Vec<&str> = target
        .in_order
        .iter()
        .map(String::as_str)
        .filter(|item| !target.cut.contains(*item) && !cut.contains(item))
        .collect();
    let mut split: BTreeSet<&str> = BTreeSet::new();
    let mut with_problems: BTreeSet<&str> = BTreeSet::new();
    for item in scope.iter().copied() {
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
    let alone = |item: &&str| {
        !split.contains(item)
            && (map.is_form(item)
                || map.is_idea(item) && !with_problems.contains(item)
                || map.is_problem(item) && !stood_for(item))
    };
    scope.iter().copied().filter(alone).collect()
}

fn asked_by<'a>(map: &'a Map, task: &'a str) -> BTreeSet<&'a str> {
    let mut asked: BTreeSet<&str> = BTreeSet::new();
    let mut look = vec![task];
    while let Some(item) = look.pop() {
        for used in map.uses(item) {
            if asked.insert(used) && map.is_form(used) {
                look.push(used);
            }
        }
    }
    asked
}

pub(super) fn list(
    map: &Map,
    target: &RecordTarget,
    blocks: &[Block],
    askable: &[&str],
    tried: &Tried,
) -> Vec<Untried> {
    let mut planned: BTreeMap<&str, (usize, usize, Option<&str>)> = BTreeMap::new();
    let mut tasks: Vec<&str> = Vec::new();
    for (rank, block) in blocks.iter().enumerate() {
        for (at, task) in block.tasks.iter().enumerate() {
            planned.entry(task).or_insert((rank, at, None));
            for used in asked_by(map, task) {
                planned.entry(used).or_insert((rank, at, Some(task)));
            }
            if map.is(task, ItemKind::Task) || map.is_problem(task) {
                tasks.push(task);
            }
        }
    }
    let new = |item: &&str| !tried.contains_key(*item);
    let mut items: Vec<&str> = askable.iter().copied().filter(new).collect();
    let setters = items.iter().filter_map(|item| {
        let (.., by) = planned.get(item)?;
        Some(by.unwrap_or(*item))
    });
    let set: BTreeSet<&str> = setters.collect();
    let mut seen = BTreeSet::new();
    tasks.retain(|task| {
        new(task) && !set.contains(task) && !target.cut.contains(*task) && seen.insert(*task)
    });
    items.append(&mut tasks);
    let mut found: Vec<(Option<(usize, usize)>, Untried)> = Vec::with_capacity(items.len());
    for (place, item) in items.into_iter().enumerate() {
        let set = planned.get(item);
        let block = set.map(|(rank, ..)| &blocks[*rank]);
        let one = Untried {
            item: item.to_owned(),
            kind: map.kind(item),
            idea: map.idea_of(item).map(str::to_owned),
            by: set.and_then(|(.., by)| by.map(str::to_owned)),
            block: block.map(|block| (block.n, block.title.clone())),
            place,
        };
        let near = || {
            let related = map.idea_of(item).into_iter().chain(map.uses(item));
            related
                .filter_map(|item| planned.get(item))
                .map(|(rank, ..)| *rank)
                .max()
        };
        let set = set.map(|(rank, at, _)| (*rank, *at));
        found.push((set.or_else(|| Some((near()?, usize::MAX))), one));
    }
    found.sort_by_key(|(set, _)| set.unwrap_or((usize::MAX, usize::MAX)));
    found.into_iter().map(|(_, one)| one).collect()
}

pub(super) fn with_solved(
    book: &Book,
    target: &RecordTarget,
    askable: &[&str],
) -> (Vec<Untried>, Vec<Untried>) {
    let map = &*book.course.map;
    let tried = tried(book);
    let all = list(map, target, &target.ahead, askable, &tried);
    let mut solved = list(map, target, &target.solved, askable, &tried);
    let to_come = |item: &str| {
        let mut all = all.iter();
        all.any(|one| one.item == item && one.block.is_some())
    };
    solved.retain(|one| one.block.is_some() && !to_come(&one.item));
    let asked = |item: &str| map.is_problem(item) || map.is(item, ItemKind::Task);
    let given: BTreeSet<&str> = book
        .solutions()
        .map(|(touch, _)| &*touch.home)
        .filter(|item| asked(item))
        .collect();
    let mut untried = Vec::with_capacity(all.len());
    for one in all {
        if solved.iter().any(|solved| solved.item == one.item) {
            continue;
        }
        let own = one.block.is_none() && given.contains(&*one.item);
        if own { &mut solved } else { &mut untried }.push(one);
    }
    (untried, solved)
}

pub(super) fn first_tried_on(askable: &[&str], tried: &Tried, day: NaiveDate) -> Vec<String> {
    let first = askable.iter().filter_map(|item| {
        let (at, on) = tried.get(*item)?;
        (*on == day).then_some((*at, *item))
    });
    let mut found: Vec<(i64, &str)> = first.collect();
    found.sort_unstable();
    found.into_iter().map(|(_, item)| item.to_owned()).collect()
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

pub(crate) fn to_json(
    map: &Map,
    target: &RecordTarget,
    untried: &[Untried],
    solved: &[Untried],
) -> Value {
    let mut in_course_order: Vec<(&Untried, bool)> = untried
        .iter()
        .map(|one| (one, false))
        .chain(solved.iter().map(|one| (one, true)))
        .collect();
    in_course_order.sort_by_key(|(one, _)| one.place);
    let row = |(untried, solved): (&Untried, bool)| {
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
            "solution_given": solved,
            "coming_up": untried.block.as_ref().filter(|_| !solved).map(|(n, title)| json!({"n": n, "title": title})),
        })
    };
    json!({
        "count": in_course_order.len(),
        "planned": !target.ahead.is_empty(),
        "items": in_course_order.into_iter().map(row).collect::<Vec<_>>(),
    })
}
