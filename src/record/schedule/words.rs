use std::collections::{BTreeMap, BTreeSet};

use chrono::NaiveDate;
use serde_json::{Value, json};

use super::super::evidence;
use super::super::facts::{named, written_openings};
use super::super::queue::{Ask, Entry};
use super::super::turn::{Help, Mark, wire};
use super::super::untried::{self, Untried, full_title};
use super::{ItemPlan, Schedule};
use crate::closing::{Closing, FirstTried};
use crate::course_map::{ItemKind, many};
use crate::record::book::Unsure;
use crate::record::state::Kind;

const TASKS_NAMED: usize = 6;
const IN_LINE: usize = 2;
const RECHECK: &str = "asked again today because the test is close: a right answer now is practice, not a pass, and it is not asked again today";

fn untried_count(untried: &[Untried]) -> String {
    let forms = untried
        .iter()
        .filter(|one| one.kind == Some(ItemKind::Form))
        .count();
    let problems = many(untried.len() - forms, "problem");
    match (forms, untried.len() - forms) {
        (0, _) => problems,
        (_, 0) => many(forms, "form"),
        _ => format!("{} and {problems}", many(forms, "form")),
    }
}

fn likely_words(entry: &Entry) -> Option<String> {
    let first = entry.likely.first()?;
    let more = match entry.likely.len() - 1 {
        0 => String::new(),
        more => format!(" and {more} more"),
    };
    Some(format!(
        "for the expected question \u{201c}{first}\u{201d}{more}"
    ))
}

