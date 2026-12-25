use std::collections::{BTreeMap, BTreeSet, VecDeque};

use super::schedule::ItemPlan;
use super::untried::{Untried, idea_of, is_idea};
use crate::course_map::{RecordTarget, RecordView, Slot};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Why {
    Again,
    #[default]
    New,
    Held,
}

impl Why {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Again => "again",
            Self::New => "new",
            Self::Held => "due",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Home {
    Topic(String),
    Slot(usize),
}

impl Default for Home {
    fn default() -> Self {
        Self::Topic(String::new())
    }
}

impl Home {
    fn is_unknown(&self) -> bool {
        matches!(self, Self::Topic(topic) if topic.is_empty())
    }
}

type Level = BTreeMap<Home, usize>;

#[derive(Clone, Debug, Default)]
pub(crate) struct Entry {
    pub(crate) item: String,
    pub(crate) why: Why,
    pub(crate) form: Option<String>,
    pub(crate) form_in: Option<String>,
    pub(crate) carries: Vec<String>,
    pub(crate) tries: Vec<String>,
    pub(crate) block: Option<(i64, String)>,
    pub(crate) paper: Vec<String>,
    pub(crate) first_pass: bool,
    pub(crate) likely: Vec<String>,
    pub(crate) minutes: f64,
    home: Home,
    homes: Vec<Home>,
    need: f64,
    opening: bool,
    teaches: BTreeSet<String>,
    needs: BTreeSet<String>,
}

impl Entry {
    fn new(item: &str, why: Why, minutes: f64) -> Self {
        Self {
            item: item.to_owned(),
            why,
            minutes,
            need: 1.0,
            ..Self::default()
        }
    }

    fn named(&self) -> impl Iterator<Item = &String> + Clone {
        std::iter::once(&self.item)
            .chain(&self.tries)
            .chain(&self.carries)
    }

    pub(crate) fn asks(&self, item: &str) -> bool {
        self.named()
            .chain(&self.form)
            .chain(&self.form_in)
            .chain(&self.paper)
            .any(|asked| asked == item)
    }

    pub(crate) fn is_check(&self) -> bool {
        self.why != Why::New
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Costs {
    pub(crate) check: f64,
    pub(crate) fresh: f64,
}

pub(super) struct Topics<'a> {
    view: &'a RecordView,
    target: Option<&'a RecordTarget>,
}

impl<'a> Topics<'a> {
    pub(super) const fn of(view: &'a RecordView, target: Option<&'a RecordTarget>) -> Self {
        Self { view, target }
    }

    fn known(&self) -> Option<&'a BTreeMap<String, String>> {
        let topics = self.target.map(|target| &target.topics)?;
        (!topics.is_empty()).then_some(topics)
    }

    fn slots(&self) -> &'a [Slot] {
        self.target.map_or(&[], |target| &target.slots)
    }

    pub(super) fn share(&self, item: &str) -> f64 {
        let share = self.target.and_then(|target| target.shares.get(item));
        share.copied().unwrap_or(0.0)
    }

    fn home(&self, item: &str) -> Home {
        let direct = |item: &str| {
            self.known()
                .unwrap_or(&self.view.sections)
                .get(item)
                .cloned()
        };
        let through_use = || {
            let uses = self.view.uses(item).iter();
            uses.filter_map(|used| Some((self.share(used), direct(used)?)))
                .max_by(|a, b| a.0.total_cmp(&b.0))
        };
        let topic = direct(item)
            .or_else(|| direct(&idea_of(self.view, item)?))
            .or_else(|| through_use().map(|(_, topic)| topic));
        Home::Topic(topic.unwrap_or_else(|| match self.known() {
            Some(_) => String::new(),
            None => item.to_owned(),
        }))
    }

