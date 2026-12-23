use std::collections::{BTreeMap, BTreeSet};

use super::schedule::ItemPlan;
use super::untried::{Untried, idea_of};
use crate::course_map::{RecordTarget, RecordView};

const SLOT: &str = "\u{1}slot ";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Why {
    Again,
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

#[derive(Clone, Debug)]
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
    home: String,
    homes: Vec<String>,
    need: f64,
    opening: bool,
    teaches: BTreeSet<String>,
    needs: BTreeSet<String>,
}

impl Entry {
    pub(crate) fn asks(&self, item: &str) -> bool {
        self.item == item
            || self.form.as_deref() == Some(item)
            || self.form_in.as_deref() == Some(item)
            || [&self.carries, &self.tries, &self.paper]
                .iter()
                .any(|list| list.iter().any(|asked| asked == item))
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

pub(crate) struct Waiting<'a> {
    pub(crate) view: Option<&'a RecordView>,
    pub(crate) target: Option<&'a RecordTarget>,
    pub(crate) asked_again: Vec<&'a ItemPlan>,
    pub(crate) untried: &'a [Untried],
    pub(crate) put_off: &'a BTreeSet<String>,
    pub(crate) held: BTreeMap<String, usize>,
    pub(crate) opened: BTreeSet<String>,
    pub(crate) costs: Costs,
}

struct Topics<'a> {
    view: Option<&'a RecordView>,
    target: Option<&'a RecordTarget>,
    known: bool,
}

impl Topics<'_> {
    fn direct(&self, item: &str) -> Option<String> {
        if self.known {
            self.target?.topics.get(item).cloned()
        } else {
            self.view?.sections.get(item).cloned()
        }
    }

    fn share(&self, item: &str) -> f64 {
        self.target
            .and_then(|target| target.shares.get(item))
            .copied()
            .unwrap_or(0.0)
    }

    fn home(&self, item: &str) -> String {
        let uses = || {
            self.view
                .and_then(|view| view.uses.get(item))
                .into_iter()
                .flatten()
        };
        self.direct(item)
            .or_else(|| self.direct(&idea_of(self.view?, item)?))
            .or_else(|| {
                uses()
                    .filter_map(|used| Some((self.share(used), self.direct(used)?)))
                    .max_by(|a, b| a.0.total_cmp(&b.0))
                    .map(|(_, topic)| topic)
            })
            .unwrap_or_else(|| match self.known {
                true => String::new(),
                false => item.to_owned(),
            })
    }

    fn slots(&self) -> impl Iterator<Item = (String, &crate::course_map::Slot)> {
        self.target
            .into_iter()
            .flat_map(|target| &target.slots)
            .enumerate()
            .map(|(n, slot)| (format!("{SLOT}{n}"), slot))
    }

    fn slots_of<'b>(&self, items: impl Iterator<Item = &'b String> + Clone) -> Vec<String> {
        self.slots()
            .filter(|(_, slot)| items.clone().any(|item| slot.asks.contains_key(item)))
            .map(|(key, _)| key)
            .collect()
    }

    fn at_stake(&self, topic: &str, entry: &Entry) -> f64 {
        let slot = self.slots().find(|(key, _)| key == topic);
        let likely = slot.and_then(|(_, slot)| {
            std::iter::once(&entry.item)
                .chain(&entry.tries)
                .chain(&entry.carries)
                .filter_map(|item| slot.asks.get(item).copied())
                .max_by(f64::total_cmp)
        });
        let marks = self
            .target
            .filter(|_| !topic.starts_with(SLOT))
            .and_then(|target| target.beyond_forecast.get(topic))
            .copied()
            .unwrap_or_else(|| self.marks(topic));
        marks * likely.unwrap_or(1.0)
    }

    fn marks(&self, topic: &str) -> f64 {
        if topic.starts_with(SLOT) {
            return self
                .slots()
                .find(|(key, _)| key == topic)
                .map_or(0.0, |(_, slot)| slot.share);
        }
        if self
            .target
            .is_some_and(|target| target.shares.values().any(|share| *share > 0.0))
        {
            self.share(topic)
        } else {
            1.0
        }
    }

    fn rests_on(&self) -> BTreeMap<String, BTreeSet<String>> {
        let mut found: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let Some((view, target)) = self.view.zip(self.target).filter(|_| self.known) else {
            return found;
        };
        for (item, topic) in &target.topics {
            if !matches!(
                view.item_kinds.get(item).map(String::as_str),
                Some("idea" | "foundation")
            ) {
                continue;
            }
            for used in view.uses.get(item).into_iter().flatten() {
                if let Some(under) = target.topics.get(used).filter(|under| *under != topic) {
                    found
                        .entry(topic.clone())
                        .or_default()
                        .insert(under.clone());
                }
            }
        }
        found
    }
}

