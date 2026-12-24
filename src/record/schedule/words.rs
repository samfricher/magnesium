use std::collections::BTreeMap;

use chrono::NaiveDate;
use serde_json::{Value, json};

use super::super::evidence;
use super::super::facts::written_openings;
use super::super::queue::{Entry, Why};
use super::super::turn::{Help, Mark, wire};
use super::super::untried::{self, Untried, full_title, idea_of, title};
use super::{
    ItemPlan, RETENTION_FOR_A_TEST, RETENTION_WITH_NO_TEST, Schedule, Sitting, order, pace,
};
use crate::closing::{Closing, FirstTried};
use crate::record::book::Unsure;

const LATER_NAMED: usize = 5;
const TASKS_NAMED: usize = 6;
const IN_LINE: usize = 2;
const RECHECK: &str = "asked again today because the test is close: a right answer now is practice, not a pass, and it is not asked again today";

fn counted(count: usize, one: &str) -> String {
    if count == 1 {
        format!("1 {one}")
    } else {
        format!("{count} {one}s")
    }
}

fn named(items: &[String], most: usize, name: impl Fn(&str) -> String) -> String {
    let mut names: Vec<String> = items.iter().take(most).map(|item| name(item)).collect();
    if items.len() > most {
        names.push(format!("and {} more", items.len() - most));
    }
    names.join(", ")
}