    fn slots_of<'b>(&self, items: impl Iterator<Item = &'b str> + Clone) -> Vec<Home> {
        let slots = self.slots().iter().enumerate();
        slots
            .filter(|(_, slot)| items.clone().any(|item| slot.asks.contains_key(item)))
            .map(|(n, _)| Home::Slot(n))
            .collect()
    }

    pub(super) fn homes_of<'b>(&self, items: impl Iterator<Item = &'b str>) -> Level {
        let mut begun = Level::new();
        for item in items {
            count(&mut begun, &[self.home(item)]);
            count(&mut begun, &self.slots_of(std::iter::once(item)));
        }
        begun
    }

    pub(super) fn marks(&self, home: &Home) -> f64 {
        let shared = |target: &RecordTarget| target.shares.values().any(|share| *share > 0.0);
        match home {
            Home::Slot(n) => self.slots()[*n].share,
            Home::Topic(topic) if self.target.is_some_and(shared) => self.share(topic),
            Home::Topic(_) => 1.0,
        }
    }

    fn at_stake(&self, home: &Home, entry: &Entry) -> f64 {
        match home {
            Home::Slot(n) => {
                let asks = &self.slots()[*n].asks;
                let likely = entry.named().filter_map(|item| asks.get(item).copied());
                self.marks(home) * likely.max_by(f64::total_cmp).unwrap_or(1.0)
            }
            Home::Topic(topic) => self
                .target
                .and_then(|target| target.beyond_forecast.get(topic).copied())
                .unwrap_or_else(|| self.marks(home)),
        }
    }

    fn rests_on(&self) -> BTreeMap<Home, BTreeSet<Home>> {
        let mut found: BTreeMap<Home, BTreeSet<Home>> = BTreeMap::new();
        for (item, topic) in self.known().into_iter().flatten() {
            if !is_idea(self.view.item_kinds.get(item).map_or("", String::as_str)) {
                continue;
            }
            for used in self.view.uses(item) {
                let under = self.known().and_then(|topics| topics.get(used));
                if let Some(under) = under.filter(|under| *under != topic) {
                    found
                        .entry(Home::Topic(topic.clone()))
                        .or_default()
                        .insert(Home::Topic(under.clone()));
                }
            }
        }
        found
    }
}

fn count(level: &mut Level, homes: &[Home]) {
    for home in homes {
        *level.entry(home.clone()).or_insert(0) += 1;
    }
}

pub(super) struct Waiting<'a> {
    pub(super) topics: &'a Topics<'a>,
    pub(super) asked_again: &'a [&'a ItemPlan<'a>],
    pub(super) untried: &'a [Untried],
    pub(super) put_off: &'a BTreeSet<String>,
    pub(super) held: Level,
    pub(super) costs: Costs,
}

struct Lists {
    fresh: Vec<Entry>,
    later: Vec<Entry>,
    again: Vec<Entry>,
    papers: Vec<Entry>,
}