pub(crate) fn homes_of(
    view: Option<&RecordView>,
    target: Option<&RecordTarget>,
    items: &BTreeSet<String>,
) -> BTreeMap<String, usize> {
    let topics = Topics {
        view,
        target,
        known: target.is_some_and(|target| !target.topics.is_empty()),
    };
    let mut begun = BTreeMap::new();
    for item in items {
        *begun.entry(topics.home(item)).or_insert(0) += 1;
        for slot in topics.slots_of(std::iter::once(item)) {
            *begun.entry(slot).or_insert(0) += 1;
        }
    }
    begun
}

pub(crate) fn line_up(waiting: Waiting) -> Vec<Entry> {
    let Waiting {
        view,
        target,
        asked_again,
        untried,
        put_off,
        held: mut level,
        mut opened,
        costs,
    } = waiting;
    let topics = Topics {
        view,
        target,
        known: target.is_some_and(|target| !target.topics.is_empty()),
    };
    let blocks = view
        .zip(target)
        .and_then(|(view, target)| view.ahead.get(&target.slug))
        .map(Vec::as_slice)
        .unwrap_or_default();
    let paper_of = |block: Option<&(i64, String)>| {
        let (n, _) = block?;
        blocks
            .iter()
            .find(|found| found.n == *n && found.paper)
            .map(|found| found.n)
    };

    let takes = |task: &str| {
        view.and_then(|view| view.takes.get(task))
            .copied()
            .unwrap_or(costs.fresh)
    };
    let mut fresh: Vec<Entry> = Vec::new();
    let mut papers: Vec<Entry> = Vec::new();
    for one in untried {
        let set = one.to_set().to_owned();
        if let Some(n) = paper_of(one.block.as_ref()) {
            match papers
                .iter_mut()
                .find(|paper| paper.block.as_ref().is_some_and(|(at, _)| *at == n))
            {
                Some(paper) => {
                    if !paper.paper.contains(&set) {
                        paper.paper.push(set);
                    }
                    paper.tries.push(one.item.clone());
                }
                None => {
                    let whole = blocks.iter().find(|block| block.n == n);
                    papers.push(Entry {
                        item: set.clone(),
                        why: Why::New,
                        form: None,
                        form_in: None,
                        carries: Vec::new(),
                        tries: vec![one.item.clone()],
                        block: one.block.clone(),
                        paper: vec![set],
                        first_pass: false,
                        likely: Vec::new(),
                        minutes: whole
                            .and_then(|block| block.minutes)
                            .map_or(costs.fresh, |minutes| minutes as f64),
                        home: String::new(),
                        homes: Vec::new(),
                        need: 1.0,
                        opening: false,
                        teaches: BTreeSet::new(),
                        needs: BTreeSet::new(),
                    });
                }
            }
            continue;
        }
        match fresh.iter_mut().find(|entry| entry.item == set) {
            Some(entry) => entry.tries.push(one.item.clone()),
            None => fresh.push(Entry {
                home: String::new(),
                homes: Vec::new(),
                minutes: takes(&set),
                item: set,
                why: Why::New,
                form: None,
                form_in: None,
                carries: Vec::new(),
                tries: vec![one.item.clone()],
                block: one.block.clone(),
                paper: Vec::new(),
                first_pass: false,
                likely: Vec::new(),
                need: 1.0,
                opening: false,
                teaches: BTreeSet::new(),
                needs: BTreeSet::new(),
            }),
        }
    }

    let missed: BTreeSet<&str> = asked_again
        .iter()
        .filter(|plan| plan.passes.is_empty() || plan.gap.is_some())
        .map(|plan| plan.item.as_str())
        .collect();
    let mut again: Vec<Entry> = Vec::new();
    for plan in &asked_again {
        let form = untried
            .iter()
            .filter(|one| paper_of(one.block.as_ref()).is_none())
            .find(|one| one.idea.as_deref() == Some(plan.item.as_str()));
        let held = !missed.contains(plan.item.as_str());
        if let Some(form) = form
            && let Some(task) = fresh
                .iter_mut()
                .find(|entry| entry.tries.contains(&form.item) && (held || entry.tries.len() > 1))
        {
            task.carries.push(plan.item.clone());
            continue;
        }
        if form.is_none()
            && let Some(task) = fresh.iter_mut().find(|entry| {
                view.and_then(|view| view.uses.get(&entry.item))
                    .is_some_and(|used| used.contains(&plan.item))
            })
        {
            task.carries.push(plan.item.clone());
            continue;
        }
        if let Some(form) = form {
            for entry in &mut fresh {
                entry.tries.retain(|item| *item != form.item);
            }
        }
        again.push(Entry {
            item: plan.item.clone(),
            why: if held { Why::Held } else { Why::Again },
            form: form.map(|form| form.item.clone()),
            form_in: form.and_then(|form| form.by.clone()),
            carries: Vec::new(),
            tries: Vec::new(),
            block: form.and_then(|form| form.block.clone()),
            paper: Vec::new(),
            first_pass: false,
            likely: Vec::new(),
            minutes: costs.check,
            home: topics.home(&plan.item),
            homes: std::iter::once(topics.home(&plan.item))
                .chain(
                    topics.slots_of(std::iter::once(&plan.item).chain(form.map(|form| &form.item))),
                )
                .collect(),
            need: if held {
                (1.0 - plan.forecast.then.unwrap_or(0.0)).clamp(0.0, 1.0)
            } else {
                1.0 / plan.missed_days.max(1) as f64
            },
            opening: false,
            teaches: BTreeSet::new(),
            needs: BTreeSet::new(),
        });
    }
    fresh.retain(|entry| !entry.tries.is_empty() || !entry.carries.is_empty());
    for entry in &mut fresh {
        let itself = entry.tries.contains(&entry.item);
        entry.homes = entry
            .tries
            .iter()
            .filter(|item| **item != entry.item)
            .chain(
                entry
                    .carries
                    .iter()
                    .filter(|item| missed.contains(item.as_str())),
            )
            .map(|item| topics.home(item))
            .collect();
        if itself || entry.homes.is_empty() {
            let mut under: BTreeSet<String> = view
                .and_then(|view| view.uses.get(&entry.item))
                .into_iter()
                .flatten()
                .map(|used| topics.home(used))
                .collect();
            under.insert(topics.home(&entry.item));
            for home in under {
                if !entry.homes.contains(&home) {
                    entry.homes.push(home);
                }
            }
        }
        if entry.homes.iter().any(|home| !home.is_empty()) {
            entry.homes.retain(|home| !home.is_empty());
        }
        entry.home = entry
            .homes
            .iter()
            .rev()
            .max_by(|a, b| topics.marks(a).total_cmp(&topics.marks(b)))
            .cloned()
            .unwrap_or_default();
        entry.homes.extend(
            topics.slots_of(
                std::iter::once(&entry.item)
                    .chain(&entry.tries)
                    .chain(&entry.carries),
            ),
        );
    }
    let foreseen = topics.slots().next().is_some();
    if let Some(view) = view.filter(|_| foreseen) {
        for entry in fresh.iter_mut().chain(&mut again) {
            entry.teaches = match entry.why {
                Why::New => entry
                    .tries
                    .iter()
                    .map(|item| idea_of(view, item).unwrap_or_else(|| item.clone()))
                    .collect(),
                _ => BTreeSet::from([entry.item.clone()]),
            };
            entry.needs = entry
                .teaches
                .iter()
                .filter_map(|idea| view.uses.get(idea))
                .flatten()
                .filter(|idea| !entry.teaches.contains(*idea))
                .cloned()
                .collect();
        }
    }
    let (mut set_aside, fresh): (Vec<Entry>, Vec<Entry>) = fresh.into_iter().partition(|entry| {
        put_off.contains(&entry.item) || entry.tries.iter().any(|item| put_off.contains(item))
    });

    let brings_back = |entry: &Entry| {
        entry
            .carries
            .iter()
            .any(|item| missed.contains(item.as_str()))
    };
    let mut lines: BTreeMap<String, Vec<Entry>> = BTreeMap::new();
    let (carrying, plain): (Vec<Entry>, Vec<Entry>) =
        fresh.into_iter().partition(|entry| brings_back(entry));
    let (held, missed_alone): (Vec<Entry>, Vec<Entry>) =
        again.into_iter().partition(|entry| entry.why == Why::Held);
    let (missed_alone, missed_often): (Vec<Entry>, Vec<Entry>) = missed_alone
        .into_iter()
        .partition(|entry| entry.need >= 1.0);
    let mut often: BTreeMap<String, Vec<Entry>> = BTreeMap::new();
    for entry in missed_often {
        often.entry(entry.home.clone()).or_default().push(entry);
    }
    let mut back: BTreeMap<String, Vec<Entry>> = BTreeMap::new();
    for entry in missed_alone.into_iter().chain(carrying) {
        back.entry(entry.home.clone()).or_default().push(entry);
    }
    let mut first: BTreeMap<String, Vec<Entry>> = BTreeMap::new();
    for entry in plain {
        first.entry(entry.home.clone()).or_default().push(entry);
    }
    for topic in back
        .keys()
        .chain(first.keys())
        .chain(often.keys())
        .cloned()
        .collect::<BTreeSet<_>>()
    {
        let mut back = back.remove(&topic).unwrap_or_default().into_iter();
        let first = first.remove(&topic).unwrap_or_default();
        let mut first = likeliest_first(first, &topics, &level).into_iter();
        let mut line = Vec::new();
        loop {
            let (one, other) = (back.next(), first.next());
            if one.is_none() && other.is_none() {
                break;
            }
            line.extend(one);
            line.extend(other);
        }
        let mut often = often.remove(&topic).unwrap_or_default();
        often.sort_by(|a, b| b.need.total_cmp(&a.need));
        line.append(&mut often);
        line.reverse();
        lines.insert(topic, line);
    }
    let mut held: Vec<Entry> = held;
    held.reverse();

    let rank: BTreeMap<&str, usize> = asked_again
        .iter()
        .enumerate()
        .map(|(at, plan)| (plan.item.as_str(), at))
        .collect();
    let place: BTreeMap<&str, usize> = untried
        .iter()
        .enumerate()
        .rev()
        .map(|(at, one)| (one.to_set(), at))
        .collect();
    let tie = |entry: &Entry| {
        (
            entry.why == Why::New && !brings_back(entry),
            rank.get(entry.item.as_str())
                .or_else(|| rank.get(entry.carries.first()?.as_str()))
                .or_else(|| place.get(entry.item.as_str()))
                .copied()
                .unwrap_or(usize::MAX),
        )
    };
    let under = topics.rests_on();
    let mut out: Vec<Entry> = Vec::new();
    loop {
        let gone = |topic: &str| level.get(topic).copied().unwrap_or(0) as f64;
        let worth = |entry: &Entry| {
            let marks = if entry.why == Why::Held {
                entry
                    .homes
                    .iter()
                    .map(|home| topics.at_stake(home, entry) / gone(home).max(1.0))
                    .sum::<f64>()
            } else {
                let mut before: BTreeMap<&str, f64> = BTreeMap::new();
                entry
                    .homes
                    .iter()
                    .map(|home| {
                        let earlier = before.entry(home).or_insert(0.0);
                        let marks = topics.at_stake(home, entry) / (1.0 + gone(home) + *earlier);
                        *earlier += 1.0;
                        marks
                    })
                    .sum()
            };
            marks * entry.need / entry.minutes.max(0.5)
        };
        let opens = |topic: &str| !topic.is_empty() && !opened.contains(topic);
        let opens_slot = |entry: &Entry| {
            let mut slots = entry.homes.iter().filter(|home| home.starts_with(SLOT));
            slots.any(|slot| opens(slot))
        };
        let slot_waits = topics.slots().any(|(slot, _)| opens(&slot));
        let opener = |line: &[Entry]| {
            (0..line.len())
                .filter(|at| slot_waits && opens_slot(&line[*at]))
                .max_by(|a, b| worth(&line[*a]).total_cmp(&worth(&line[*b])).then(a.cmp(b)))
        };
        let mut best: Option<(bool, f64, (bool, usize), String)> = None;
        for (topic, line) in &lines {
            let opener = opener(line);
            let Some(entry) = opener.map_or(line.last(), |at| line.get(at)) else {
                continue;
            };
            let first = opens(topic) || opener.is_some();
            let found = (first, worth(entry), tie(entry), topic.clone());
            let better = best.as_ref().is_none_or(|best| {
                found
                    .0
                    .cmp(&best.0)
                    .then(found.1.total_cmp(&best.1))
                    .then(best.2.cmp(&found.2))
                    .is_gt()
            });
            if better {
                best = Some(found);
            }
        }
        let kept = held
            .iter()
            .enumerate()
            .max_by(|a, b| worth(a.1).total_cmp(&worth(b.1)))
            .map(|(at, entry)| (at, worth(entry)));
        let mut entry = match (best, kept) {
            (None, None) => break,
            (Some((opening, value, _, topic)), kept)
                if opening || kept.is_none_or(|(_, held)| value >= held) =>
            {
                let topic = if opening {
                    lowest(&topic, &under, &lines, &opened)
                } else {
                    topic
                };
                let Some(line) = lines.get_mut(&topic).filter(|line| !line.is_empty()) else {
                    break;
                };
                let at = opener(line).map_or(line.len() - 1, |at| what_it_rests_on(line, at));
                line.remove(at)
            }
            (_, Some((at, _))) => held.remove(at),
            (Some(_), None) => break,
        };
        entry.first_pass = entry.why != Why::Held && opens(&entry.home);
        entry.opening = entry.first_pass || (entry.why != Why::Held && opens_slot(&entry));
        entry.likely = topics
            .slots()
            .filter(|(key, _)| entry.homes.contains(key))
            .map(|(_, slot)| slot.title.clone())
            .collect();
        if entry.why != Why::Held {
            for home in &entry.homes {
                *level.entry(home.clone()).or_insert(0) += 1;
                opened.insert(home.clone());
            }
        }
        out.push(entry);
    }
    out = beside_what_they_are_confused_with(out, view);
    let last_opening = out
        .iter()
        .rposition(|entry| entry.opening)
        .map_or(0, |at| at + 1);
    let between = out.iter().filter(|entry| entry.opening).count().max(4);
    for (nth, paper) in papers.into_iter().enumerate() {
        out.insert((last_opening + nth * between).min(out.len()), paper);
    }
    out.append(&mut set_aside);
    out
}