impl Schedule<'_> {
    fn short_day(&self, day: NaiveDate) -> String {
        match (day - self.book.today).num_days() {
            0 => "today".into(),
            1 => "tomorrow".into(),
            -1 => "yesterday".into(),
            _ => day.format("%b %-d").to_string(),
        }
    }

    pub(crate) fn status(&self, plan: &ItemPlan) -> Option<String> {
        if plan.cut {
            return None;
        }
        let setting = if plan.new_setting_needed {
            ", next one in a new setting"
        } else {
            ""
        };
        let next = if self.leaves_out(plan) {
            "no review check, as they asked".into()
        } else if plan.due > self.book.today {
            format!("next check {}", self.short_day(plan.due))
        } else if !plan.ready {
            format!(
                "next check from {}",
                super::super::rules::clock(plan.ready_ms)
            )
        } else {
            "due now".into()
        };
        Some(format!("{}{setting}, {next}", plan.passes()))
    }

    pub(crate) fn rests_on(&self, unsure: &[Unsure]) -> String {
        let of = |missed: bool, why: &str| {
            let names = unsure.iter().filter(|one| one.missed == missed);
            let names: Vec<String> = names
                .map(|one| self.book.course.map.named(one.item))
                .collect();
            (!names.is_empty()).then(|| format!("{}, {why}", names.join(" and ")))
        };
        let missed = of(true, "missed with no pass since");
        let parts: Vec<String> = missed
            .into_iter()
            .chain(of(false, "a gap shown there with nothing right since"))
            .collect();
        format!("rests on {}", parts.join(", and on "))
    }

    fn pass_words(&self, plan: &ItemPlan) -> String {
        if plan.never_passed() {
            return "no pass yet".to_owned();
        }
        let days = plan.state.passes.iter();
        let days: Vec<String> = days.map(|(day, _)| self.short_day(*day)).collect();
        format!("{} ({})", plan.passes(), days.join(", "))
    }

    fn last_words(&self, plan: &ItemPlan) -> Option<String> {
        let last = plan.state.last.as_ref()?;
        let sure_wrong = plan.state.sure_wrong;
        let before = sure_wrong && last.mark == Mark::Right;
        let mut text = String::new();
        if before {
            text.push_str("earlier said sure and got it wrong, ");
        }
        text.push_str(&format!(
            "last answer {} {}",
            wire(last.mark),
            self.short_day(last.day)
        ));
        if last.kind == Kind::Slip {
            text.push_str(" (a slip)");
        }
        if last.help != Help::None {
            text.push_str(&format!(", with help ({})", wire(last.help)));
        }
        if sure_wrong && !before {
            text.push_str(", said sure and got it wrong");
        }
        if let Some(broke) = &plan.broke {
            text.push_str(&format!(": {broke}"));
        }
        Some(text)
    }

    fn how_to_ask(&self, plan: &ItemPlan, entry: &Entry) -> Option<String> {
        let taught =
            (plan.has_gap() || plan.last_was_a_gap()).then(|| "as it was first taught".to_owned());
        let form = entry.form().map(|form| {
            let name = self.book.course.map.title(&form.item);
            let inside = form
                .inside
                .as_ref()
                .map(|task| format!(", which {task} asks"));
            format!(
                "in the form never tried, {} ({name}){}",
                form.item,
                inside.unwrap_or_default()
            )
        });
        let same = (taught.is_none() && form.is_none() && plan.form_of.is_some())
            .then(|| "in this same form, with new values".to_owned());
        let how: Vec<String> = [taught, form, same].into_iter().flatten().collect();
        (!how.is_empty()).then(|| how.join(", then "))
    }

    fn asked_words(&self, entry: &Entry, written: Option<&str>) -> String {
        let plan = &self.items[&*entry.item];
        let mut words = vec![self.book.course.map.named(&entry.item)];
        words.extend(self.how_to_ask(plan, entry));
        words.extend(
            self.book
                .course
                .map
                .knowledge(&entry.item)
                .map(str::to_owned),
        );
        words.extend(written.map(|task| format!("its task and key are written as {task}")));
        words.extend(likely_words(entry));
        words.push(self.pass_words(plan));
        words.extend(plan.aside.then(|| "set aside last sitting".to_owned()));
        words.extend(plan.recheck.then(|| RECHECK.to_owned()));
        words.extend((!plan.rests_on.is_empty()).then(|| self.rests_on(&plan.rests_on)));
        words.extend(self.last_words(plan));
        words.extend(self.carried_words(entry));
        words.join(", ")
    }

    fn carried_words(&self, entry: &Entry) -> Vec<String> {
        let words = entry.carries.iter().map(|item| {
            let plan = &self.items[&**item];
            let last = self.last_words(plan).map(|last| format!(", {last}"));
            format!(
                "and inside it, {}, {} ({}{})",
                if plan.held() { "also due" } else { "again" },
                self.book.course.map.named(item),
                self.pass_words(plan),
                last.unwrap_or_default()
            )
        });
        words.collect()
    }

    fn new_words(&self, entry: &Entry) -> String {
        let map = &self.book.course.map;
        let id = |item: &str| item.to_owned();
        if let Ask::Paper { tasks } = &entry.ask {
            let block = entry.block.as_ref();
            let name = block
                .map(|(n, title)| format!(" {title} (block {n})"))
                .unwrap_or_default();
            let tasks = named(tasks, TASKS_NAMED, ", ", id);
            return format!("the whole paper in one sitting,{name}: {tasks}");
        }
        let own = map.title(&entry.item);
        let mut words = vec![match map.idea_of(&entry.item) {
            Some(idea) => format!("{} ({own}; a form of {})", entry.item, map.title(idea)),
            None => format!("{} ({own})", entry.item),
        }];
        let others = entry.tries().iter().filter(|item| **item != entry.item);
        let tries: Vec<String> = others.cloned().collect();
        if !tries.is_empty() {
            words.push(format!("trying {}", named(&tries, TASKS_NAMED, ", ", id)));
        }
        words.extend(
            entry
                .first_pass
                .then(|| "the first of its topic".to_owned()),
        );
        words.extend(likely_words(entry));
        words.extend(entry.block.as_ref().map(|(n, _)| format!("block {n}")));
        words.extend(entry.solved.then(|| self.solved_words(&entry.item)));
        words.extend(self.carried_words(entry));
        words.join(", ")
    }

    fn solved_words(&self, item: &str) -> String {
        let given = self
            .book
            .solutions()
            .filter(|(touch, _)| touch.home == item);
        let day = given.map(|(_, at)| at).max();
        let day = day.map(|at| format!(" {}", self.short_day(crate::study_day::local_day(at))));
        format!("solution given{}, never answered", day.unwrap_or_default())
    }

    fn line_words(&self, entries: &[Entry]) -> String {
        let written = written_openings(self.book);
        let task_for = |item: &str| {
            let task = written.iter().find(|task| task.asks(item))?;
            Some(&*task.reference)
        };
        let words = entries.iter().enumerate().map(|(at, entry)| {
            let words = if entry.is_check() {
                self.asked_words(entry, task_for(&entry.item))
            } else {
                self.new_words(entry)
            };
            format!("({}) {}: {words}", at + 1, entry.why())
        });
        let words = words.collect::<Vec<_>>().join("; ");
        let mut text = format!("Set these next, in this order: {words}.");
        if !self.untried.is_empty() {
            text.push_str(" The order gives every topic a first pass before any gets a second, then goes by the marks at stake on the test.");
        }
        let checks = || entries.iter().filter(|entry| entry.is_check());
        let is_form = |item: &String| self.book.course.map.idea_of(item).is_some();
        let unwritten = checks().any(|entry| task_for(&entry.item).is_none());
        let shaky = checks().any(|entry| !self.items[&*entry.item].rests_on.is_empty());
        for (when, words) in [
            (
                entries
                    .iter()
                    .any(|entry| matches!(entry.ask, Ask::Again(_))),
                " An \"again\" was missed: it comes back even when the learner wants no review checks.",
            ),
            (
                entries.iter().any(|entry| matches!(entry.ask, Ask::Due)),
                " A \"due\" was right last time: leave it out if they want no review checks.",
            ),
            (
                checks().next().is_some(),
                " Ask each again or due whole, with no method named, and in a structure the learner has not met (posed new_setting) unless the entry says how. If a larger task you set asks one whole, name it in that task's items and do not ask it alone.",
            ),
            (
                entries
                    .iter()
                    .any(|entry| entry.form().is_some() || entry.tries().iter().any(is_form)),
                " Record an answer in a named form on both the idea and the form, posed new_setting.",
            ),
            (
                shaky,
                " Where one rests on something shaky, check that first, or open it with a worked example.",
            ),
            (
                entries.iter().any(|entry| entry.solved),
                " A \"given\" comes only once everything before it has been asked.",
            ),
            (
                unwritten,
                " Before you pose a check with no task written, send its task and key in `opening`.",
            ),
        ] {
            if when {
                text.push_str(words);
            }
        }
        text
    }

    pub(crate) fn sitting_lines(&self) -> Vec<String> {
        let today = self.book.today;
        let name = |item: &str| self.book.course.map.named(item);
        let on_list = self.on_list().count();
        let due = self.on_list().filter(|plan| plan.due_on(today));
        let (left_out, due): (Vec<&ItemPlan>, Vec<&ItemPlan>) =
            due.partition(|plan| self.leaves_out(plan));
        let held_back: Vec<String> = due
            .iter()
            .filter(|plan| self.waits_for_the_untried(plan))
            .map(|plan| plan.item.to_owned())
            .collect();
        let entries = self.sitting();
        let mut lines = Vec::new();
        if on_list > 0 {
            lines.push(format!(
                "Ask-again list: {}, {} due.",
                many(on_list, "item"),
                due.len()
            ));
        }
        if !entries.is_empty() {
            lines.push(self.line_words(entries));
        }
        let pairs = entries.windows(2).filter(|pair| {
            pair.iter().all(Entry::is_check)
                && self.book.course.map.alike(&pair[0].item, &pair[1].item)
        });
        let pairs: Vec<String> = pairs
            .map(|pair| format!("{} and {}", name(&pair[0].item), name(&pair[1].item)))
            .collect();
        if !pairs.is_empty() {
            lines.push(format!(
                "Easily confused: after the second of a pair, have the learner say in a sentence what tells the two apart: {}.",
                pairs.join("; ")
            ));
        }
        if !self.untried.is_empty() {
            lines.push(format!(
                "Never tried: {} in scope. The notice with each later message names what is next in line.",
                untried_count(&self.untried)
            ));
        }
        if !self.solved.is_empty() {
            let solved: BTreeSet<&str> = self.solved.iter().map(Untried::to_set).collect();
            let solved: Vec<String> = solved.into_iter().map(str::to_owned).collect();
            lines.push(format!(
                "Solution given and never answered: {}. Not done and not mastered. Ask one again only when nothing else in the plan is left, or when the learner asks for it or asks what they are weak on.",
                named(&solved, TASKS_NAMED, ", ", name)
            ));
        }
        if !left_out.is_empty() {
            lines.push(format!(
                "They want no review checks, so {} right last time and due now {} left out of the line. Taking the wish back in `standing` brings them back.",
                many(left_out.len(), "item"),
                if left_out.len() == 1 { "is" } else { "are" }
            ));
        }
        if !held_back.is_empty() {
            lines.push(format!(
                "Right at least twice with no gap since, so left out of the line while anything is untried; ask one only inside a larger task: {}.",
                named(&held_back, TASKS_NAMED, ", ", name)
            ));
        }
        if on_list > 0 {
            lines.extend(evidence::errors_line(self.book));
        }
        lines
    }

    pub(crate) fn next_fact(&self, open: &[&str]) -> Option<String> {
        let line = &self.queue;
        if line.is_empty() && self.on_list().next().is_none() {
            return None;
        }
        let mut waiting = line
            .iter()
            .filter(|entry| !open.iter().any(|item| entry.asks(item)));
        let name = |entry: &Entry| match (entry.form(), &entry.ask, &entry.block) {
            (Some(form), ..) => match &form.inside {
                Some(task) => format!("{} as {} in {task}", entry.item, form.item),
                None => format!("{} as {}", entry.item, form.item),
            },
            (None, Ask::Paper { .. }, Some((n, title))) => {
                format!("the whole paper of block {n}, {title}")
            }
            _ => entry.item.clone(),
        };
        let next = waiting.by_ref().take(IN_LINE);
        let next: Vec<String> = next.map(|e| format!("{} {}", e.why(), name(e))).collect();
        let next = next.join(", then ");
        let checks = waiting.filter(|entry| entry.is_check()).count();
        let mut text = match (next.is_empty(), checks) {
            (true, _) => " Nothing is waiting in line.".to_owned(),
            (false, 0) => format!(" Next in line: {next}."),
            (false, _) => format!(" Next in line: {next}; {checks} more to come back."),
        };
        let sure_and_wrong = self.on_list().filter(|plan| plan.state.sure_wrong);
        let sure_and_wrong: Vec<&str> = sure_and_wrong.map(|plan| plan.item).take(4).collect();
        if !sure_and_wrong.is_empty() {
            let items = sure_and_wrong.join(", ");
            text.push_str(&format!(" Sure and wrong, no pass since: {items}."));
        }
        Some(text)
    }

    pub(crate) fn closing(&self) -> Option<Closing> {
        let today = self.book.today;
        let mut seen = BTreeSet::new();
        let mut answered = self.book.marks_by_time();
        answered.retain(|(answer, part)| {
            answer.day == today && part.mark != Mark::Blank && seen.insert(&part.home)
        });
        if answered.is_empty() {
            return None;
        }
        let name = |item: &str| {
            let title = self.book.course.map.item(item);
            title
                .map(|item| item.title.clone())
                .unwrap_or_else(|| item.to_owned())
        };
        let mut closing = Closing {
            today,
            ..Default::default()
        };
        let mut next: BTreeMap<NaiveDate, Vec<String>> = BTreeMap::new();
        let plans = answered
            .iter()
            .filter_map(|(_, part)| self.items.get(&*part.home));
        for plan in plans {
            if plan.state.passes.iter().any(|(day, _)| *day == today) {
                let list = if plan.settled {
                    &mut closing.proved
                } else {
                    &mut closing.earned
                };
                list.push(name(plan.item));
            }
            if plan.on_list() && !self.leaves_out(plan) && plan.due > today {
                next.entry(plan.due).or_default().push(name(plan.item));
            }
        }
        closing.next = next.into_iter().collect();
        if self.target.is_some() {
            let map = &self.book.course.map;
            let titles = |item: &String| full_title(map, item);
            let first = untried::first_tried_on(&self.askable, &untried::tried(self.book), today);
            let up_next = self.queue.iter().find(|entry| !entry.is_check());
            closing.first_tried = FirstTried {
                problems: first.iter().map(titles).collect(),
                left: self.untried.len() + self.solved.len(),
                up_next: up_next.map(|entry| titles(&entry.item)),
            };
        }
        Some(closing)
    }

    pub(crate) fn to_json(&self) -> Value {
        let (book, map) = (self.book, &self.book.course.map);
        let day = |day: NaiveDate| day.to_string();
        let row = |plan: &ItemPlan| {
            let wanted = plan.on_list() && !self.leaves_out(plan);
            let passes = plan.state.passes.iter();
            json!({
                "item": plan.item,
                "due": wanted.then(|| day(plan.due)),
                "due_now": plan.due_on(book.today) && wanted,
                "pass_days": passes.map(|(at, new)| json!({"day": day(*at), "new_setting": new})).collect::<Vec<_>>(),
                "settled": plan.settled,
                "status": self.status(plan),
                "recall_today": plan.recall_today,
            })
        };
        let queued = |entry: &Entry| {
            let plan = self.items.get(&*entry.item);
            let last = plan.and_then(|plan| plan.state.last.as_ref());
            json!({
                "item": entry.item,
                "title": full_title(map, &entry.item),
                "why": entry.why(),
                "form": entry.form().map(|form| &form.item),
                "asked_in": entry.form().and_then(|form| form.inside.as_ref()),
                "carries": entry.carries,
                "paper": entry.paper(),
                "block": entry.block.as_ref().map(|(n, title)| json!({"n": n, "title": title})),
                "last_day": last.map(|last| day(last.day)),
            })
        };
        let entries = self.sitting();
        json!({
            "today": day(book.today),
            "test_day": self.test_day.map(day),
            "sitting": {
                "queue": entries.iter().map(queued).collect::<Vec<_>>(),
                "waiting": self.queue.len() - entries.len(),
            },
            "untried": {"count": self.untried.len()},
            "items": self.items.values().map(row).collect::<Vec<_>>(),
        })
    }
}

impl ItemPlan<'_> {
    fn passes(&self) -> String {
        let days = self.state.passes.len();
        if self.settled {
            format!("settled, passes on {days} days")
        } else {
            format!("passes on {days} of {} days", self.needed)
        }
    }
}