impl Waiting<'_> {
    fn missed(&self, item: &str) -> bool {
        let mut plans = self.asked_again.iter();
        plans.any(|plan| plan.item == item && !plan.held())
    }

    fn brings_back(&self, entry: &Entry) -> bool {
        entry.carries.iter().any(|item| self.missed(item))
    }

    fn puts_off(&self, entry: &Entry) -> bool {
        let mut asked = std::iter::once(&entry.item).chain(&entry.tries);
        asked.any(|item| self.put_off.contains(item))
    }

    fn lists(&self) -> Lists {
        let Topics { view, target } = self.topics;
        let blocks = target.and_then(|target| view.ahead.get(&target.slug));
        let paper_of = |one: &Untried| {
            let (n, _) = one.block.as_ref()?;
            let block = blocks?.iter().find(|block| block.n == *n)?;
            (block.opens_with.as_deref() == Some("paper")).then_some(block)
        };
        let mut fresh: Vec<Entry> = Vec::new();
        let mut papers: Vec<Entry> = Vec::new();
        for one in self.untried {
            let set = one.to_set();
            let paper = paper_of(one);
            let (list, minutes) = match paper {
                Some(paper) => (&mut papers, paper.minutes.map(|minutes| minutes as f64)),
                None => (&mut fresh, view.takes.get(set).copied()),
            };
            let same = |entry: &Entry| match paper {
                Some(_) => entry.block == one.block,
                None => entry.item == set,
            };
            let at = list.iter().position(same).unwrap_or_else(|| {
                let minutes = minutes.unwrap_or(self.costs.fresh);
                list.push(Entry {
                    block: one.block.clone(),
                    ..Entry::new(set, Why::New, minutes)
                });
                list.len() - 1
            });
            list[at].tries.push(one.item.clone());
            if paper.is_some() && !list[at].paper.iter().any(|task| task == set) {
                list[at].paper.push(set.to_owned());
            }
        }
        let (mut later, mut fresh): (Vec<Entry>, Vec<Entry>) =
            fresh.into_iter().partition(|entry| self.puts_off(entry));
        let kept_for_later: BTreeSet<String> =
            later.iter().flat_map(|entry| entry.tries.clone()).collect();
        let mut again: Vec<Entry> = Vec::new();
        for plan in self.asked_again {
            let item = plan.item;
            let form = self
                .untried
                .iter()
                .filter(|one| paper_of(one).is_none() && !kept_for_later.contains(&one.item))
                .find(|one| one.idea.as_deref() == Some(item));
            let inside = fresh.iter_mut().find(|entry| match form {
                Some(form) => {
                    entry.tries.contains(&form.item) && (plan.held() || entry.tries.len() > 1)
                }
                None => view.uses(&entry.item).iter().any(|used| used == item),
            });
            if let Some(task) = inside {
                task.carries.push(item.to_owned());
                continue;
            }
            if let Some(form) = form {
                for entry in &mut fresh {
                    entry.tries.retain(|tried| *tried != form.item);
                }
            }
            let (why, need) = if plan.held() {
                (Why::Held, 1.0 - plan.forecast.then.unwrap_or(0.0))
            } else {
                (Why::Again, 1.0 / plan.missed_days.max(1) as f64)
            };
            let home = self.topics.home(item);
            let mut homes = vec![home.clone()];
            let asked = std::iter::once(item).chain(form.map(|form| &*form.item));
            homes.extend(self.topics.slots_of(asked));
            again.push(Entry {
                form: form.map(|form| form.item.clone()),
                form_in: form.and_then(|form| form.by.clone()),
                block: form.and_then(|form| form.block.clone()),
                need,
                home,
                homes,
                teaches: BTreeSet::from([item.to_owned()]),
                ..Entry::new(item, why, self.costs.check)
            });
        }
        for entry in fresh.iter_mut().filter(|entry| entry.tries.is_empty()) {
            let asked_in =
                |one: &&mut Entry| one.form_in.as_ref().or(one.form.as_ref()) == Some(&entry.item);
            if let Some(form) = again.iter_mut().find(asked_in) {
                form.carries.append(&mut entry.carries);
            }
        }
        fresh.retain(|entry| !entry.tries.is_empty() || !entry.carries.is_empty());
        for entry in fresh.iter_mut().chain(&mut later) {
            self.place(entry);
            let idea = |item: &String| idea_of(view, item).unwrap_or_else(|| item.clone());
            entry.teaches = entry.tries.iter().map(idea).collect();
        }
        for entry in fresh.iter_mut().chain(&mut again) {
            let needs = entry.teaches.iter().flat_map(|idea| view.uses(idea));
            entry.needs = needs
                .filter(|idea| !entry.teaches.contains(*idea))
                .cloned()
                .collect();
        }
        Lists {
            fresh,
            later,
            again,
            papers,
        }
    }

    fn place(&self, entry: &mut Entry) {
        let topics = self.topics;
        let others = entry.tries.iter().filter(|item| **item != entry.item);
        let missed = entry.carries.iter().filter(|item| self.missed(item));
        let mut homes: Vec<Home> = others.chain(missed).map(|item| topics.home(item)).collect();
        if homes.is_empty() || entry.tries.contains(&entry.item) {
            let used = topics.view.uses(&entry.item).iter();
            let under: BTreeSet<Home> = used
                .chain([&entry.item])
                .map(|item| topics.home(item))
                .collect();
            for home in under {
                if !homes.contains(&home) {
                    homes.push(home);
                }
            }
        }
        if !homes.iter().all(Home::is_unknown) {
            homes.retain(|home| !home.is_unknown());
        }
        let most = homes
            .iter()
            .rev()
            .max_by(|a, b| topics.marks(a).total_cmp(&topics.marks(b)));
        entry.home = most.expect("an entry has a home").clone();
        homes.extend(topics.slots_of(entry.named().map(String::as_str)));
        entry.homes = homes;
    }

    fn topic_lines(&self, entries: impl Iterator<Item = Entry>) -> BTreeMap<Home, Vec<Entry>> {
        let mut lines: BTreeMap<Home, [Vec<Entry>; 3]> = BTreeMap::new();
        for entry in entries {
            let first = entry.why == Why::New && !self.brings_back(&entry);
            let part = if entry.need < 1.0 {
                2
            } else {
                usize::from(first)
            };
            lines.entry(entry.home.clone()).or_default()[part].push(entry);
        }
        let in_turn = |[back, first, mut often]: [Vec<Entry>; 3]| {
            let mut back = back.into_iter();
            let mut first = likeliest_first(first, self.topics, &self.held).into_iter();
            let mut line = Vec::new();
            while back.len() + first.len() > 0 {
                line.extend(back.next());
                line.extend(first.next());
            }
            often.sort_by(|a, b| b.need.total_cmp(&a.need));
            line.append(&mut often);
            line
        };
        lines
            .into_iter()
            .map(|(topic, parts)| (topic, in_turn(parts)))
            .collect()
    }

    fn tie(&self, entry: &Entry) -> (bool, usize) {
        let rank = |item: &String| self.asked_again.iter().position(|plan| plan.item == *item);
        let set = || {
            self.untried
                .iter()
                .position(|one| one.to_set() == entry.item)
        };
        let place = rank(&entry.item)
            .or_else(|| rank(entry.carries.first()?))
            .or_else(set);
        (
            entry.why == Why::New && !self.brings_back(entry),
            place.unwrap_or(usize::MAX),
        )
    }
}