fn what_it_rests_on(line: &[Entry], at: usize) -> usize {
    let mut at = at;
    let mut seen = BTreeSet::from([at]);
    while let Some(under) = (0..line.len())
        .rev()
        .find(|under| !seen.contains(under) && !line[*under].teaches.is_disjoint(&line[at].needs))
    {
        seen.insert(under);
        at = under;
    }
    at
}

fn likeliest_first(
    entries: Vec<Entry>,
    topics: &Topics,
    level: &BTreeMap<String, usize>,
) -> Vec<Entry> {
    if topics.slots().next().is_none() {
        return entries;
    }
    let mut level = level.clone();
    let mut left: Vec<Option<Entry>> = entries.into_iter().map(Some).collect();
    let mut out = Vec::with_capacity(left.len());
    while out.len() < left.len() {
        let worth = |entry: &Entry| -> f64 {
            entry
                .homes
                .iter()
                .filter(|home| home.starts_with(SLOT))
                .map(|slot| {
                    topics.at_stake(slot, entry)
                        / (1 + level.get(slot).copied().unwrap_or(0)) as f64
                })
                .sum()
        };
        let Some(mut at) = (0..left.len())
            .filter_map(|at| Some((at, worth(left[at].as_ref()?))))
            .max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0)))
            .map(|(at, _)| at)
        else {
            break;
        };
        let mut seen = BTreeSet::from([at]);
        while let Some(under) = (0..left.len()).find(|under| {
            !seen.contains(under)
                && left[*under]
                    .as_ref()
                    .zip(left[at].as_ref())
                    .is_some_and(|(under, over)| !under.teaches.is_disjoint(&over.needs))
        }) {
            seen.insert(under);
            at = under;
        }
        let Some(entry) = left[at].take() else { break };
        for home in &entry.homes {
            *level.entry(home.clone()).or_insert(0) += 1;
        }
        out.push(entry);
    }
    out
}