fn untried_count(untried: &[Untried]) -> String {
    let forms = untried.iter().filter(|one| one.kind == "form").count();
    let problems = counted(untried.len() - forms, "problem");
    match (forms, untried.len() - forms) {
        (0, _) => problems,
        (_, 0) => counted(forms, "form"),
        _ => format!("{} and {problems}", counted(forms, "form")),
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

fn thousandths(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

impl Schedule<'_> {
    fn title(&self, item: &str) -> String {
        self.book.view.named(item)
    }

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
            let names: Vec<String> = names.map(|one| self.title(one.item)).collect();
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
            wire(&last.mark),
            self.short_day(last.day)
        ));
        if last.slip {
            text.push_str(" (a slip)");
        }
        if last.help != Help::None {
            text.push_str(&format!(", with help ({})", wire(&last.help)));
        }
        if sure_wrong && !before {
            text.push_str(", said sure and got it wrong");
        }
        if let Some(broke) = &plan.broke {
            text.push_str(&format!(": {broke}"));
        }
        Some(text)
    }

    fn how_to_ask(&self, plan: &ItemPlan, untried_form: Option<&str>) -> Option<String> {
        let form = untried_form.map(|form| {
            let name = title(self.book.view, form);
            format!("in the form never tried, {form} ({name})")
        });
        let taught = plan.has_gap() || plan.last_was_a_gap();
        match (taught.then_some("as it was first taught"), form) {
            (Some(taught), Some(form)) => Some(format!("{taught}, then {form}")),
            (Some(taught), None) => Some(taught.into()),
            (None, None) if plan.form_of.is_some() => {
                Some("in this same form, with new values".into())
            }
            (None, form) => form,
        }
    }

    fn asked_words(&self, entry: &Entry, written: Option<&str>) -> String {
        let plan = &self.items[&*entry.item];
        let mut words = vec![self.title(&entry.item)];
        let asked = self.how_to_ask(plan, entry.form.as_deref());
        words.extend(asked.map(|how| match &entry.form_in {
            Some(task) => format!("{how}, which {task} asks"),
            None => how,
        }));
        words.extend(self.book.view.knowledge(&entry.item).map(str::to_owned));
        words.extend(written.map(|task| format!("its task and key are written as {task}")));
        words.extend(likely_words(entry));
        words.push(self.pass_words(plan));
        words.extend(plan.aside.then(|| "set aside last sitting".to_owned()));
        words.extend(plan.recheck.then(|| RECHECK.to_owned()));
        words.extend((!plan.rests_on.is_empty()).then(|| self.rests_on(&plan.rests_on)));
        words.extend(self.last_words(plan));
        words.join(", ")
    }

    fn new_words(&self, entry: &Entry) -> String {
        let view = self.book.view;
        let id = |item: &str| item.to_owned();
        if !entry.paper.is_empty() {
            let block = entry.block.as_ref();
            let name = block
                .map(|(n, title)| format!(" {title} (block {n})"))
                .unwrap_or_default();
            let tasks = named(&entry.paper, TASKS_NAMED, id);
            return format!("the whole paper in one sitting,{name}: {tasks}");
        }
        let own = title(view, &entry.item);
        let mut words = vec![match idea_of(view, &entry.item) {
            Some(idea) => format!("{} ({own}; a form of {})", entry.item, title(view, &idea)),
            None => format!("{} ({own})", entry.item),
        }];
        let others = entry.tries.iter().filter(|item| **item != entry.item);
        let tries: Vec<String> = others.cloned().collect();
        if !tries.is_empty() {
            words.push(format!("trying {}", named(&tries, TASKS_NAMED, id)));
        }
        words.extend(
            entry
                .first_pass
                .then(|| "the first of its topic".to_owned()),
        );
        words.extend(likely_words(entry));
        words.extend(entry.block.as_ref().map(|(n, _)| format!("block {n}")));
        for item in &entry.carries {
            let plan = &self.items[&**item];
            let last = self.last_words(plan).map(|last| format!(", {last}"));
            words.push(format!(
                "and inside it, {}, {} ({}{})",
                if plan.held() { "also due" } else { "again" },
                self.title(item),
                self.pass_words(plan),
                last.unwrap_or_default()
            ));
        }
        words.join(", ")
    }

    fn line_words(&self, sitting: &Sitting, checks_only: bool) -> String {
        let written = written_openings(self.book);
        let task_for = |item: &String| {
            let task = written.iter().find(|task| task.items.contains(item))?;
            Some(&*task.reference)
        };
        let one = |(at, entry): (usize, &Entry)| {
            let words = if entry.is_check() {
                self.asked_words(entry, task_for(&entry.item))
            } else {
                self.new_words(entry)
            };
            let number = match sitting.entries.len() {
                1 => String::new(),
                _ => format!("({}) ", at + 1),
            };
            match checks_only {
                true => format!("{number}{words}"),
                false => format!("{number}{}: {words}", entry.why.as_str()),
            }
        };
        let words: Vec<String> = sitting.entries.iter().enumerate().map(one).collect();
        let words = words.join("; ");
        let mut text = if checks_only {
            format!("Ask these, in this order: {words}.")
        } else if self.untried.is_empty() {
            format!("Set these next, in this order: {words}.")
        } else {
            let first = if self.queue.iter().any(|entry| !entry.likely.is_empty()) {
                "every question the test is expected to ask, and every topic,"
            } else {
                "every topic"
            };
            format!(
                "Set these next, in this order, which gives {first} a first pass before any gets a second and then goes by the marks at stake on the test: {words}."
            )
        };
        let has = |why: Why| !checks_only && sitting.entries.iter().any(|entry| entry.why == why);
        let mut say = |when: bool, words: &str| {
            if when {
                text.push_str(words);
            }
        };
        say(
            has(Why::Again),
            " An \"again\" was missed: it comes back even when the learner wants no review checks.",
        );
        say(
            has(Why::Held),
            " A \"due\" was right last time: leave it out if they want no review checks.",
        );
        let any = !sitting.checks.is_empty();
        say(
            any,
            if checks_only {
                " Ask each whole, with no method named, and in a structure the learner has not met (posed new_setting) unless the entry says how."
            } else {
                " Ask each again or due whole, with no method named, and in a structure the learner has not met (posed new_setting) unless the entry says how."
            },
        );
        let is_form = |item: &String| idea_of(self.book.view, item).is_some();
        let in_a_form = |entry: &Entry| entry.form.is_some() || entry.tries.iter().any(is_form);
        say(
            sitting.entries.iter().any(in_a_form),
            " Record an answer in a named form on both the idea and the form, posed new_setting.",
        );
        let mut checks = sitting.checks.iter();
        say(
            checks.any(|item| !self.items[&**item].rests_on.is_empty()),
            " Where one rests on something shaky, check that first, or open it with a worked example.",
        );
        say(
            any,
            " If a larger task you set asks one whole, name it in that task's items and do not ask it alone.",
        );
        let checks = sitting.checks.iter();
        let unwritten = checks.filter(|item| task_for(item).is_none()).count();
        say(
            unwritten > 0,
            if unwritten == sitting.checks.len() {
                " First send in `opening` the task and key of each one you will ask alone."
            } else {
                " Before you pose one with no task written, send its task and key in `opening`."
            },
        );
        text
    }

    pub(crate) fn sitting_lines(&self, checks_only: bool) -> Vec<String> {
        const ASK_NOTHING: &str = "Say so in a line, set no task and ask no question.";
        let on_list = self.on_list().count();
        if on_list == 0 && checks_only {
            return vec![format!(
                "Just the checks: nothing is on the ask-again list yet. {ASK_NOTHING}"
            )];
        }
        let sitting = self.sitting(checks_only);
        let Sitting {
            checks,
            carried,
            later,
            repeats,
            ..
        } = &sitting;
        let due = checks.len() + carried.len() + later.len() + repeats.len();
        if checks_only && due == 0 {
            let next = self
                .on_list()
                .map(|plan| plan.due)
                .min()
                .unwrap_or(self.book.today);
            let then = self.on_list().filter(|plan| plan.due == next);
            let names: Vec<String> = then.map(|plan| self.title(plan.item)).collect();
            return vec![format!(
                "Just the checks: none is due now. The next are due {}: {}. {ASK_NOTHING}",
                self.short_day(next),
                names.join(", ")
            )];
        }
        let name = |item: &str| self.title(item);
        let mut lines = Vec::new();
        if checks_only {
            lines.push(format!(
                "Just the checks: {due} due of {on_list} on the ask-again list. Teach nothing new and set no other task; after the last is answered or declined, send end_sitting."
            ));
        } else if on_list > 0 {
            lines.push(format!(
                "Ask-again list: {}, {due} due.",
                counted(on_list, "item")
            ));
        }
        if !sitting.entries.is_empty() {
            lines.push(self.line_words(&sitting, checks_only));
        }
        if !sitting.back_to_back.is_empty() {
            let pairs = sitting.back_to_back.iter();
            let pairs: Vec<String> = pairs
                .map(|(a, b)| format!("{} and {}", name(a), name(b)))
                .collect();
            lines.push(format!(
                "Easily confused: after the second of a pair, have the learner say in a sentence what tells the two apart: {}.",
                pairs.join("; ")
            ));
        }
        if !checks_only && !self.untried.is_empty() {
            lines.push(format!(
                "Never tried: {} in scope. The notice with each later message names what is next in line.",
                untried_count(&self.untried)
            ));
        }
        let left_out = self
            .due()
            .into_iter()
            .filter(|plan| self.leaves_out(plan))
            .count();
        if !checks_only && left_out > 0 {
            lines.push(format!(
                "They want no review checks, so {} right last time and due now {} left out of the line. Taking the wish back in `standing` brings them back.",
                counted(left_out, "item"),
                if left_out == 1 { "is" } else { "are" }
            ));
        }
        if !repeats.is_empty() {
            lines.push(format!(
                "Right at least twice with no gap since, so only inside a larger task while anything is untried: {}.",
                named(repeats, LATER_NAMED, name)
            ));
        }
        if !later.is_empty() {
            let head = if checks_only {
                "Also due, for another sitting"
            } else {
                "Also to come back, later in the line or inside a larger task"
            };
            lines.push(format!("{head}: {}.", named(later, LATER_NAMED, name)));
        }
        if on_list > 0 {
            lines.extend(evidence::errors_line(self.book));
        }
        lines
    }

    pub(crate) fn next_fact(&self, checks_only: bool, open: &[&str]) -> Option<String> {
        let line = self.line(checks_only);
        if line.is_empty() && self.on_list().next().is_none() {
            return None;
        }
        let mut waiting = line
            .iter()
            .filter(|entry| !open.iter().any(|item| entry.asks(item)));
        let name = |entry: &Entry| match (&entry.form, &entry.form_in, &entry.block) {
            (Some(form), Some(task), _) => format!("{} as {form} in {task}", entry.item),
            (Some(form), None, _) => format!("{} as {form}", entry.item),
            (None, _, Some((n, title))) if !entry.paper.is_empty() => {
                format!("the whole paper of block {n}, {title}")
            }
            _ => entry.item.clone(),
        };
        let next = waiting.by_ref().take(IN_LINE);
        let next: Vec<String> = next
            .map(|e| format!("{} {}", e.why.as_str(), name(e)))
            .collect();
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
        let mut answered: BTreeMap<&str, i64> = BTreeMap::new();
        for (answer, part) in self.book.marks() {
            if answer.day == today && part.mark != Mark::Blank {
                let first = answered.entry(&part.item).or_insert(answer.at);
                *first = answer.at.min(*first);
            }
        }
        let mut answered: Vec<(i64, &str)> =
            answered.into_iter().map(|(item, at)| (at, item)).collect();
        answered.sort_unstable();
        if answered.is_empty() {
            return None;
        }
        let name = |item: &str| {
            let title = self.book.view.items.get(item);
            title.cloned().unwrap_or_else(|| item.to_owned())
        };
        let mut closing = Closing {
            today,
            ..Default::default()
        };
        let mut next: BTreeMap<NaiveDate, Vec<String>> = BTreeMap::new();
        for plan in answered.iter().filter_map(|(_, item)| self.items.get(item)) {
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
        if let Some(askable) = &self.askable {
            let view = self.book.view;
            let titles = |item: &String| full_title(view, item);
            let first = untried::first_tried_on(askable, &untried::tried(self.book), today);
            let up_next = self.queue.iter().find(|entry| !entry.is_check());
            closing.first_tried = FirstTried {
                problems: first.iter().map(titles).collect(),
                left: self.untried.len(),
                up_next: up_next.map(|entry| titles(&entry.item)),
            };
        }
        Some(closing)
    }

    pub(crate) fn to_json(&self) -> Value {
        let (book, view, target) = (self.book, self.book.view, self.target);
        let titled = |item: &String| full_title(view, item);
        let day = |day: NaiveDate| day.to_string();
        let sitting = self.sitting(false);
        let mut ranked: Vec<&ItemPlan> = self.on_list().collect();
        ranked.sort_by(|a, b| order(a, b));
        ranked.sort_by_key(|plan| {
            let place = self.queue.iter().position(|entry| entry.asks(plan.item));
            (!plan.due_on(book.today), place.unwrap_or(usize::MAX))
        });
        let row = |plan: &ItemPlan| {
            let state = plan.state;
            let wanted = plan.on_list() && !self.leaves_out(plan);
            json!({
                "item": plan.item,
                "title": view.items.get(plan.item),
                "on_list": plan.on_list(),
                "due": wanted.then(|| day(plan.due)),
                "pass_days": state.passes.iter().map(|(at, new)| json!({"day": day(*at), "new_setting": new})).collect::<Vec<_>>(),
                "due_now": plan.due_on(book.today) && wanted,
                "left_out": self.leaves_out(plan),
                "settled": plan.settled,
                "needed": plan.needed,
                "slips": state.slips,
                "order": plan.why(),
                "repeat": plan.repeat,
                "last": state.last.as_ref().map(|last| json!({
                    "day": day(last.day),
                    "mark": last.mark,
                    "help": last.help,
                    "confidence": last.sure,
                    "error": last.slip.then_some("slip"),
                    "note": plan.broke,
                })),
                "status": self.status(plan),
                "certainty": plan.certainty,
                "forecast": {
                    "stability_days": plan.forecast.stability.map(thousandths),
                    "recall_today": plan.forecast.today.map(thousandths),
                    "recall_at_horizon": plan.forecast.then.map(thousandths),
                    "gain_from_a_check": thousandths(plan.forecast.gain),
                    "minutes": thousandths(plan.minutes),
                },
                "credit": plan.credit.as_ref().map(|credit| json!({"from": credit.by, "links": credit.links, "days": credit.days})),
                "foundation_risk": plan.rests_on.iter().map(|one| one.item).collect::<Vec<_>>(),
                "confusable_with": plan.confusable,
            })
        };
        let queued = |entry: &Entry| {
            let last = self
                .items
                .get(&*entry.item)
                .and_then(|plan| plan.state.last.as_ref());
            json!({
                "item": entry.item,
                "title": titled(&entry.item),
                "why": entry.why.as_str(),
                "asked_as": entry.form,
                "asked_in": entry.form_in,
                "tries": entry.tries,
                "carries": entry.carries,
                "paper": entry.paper,
                "first_of_topic": entry.first_pass,
                "likely": entry.likely,
                "block": entry.block.as_ref().map(|(n, title)| json!({"n": n, "title": title})),
                "last_day": last.map(|last| day(last.day)),
                "minutes": thousandths(entry.minutes),
            })
        };
        let entries = &sitting.entries;
        let forms = entries
            .iter()
            .filter_map(|entry| Some((&entry.item, entry.form.as_ref()?)));
        let untried = entries.iter().filter(|entry| !entry.is_check());
        json!({
            "today": day(book.today),
            "test_day": self.test_day.map(day),
            "spacing": {
                "model": "FSRS-6",
                "retention_for_a_test": RETENTION_FOR_A_TEST,
                "retention_with_no_test": RETENTION_WITH_NO_TEST,
            },
            "pace_minutes": pace(book),
            "minutes_a_check": (self.costs.check * 10.0).round() / 10.0,
            "sitting": {
                "begins": book.since == book.now,
                "minutes": sitting.minutes,
                "from": sitting.minutes_from,
                "queue": entries.iter().map(queued).collect::<Vec<_>>(),
                "checks": sitting.checks,
                "back_to_back": sitting.back_to_back,
                "carried": sitting.carried.iter().map(|(item, by)| json!({"item": item, "by": by})).collect::<Vec<_>>(),
                "later": sitting.later,
                "repeats": sitting.repeats,
                "asked_as": forms.collect::<BTreeMap<_, _>>(),
                "next_untried": untried.map(|entry| json!({"item": entry.item, "title": titled(&entry.item)})).collect::<Vec<_>>(),
            },
            "line": self.queue.iter().map(|entry| json!({"item": entry.item, "why": entry.why.as_str(), "carries": entry.carries})).collect::<Vec<_>>(),
            "untried": {
                "count": self.untried.len(),
                "items": self.untried.iter().map(|one| json!({
                    "item": one.item,
                    "title": titled(&one.item),
                    "kind": one.kind,
                    "set_by": one.by,
                    "block": one.block.as_ref().map(|(n, _)| n),
                    "share": target.and_then(|target| target.shares.get(&one.item)),
                    "topic": target.and_then(|target| target.topics.get(&one.item)),
                })).collect::<Vec<_>>(),
            },
            "unchecked": self.unchecked().map(|unchecked| json!({
                "never_passed": unchecked.never_passed,
                "fit": unchecked.fit,
                "cannot": unchecked.cannot.iter().map(|item| json!({"item": item, "title": view.items.get(item)})).collect::<Vec<_>>(),
            })),
            "ranked": ranked.into_iter().map(row).collect::<Vec<_>>(),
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

fn strings<'a>(list: &'a Value, keys: &[&str]) -> Vec<&'a str> {
    let list = list.as_array().into_iter().flatten();
    let name = |row: &'a Value| {
        row.as_str()
            .or_else(|| keys.iter().find_map(|key| row[*key].as_str()))
    };
    list.filter_map(name).collect()
}

pub(crate) fn text(value: &Value) -> String {
    let sitting = &value["sitting"];
    if value["items"][0].is_null() && sitting["later"][0].is_null() {
        return "Nothing is due: no answer has joined this list yet. `magnesium attempts` shows every mark, older ones too.".into();
    }
    let mut out = format!(
        "Today {}. Test day: {}.\n",
        value["today"].as_str().unwrap_or(""),
        value["test_day"].as_str().unwrap_or("none"),
    );
    let names = strings(&sitting["queue"], &["title", "item"]);
    let whys = strings(&sitting["queue"], &["why"]);
    let line: Vec<String> = whys
        .iter()
        .zip(names)
        .map(|(why, name)| format!("{why} {name}"))
        .collect();
    for (label, list) in [
        ("Next in line", line.join("; ")),
        (
            "Not this sitting",
            strings(&sitting["later"], &[]).join(", "),
        ),
        (
            "Held back while something is untried",
            strings(&sitting["repeats"], &[]).join(", "),
        ),
    ] {
        let stop = if label == "Next in line" { "." } else { "" };
        if !list.is_empty() {
            out.push_str(&format!("{label}: {list}{stop}\n"));
        }
    }
    if value["untried"]["count"] != 0 {
        out.push_str(&format!("Never tried: {}.\n", value["untried"]["count"]));
    }
    let unchecked = &value["unchecked"];
    if !unchecked.is_null() {
        let cannot = strings(&unchecked["cannot"], &["title", "item"]);
        out.push_str(&format!(
            "Never passed: {}. Before the test {} can be checked, so {} cannot: {}.\n",
            unchecked["never_passed"],
            unchecked["fit"],
            cannot.len(),
            cannot.join(", ")
        ));
    }
    out.push_str("The list in the order it is asked; a star marks what is due now:\n");
    for row in value["ranked"].as_array().into_iter().flatten() {
        out.push_str(&format!(
            "  {} {}  {}  {}\n",
            if row["due_now"] == true { "*" } else { " " },
            row["item"].as_str().unwrap_or(""),
            row["order"].as_str().unwrap_or(""),
            row["status"].as_str().unwrap_or("")
        ));
    }
    out
}