fn worth(topics: &Topics, level: &Level, entry: &Entry) -> f64 {
    let mut before: BTreeMap<&Home, usize> = BTreeMap::new();
    let marks: f64 = entry
        .homes
        .iter()
        .map(|home| {
            let gone = level.get(home).copied().unwrap_or(0);
            let earlier = before.entry(home).or_insert(0);
            *earlier += 1;
            let shared_by = match entry.why {
                Why::Held => gone.max(1),
                _ => gone + *earlier,
            };
            topics.at_stake(home, entry) / shared_by as f64
        })
        .sum();
    marks * entry.need / entry.minutes.max(0.5)
}

pub(super) fn line_up(waiting: &Waiting, mut opened: BTreeSet<Home>) -> Vec<Entry> {
    let topics = waiting.topics;
    let mut level = waiting.held.clone();
    let Lists {
        fresh,
        mut later,
        again,
        papers,
    } = waiting.lists();
    let (mut held, missed): (Vec<Entry>, Vec<Entry>) =
        again.into_iter().partition(|entry| entry.why == Why::Held);
    let mut lines = waiting.topic_lines(missed.into_iter().chain(fresh));
    let under = topics.rests_on();
    let mut out: Vec<Entry> = Vec::new();
    loop {
        let worth = |entry: &Entry| worth(topics, &level, entry);
        let opens = |home: &Home| !home.is_unknown() && !opened.contains(home);
        let opens_slot = |entry: &Entry| {
            let mut homes = entry.homes.iter();
            homes.any(|home| matches!(home, Home::Slot(_)) && opens(home))
        };
        let slot_waits = (0..topics.slots().len()).any(|n| opens(&Home::Slot(n)));
        let opener = |line: &[Entry]| {
            (0..line.len())
                .rev()
                .filter(|at| slot_waits && opens_slot(&line[*at]))
                .max_by(|a, b| worth(&line[*a]).total_cmp(&worth(&line[*b])))
        };
        let best = lines
            .iter()
            .rev()
            .filter_map(|(topic, line)| {
                let opener = opener(line);
                let entry = line.get(opener.unwrap_or(0))?;
                let opening = opens(topic) || opener.is_some();
                Some((opening, worth(entry), topic, entry))
            })
            .max_by(|a, b| {
                a.0.cmp(&b.0)
                    .then(a.1.total_cmp(&b.1))
                    .then_with(|| waiting.tie(b.3).cmp(&waiting.tie(a.3)))
            })
            .map(|(opening, value, topic, _)| (opening, value, topic.clone()));
        let kept = (0..held.len())
            .rev()
            .map(|at| (at, worth(&held[at])))
            .max_by(|a, b| a.1.total_cmp(&b.1));
        let mut entry = match (best, kept) {
            (Some((opening, value, topic)), kept)
                if opening || kept.is_none_or(|(_, held)| value >= held) =>
            {
                let topic = if opening {
                    lowest(topic, &under, &lines, &opened)
                } else {
                    topic
                };
                let line = lines.entry(topic).or_default();
                line.remove(opener(line).map_or(0, |at| what_it_rests_on(line, at)))
            }
            (_, Some((at, _))) => held.remove(at),
            (_, None) => break,
        };
        let is_asked = entry.why != Why::Held;
        entry.first_pass = is_asked && opens(&entry.home);
        entry.opening = entry.first_pass || (is_asked && opens_slot(&entry));
        entry.likely = topics
            .slots()
            .iter()
            .enumerate()
            .filter(|(n, _)| entry.homes.contains(&Home::Slot(*n)))
            .map(|(_, slot)| slot.title.clone())
            .collect();
        if is_asked {
            count(&mut level, &entry.homes);
            opened.extend(entry.homes.iter().cloned());
        }
        out.push(entry);
    }
    out = beside_what_they_are_confused_with(out.into(), topics.view);
    let last_opening = out.iter().rposition(|entry| entry.opening);
    let after = last_opening.map_or(0, |at| at + 1);
    let between = out.iter().filter(|entry| entry.opening).count().max(4);
    for (nth, paper) in papers.into_iter().enumerate() {
        out.insert((after + nth * between).min(out.len()), paper);
    }
    out.append(&mut later);
    out
}