fn lowest(
    topic: &str,
    under: &BTreeMap<String, BTreeSet<String>>,
    lines: &BTreeMap<String, Vec<Entry>>,
    opened: &BTreeSet<String>,
) -> String {
    let mut at = topic.to_owned();
    let mut seen = BTreeSet::from([at.clone()]);
    let mut look: Vec<&String> = under.get(topic).into_iter().flatten().rev().collect();
    while let Some(next) = look.pop() {
        if !seen.insert(next.clone()) {
            continue;
        }
        if !opened.contains(next) && lines.get(next).is_some_and(|line| !line.is_empty()) {
            at = next.clone();
            look.clear();
        }
        look.extend(under.get(next).into_iter().flatten().rev());
    }
    at
}

fn beside_what_they_are_confused_with(list: Vec<Entry>, view: Option<&RecordView>) -> Vec<Entry> {
    let Some(view) = view.filter(|view| !view.confusable.is_empty()) else {
        return list;
    };
    let mut left: Vec<Option<Entry>> = list.into_iter().map(Some).collect();
    let mut out = Vec::with_capacity(left.len());
    for at in 0..left.len() {
        let Some(entry) = left[at].take() else {
            continue;
        };
        let partner = view
            .confusable
            .get(&entry.item)
            .filter(|_| entry.is_check())
            .and_then(|others| {
                left.iter().position(|one| {
                    one.as_ref()
                        .is_some_and(|one| one.is_check() && others.contains(&one.item))
                })
            });
        out.push(entry);
        if let Some(partner) = partner {
            out.extend(left[partner].take());
        }
    }
    out
}