fn what_it_rests_on(line: &[Entry], mut at: usize) -> usize {
    let mut seen = BTreeSet::from([at]);
    let teaches = |under: usize, at: usize| !line[under].teaches.is_disjoint(&line[at].needs);
    while let Some(under) =
        (0..line.len()).find(|under| !seen.contains(under) && teaches(*under, at))
    {
        seen.insert(under);
        at = under;
    }
    at
}

fn likeliest_first(mut left: Vec<Entry>, topics: &Topics, level: &Level) -> Vec<Entry> {
    if topics.slots().is_empty() {
        return left;
    }
    let mut level = level.clone();
    let mut out = Vec::with_capacity(left.len());
    while !left.is_empty() {
        let at_stake = |entry: &Entry| -> f64 {
            let slots = entry
                .homes
                .iter()
                .filter(|home| matches!(home, Home::Slot(_)));
            slots
                .map(|slot| {
                    let gone = level.get(slot).copied().unwrap_or(0);
                    topics.at_stake(slot, entry) / (1 + gone) as f64
                })
                .sum()
        };
        let most = (0..left.len())
            .rev()
            .map(|at| (at, at_stake(&left[at])))
            .max_by(|a, b| a.1.total_cmp(&b.1));
        let entry = left.remove(most.map_or(0, |(at, _)| what_it_rests_on(&left, at)));
        count(&mut level, &entry.homes);
        out.push(entry);
    }
    out
}

fn lowest(
    topic: Home,
    under: &BTreeMap<Home, BTreeSet<Home>>,
    lines: &BTreeMap<Home, Vec<Entry>>,
    opened: &BTreeSet<Home>,
) -> Home {
    let below = |home: &Home| under.get(home).into_iter().flatten().rev();
    let mut look: Vec<&Home> = below(&topic).collect();
    let mut seen = BTreeSet::from([topic.clone()]);
    let mut at = topic;
    while let Some(next) = look.pop() {
        if !seen.insert(next.clone()) {
            continue;
        }
        if !opened.contains(next) && lines.get(next).is_some_and(|line| !line.is_empty()) {
            at = next.clone();
            look.clear();
        }
        look.extend(below(next));
    }
    at
}

fn beside_what_they_are_confused_with(mut left: VecDeque<Entry>, view: &RecordView) -> Vec<Entry> {
    let mut out = Vec::with_capacity(left.len());
    while let Some(entry) = left.pop_front() {
        let others = view
            .confusable
            .get(&entry.item)
            .filter(|_| entry.is_check());
        let partner = others.and_then(|others| {
            let mut left = left.iter();
            left.position(|one| one.is_check() && others.contains(&one.item))
        });
        out.push(entry);
        out.extend(partner.and_then(|at| left.remove(at)));
    }
    out
}
