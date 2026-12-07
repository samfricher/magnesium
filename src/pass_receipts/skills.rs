use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use chrono::NaiveDate;
use rusqlite::{Connection, OptionalExtension};
use serde_json::{Value, json};

use crate::digest::gap_log_file;
use crate::learner::label_key;
use crate::learner::practice::{Effect, EventKind, Origin, PASSES_TO_CLOSE, local_day, plans};
use crate::learner::store::LearnerStore;
use crate::practice::{Item, snapshot};
use crate::readings::{PlanInputs, TagReading, load_attempts, load_imported, read_plan};
use crate::workspace::{Workspace, reject_symlink_components};

#[derive(Clone, Debug)]
struct Answer {
    attempt_id: String,
    key: String,
    label: String,
    day: NaiveDate,
    clean: bool,
    miss: bool,
}

fn load_answers(conn: &Connection) -> rusqlite::Result<Vec<Answer>> {
    let mut statement = conn.prepare(
        "SELECT label_key, label, mark, help, cold, slow, answered_at_ms, attempt_id
         FROM attempts ORDER BY answered_at_ms, attempt_no",
    )?;
    statement
        .query_map([], |r| {
            let mark: String = r.get(2)?;
            let alone = r.get::<_, String>(3)? == "none";
            let cold: bool = r.get(4)?;
            let slow: bool = r.get(5)?;
            Ok(Answer {
                attempt_id: r.get(7)?,
                key: r.get(0)?,
                label: r.get(1)?,
                day: local_day(r.get(6)?),
                clean: mark == "right" && alone && cold && !slow,
                miss: mark == "wrong" || mark == "partly",
            })
        })?
        .collect()
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Skill {
    name: String,
    passes: i64,
    earlier_passes: i64,
    best_passes: i64,
    reading: Option<&'static str>,
    why: String,
    due: bool,
    next_on: Option<NaiveDate>,
    last_pass_on: Option<NaiveDate>,
    restarted_on: Option<NaiveDate>,
    needs_repair: bool,
    what_went_wrong: String,
    rows: Vec<String>,
    quick_check: bool,
    passed_by: Vec<Option<String>>,
    last_answer: Option<String>,
    passes_before_today: i64,
}

impl Skill {
    fn proven(&self) -> bool {
        self.passes >= PASSES_TO_CLOSE
    }

    fn to_json(&self) -> Value {
        let day = |day: Option<NaiveDate>| day.map(|day| day.to_string());
        json!({
            "skill": self.name,
            "passes": self.passes,
            "earlier_passes": self.earlier_passes,
            "best_passes": self.best_passes,
            "proven": self.proven(),
            "reading": self.reading,
            "why": self.why,
            "due": self.due,
            "next_on": day(self.next_on),
            "last_pass_on": day(self.last_pass_on),
            "restarted_on": day(self.restarted_on),
            "needs_repair": self.needs_repair,
            "what_went_wrong": self.what_went_wrong,
            "rows": self.rows,
            "quick_check": self.quick_check,
            "passed_by": self.passed_by,
            "last_answer": self.last_answer,
            "passes_before_today": self.passes_before_today,
        })
    }
}

fn item_history(item: &Item) -> (i64, Option<NaiveDate>, Option<NaiveDate>) {
    let day_of = |event_no: i64| {
        item.facts
            .events
            .iter()
            .find(|event| event.event_no == event_no)
            .map(|event| event.day)
    };
    let mut running = item.facts.base_passes.clamp(0, PASSES_TO_CLOSE);
    let mut earlier = 0;
    let mut restarted_on = None;
    let mut last_pass_on = item.facts.base_last_pass_on;
    for (event_no, effect) in &item.state.effects {
        match effect {
            Effect::Passed | Effect::Closed => {
                running += 1;
                last_pass_on = day_of(*event_no).or(last_pass_on);
            }
            Effect::Failed | Effect::Restarted => {
                earlier = running;
                running = 0;
                restarted_on = day_of(*event_no);
            }
            Effect::Made => running = 0,
            _ => {}
        }
    }
    (
        earlier.clamp(0, PASSES_TO_CLOSE),
        restarted_on,
        last_pass_on,
    )
}

fn item_passed_by(item: &Item) -> Vec<Option<String>> {
    let attempt_of = |event_no: i64| {
        item.facts
            .events
            .iter()
            .find(|event| event.event_no == event_no)
            .and_then(|event| event.attempt.as_ref())
            .map(|attempt| attempt.attempt_id.clone())
    };
    let base = item.facts.base_passes.clamp(0, PASSES_TO_CLOSE) as usize;
    let mut by: Vec<Option<String>> = vec![None; base];
    for (event_no, effect) in &item.state.effects {
        match effect {
            Effect::Passed | Effect::Closed => by.push(attempt_of(*event_no)),
            Effect::Failed | Effect::Restarted | Effect::Made => by.clear(),
            _ => {}
        }
    }
    let passes = item.state.passes.clamp(0, PASSES_TO_CLOSE) as usize;
    by.truncate(passes);
    while by.len() < passes {
        by.insert(0, None);
    }
    by
}

fn most_passes_held(items: &[&Item]) -> i64 {
    let mut steps: Vec<(NaiveDate, i64, usize, i64)> = Vec::new();
    for (index, item) in items.iter().enumerate() {
        let day_of = |event_no: i64| {
            item.facts
                .events
                .iter()
                .find(|event| event.event_no == event_no)
                .map_or(item.facts.logged_on, |event| event.day)
        };
        let first_day = item
            .facts
            .events
            .first()
            .map_or(item.facts.logged_on, |event| event.day);
        steps.push((first_day, i64::MIN, index, item.facts.base_passes));
        for (event_no, passes) in &item.state.passes_after {
            steps.push((day_of(*event_no), *event_no, index, *passes));
        }
    }
    steps.sort_by_key(|(day, event_no, _, _)| (*day, *event_no));
    let mut held: Vec<Option<i64>> = vec![None; items.len()];
    let mut most = 0;
    for (_, _, index, passes) in steps {
        held[index] = Some(passes.clamp(0, PASSES_TO_CLOSE));
        let fewest = held.iter().flatten().min().copied().unwrap_or(0);
        most = most.max(fewest);
    }
    most
}

fn from_items(name: &str, items: &[&Item], before: &[&Answer], today: NaiveDate) -> Skill {
    let weakest = items
        .iter()
        .min_by_key(|item| item.state.passes)
        .expect("a skill built from items has one");
    let (earlier_passes, restarted_on, last_pass_on) = item_history(weakest);
    let open = || items.iter().filter(|item| !item.state.closed());
    let what_went_wrong = items
        .iter()
        .map(|item| item.facts.what_went_wrong.trim())
        .find(|text| !text.is_empty())
        .map(str::to_owned)
        .or_else(|| {
            items
                .iter()
                .find_map(|item| item.state.misses.last().cloned())
        })
        .unwrap_or_default();
    Skill {
        name: name.to_owned(),
        passes: weakest.state.passes.clamp(0, PASSES_TO_CLOSE),
        earlier_passes: if weakest.state.passes == 0 {
            earlier_passes
        } else {
            0
        },
        due: items.iter().any(|item| item.state.due_on(today)),
        next_on: open().filter_map(|item| item.state.next_on).min(),
        last_pass_on,
        restarted_on: restarted_on.filter(|_| weakest.state.passes == 0),
        needs_repair: open().any(|item| {
            item.facts.origin == Origin::Paper
                && item.state.passes == 0
                && item.state.next_on.is_none()
        }),
        what_went_wrong,
        rows: items
            .iter()
            .filter(|item| item.facts.origin == Origin::Paper)
            .map(|item| item.name())
            .collect(),
        quick_check: items.iter().any(|item| item.facts.origin == Origin::Chat),
        passed_by: item_passed_by(weakest),
        best_passes: most_passes_held(items)
            .max(from_answers(name, before).best_passes)
            .max(weakest.state.passes.clamp(0, PASSES_TO_CLOSE)),
        ..Skill::default()
    }
}

fn from_answers(name: &str, answers: &[&Answer]) -> Skill {
    let mut days: BTreeSet<NaiveDate> = BTreeSet::new();
    let mut passed_by: Vec<Option<String>> = Vec::new();
    let mut earlier = 0;
    let mut most = 0;
    let mut restarted_on = None;
    for answer in answers {
        if answer.miss {
            earlier = days.len().min(PASSES_TO_CLOSE as usize) as i64;
            restarted_on = Some(answer.day);
            days.clear();
            passed_by.clear();
        } else if answer.clean {
            if days.insert(answer.day) && passed_by.len() < PASSES_TO_CLOSE as usize {
                passed_by.push(Some(answer.attempt_id.clone()));
            }
            most = most.max(days.len().min(PASSES_TO_CLOSE as usize) as i64);
        }
    }
    let passes = days.len().min(PASSES_TO_CLOSE as usize) as i64;
    Skill {
        name: name.to_owned(),
        passes,
        best_passes: most,
        earlier_passes: if passes == 0 { earlier } else { 0 },
        last_pass_on: days.last().copied(),
        restarted_on: restarted_on.filter(|_| passes == 0),
        passed_by,
        ..Skill::default()
    }
}

fn with_next_pass(
    mut skill: Skill,
    answered_on: Option<NaiveDate>,
    has_items: bool,
    today: NaiveDate,
) -> Skill {
    let after_answer = answered_on.and_then(|day| day.succ_opt());
    if skill.proven() {
        skill.next_on = None;
        skill.due = false;
    } else if has_items {
        skill.next_on = skill
            .next_on
            .map(|on| after_answer.map_or(on, |after| on.max(after)));
        skill.due = skill.due && skill.next_on.is_some_and(|on| on <= today);
    } else {
        skill.next_on = after_answer.map(|after| after.max(today));
    }
    skill
}

fn passes_when_today_began(items: &[&Item], own: &[&Answer], today: NaiveDate) -> i64 {
    let held = items.iter().filter_map(|item| {
        let day_of = |event_no: i64| {
            item.facts
                .events
                .iter()
                .find(|event| event.event_no == event_no)
                .map_or(item.facts.logged_on, |event| event.day)
        };
        let first_day = item
            .facts
            .events
            .first()
            .map_or(item.facts.logged_on, |event| event.day);
        (first_day < today).then(|| {
            item.state
                .passes_after
                .iter()
                .filter(|(event_no, _)| day_of(*event_no) < today)
                .map(|(_, passes)| *passes)
                .next_back()
                .unwrap_or(item.facts.base_passes)
                .clamp(0, PASSES_TO_CLOSE)
        })
    });
    held.min().unwrap_or_else(|| {
        let before: Vec<&Answer> = own.iter().copied().filter(|a| a.day < today).collect();
        from_answers("", &before).passes
    })
}

fn skill_of(name: &str, key: &str, items: &[&Item], answers: &[Answer], today: NaiveDate) -> Skill {
    let own: Vec<&Answer> = answers.iter().filter(|a| a.key == key).collect();
    let last_answer = own.last().map(|answer| answer.attempt_id.clone());
    let answered_on = own.iter().map(|answer| answer.day).max();
    let passes_before_today = passes_when_today_began(items, &own, today);
    if items.is_empty() {
        let skill = Skill {
            last_answer,
            passes_before_today,
            ..from_answers(name, &own)
        };
        return with_next_pass(skill, answered_on, false, today);
    }
    let made_by: BTreeSet<&str> = items
        .iter()
        .flat_map(|item| &item.facts.events)
        .filter(|event| event.kind == EventKind::Made)
        .filter_map(|event| event.attempt.as_ref())
        .map(|attempt| attempt.attempt_id.as_str())
        .collect();
    let before = own
        .iter()
        .position(|answer| made_by.contains(answer.attempt_id.as_str()))
        .map_or(&own[..0], |first| &own[..first]);
    let skill = Skill {
        last_answer,
        passes_before_today,
        ..from_items(name, items, before, today)
    };
    with_next_pass(skill, answered_on, true, today)
}

struct Record<'a> {
    root: &'a Path,
    today: NaiveDate,
    items: &'a [Item],
    answers: &'a [Answer],
}

fn plan_skills(conn: &Connection, record: &Record<'_>, plan: &str) -> Option<Vec<(String, Skill)>> {
    let taken: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM gap_logs WHERE plan=?1)",
            [plan],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten()
        .unwrap_or(false);
    let on_disk = std::fs::symlink_metadata(record.root.join(gap_log_file(plan))).is_ok();
    if !taken && on_disk {
        return None;
    }
    let attempts = load_attempts(conn).ok()?;
    let imported = load_imported(conn).ok()?;
    let scoped = crate::course_map::scoped_ids(record.root, plan);
    let readings: Vec<TagReading> = read_plan(&PlanInputs {
        plan,
        scoped: &scoped,
        items: record.items,
        attempts: &attempts,
        imported: &imported,
    });
    Some(
        readings
            .into_iter()
            .map(|reading| {
                let key = label_key(&reading.tag);
                let own: Vec<&Item> = record
                    .items
                    .iter()
                    .filter(|item| label_key(&item.facts.label) == key)
                    .filter(|item| match item.facts.origin {
                        Origin::Paper => item.facts.plan.as_deref() == Some(plan),
                        Origin::Chat => true,
                    })
                    .collect();
                let mut skill = skill_of(&reading.tag, &key, &own, record.answers, record.today);
                skill.reading = Some(reading.reading.as_str());
                skill.why = reading.why;
                (key, skill)
            })
            .collect(),
    )
}

fn other_skills(record: &Record<'_>, in_a_plan: &BTreeSet<String>) -> Vec<Skill> {
    let mut names: Vec<(String, String)> = Vec::new();
    let mut seen: BTreeSet<String> = in_a_plan.clone();
    let mut add = |label: &str| {
        let key = label_key(label);
        if seen.insert(key.clone()) {
            names.push((key, label.to_owned()));
        }
    };
    for item in record.items {
        if item.facts.origin == Origin::Chat || item.facts.plan.is_none() {
            add(&item.facts.label);
        }
    }
    for answer in record.answers {
        add(&answer.label);
    }
    names
        .into_iter()
        .map(|(key, name)| {
            let own: Vec<&Item> = record
                .items
                .iter()
                .filter(|item| label_key(&item.facts.label) == key)
                .filter(|item| item.facts.origin == Origin::Chat || item.facts.plan.is_none())
                .collect();
            skill_of(&name, &key, &own, record.answers, record.today)
        })
        .collect()
}

pub(crate) fn of(workspace: &Workspace, now_ms: i64) -> Result<Value, String> {
    let today = local_day(now_ms);
    let id = workspace.id().map_err(|e| e.to_string())?;
    reject_symlink_components(&workspace.store_path(), workspace.control())
        .map_err(|e| e.to_string())?;
    if workspace.upgrade_needed()? {
        return Ok(json!({}));
    }
    let store = LearnerStore::open(&workspace.store_path(), &id).map_err(|e| e.to_string())?;
    let snapshot_of = store
        .conn
        .unchecked_transaction()
        .map_err(|e| e.to_string())?;
    let items = snapshot(&snapshot_of, workspace.root())?;
    let answers = load_answers(&snapshot_of).map_err(|e| e.to_string())?;
    let record = Record {
        root: workspace.root(),
        today,
        items: &items,
        answers: &answers,
    };
    let mut in_a_plan: BTreeSet<String> = BTreeSet::new();
    let mut by_plan: BTreeMap<String, Vec<Skill>> = BTreeMap::new();
    for plan in plans(workspace.root()) {
        let skills = plan_skills(&snapshot_of, &record, &plan)
            .unwrap_or_default()
            .into_iter()
            .map(|(key, skill)| {
                in_a_plan.insert(key);
                skill
            })
            .collect();
        by_plan.insert(plan, skills);
    }
    let other = other_skills(&record, &in_a_plan);
    let passing: Vec<Value> = by_plan
        .values()
        .flatten()
        .chain(&other)
        .map(Skill::to_json)
        .collect();
    let receipts = super::of(&snapshot_of, &items, &super::passing_answers(&passing));
    drop(snapshot_of);
    Ok(json!({
        "plans": by_plan
            .iter()
            .map(|(plan, skills)| json!({
                "plan": plan,
                "skills": skills.iter().map(Skill::to_json).collect::<Vec<_>>(),
            }))
            .collect::<Vec<_>>(),
        "other": {"skills": other.iter().map(Skill::to_json).collect::<Vec<_>>()},
        "pass_receipts": receipts,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(text: &str) -> NaiveDate {
        NaiveDate::parse_from_str(text, "%Y-%m-%d").unwrap()
    }

    fn answer(on: &str, mark: &str) -> Answer {
        Answer {
            attempt_id: format!("{on}-{mark}"),
            key: "units".into(),
            label: "units".into(),
            day: day(on),
            clean: mark == "clean",
            miss: mark == "wrong" || mark == "partly",
        }
    }

    fn skill(answers: &[Answer]) -> Skill {
        from_answers("units", &answers.iter().collect::<Vec<_>>())
    }

    #[test]
    fn a_skill_never_got_wrong_earns_a_pass_for_each_day_with_a_clean_answer() {
        let one = skill(&[answer("2026-11-02", "clean")]);
        assert_eq!((one.passes, one.proven()), (1, false));
        assert_eq!(one.last_pass_on, Some(day("2026-11-02")));

        let same_day = skill(&[answer("2026-11-02", "clean"), answer("2026-11-02", "clean")]);
        assert_eq!(same_day.passes, 1);

        let proven = skill(&[
            answer("2026-11-02", "clean"),
            answer("2026-11-05", "clean"),
            answer("2026-11-09", "clean"),
            answer("2026-11-12", "clean"),
        ]);
        assert_eq!((proven.passes, proven.proven()), (3, true));
    }

    #[test]
    fn an_answer_with_help_or_not_cold_is_no_pass_and_a_miss_starts_the_passes_again() {
        let helped = skill(&[answer("2026-11-02", "helped")]);
        assert_eq!(helped.passes, 0);
        assert_eq!(helped.restarted_on, None);

        let missed = skill(&[
            answer("2026-11-02", "clean"),
            answer("2026-11-05", "clean"),
            answer("2026-11-08", "partly"),
        ]);
        assert_eq!((missed.passes, missed.earlier_passes), (0, 2));
        assert_eq!(missed.restarted_on, Some(day("2026-11-08")));

        let back = skill(&[
            answer("2026-11-02", "clean"),
            answer("2026-11-08", "wrong"),
            answer("2026-11-09", "clean"),
        ]);
        assert_eq!((back.passes, back.earlier_passes), (1, 0));
        assert_eq!(back.restarted_on, None);
    }

    #[test]
    fn a_skill_names_the_answer_that_earned_each_pass_it_holds() {
        let mut second_same_day = answer("2026-11-02", "clean");
        second_same_day.attempt_id = "later the same day".into();
        let held = skill(&[
            answer("2026-11-02", "clean"),
            second_same_day,
            answer("2026-11-04", "clean"),
        ]);
        assert_eq!(
            held.passed_by,
            [
                Some("2026-11-02-clean".to_owned()),
                Some("2026-11-04-clean".to_owned())
            ]
        );
        let missed = skill(&[
            answer("2026-11-02", "clean"),
            answer("2026-11-03", "wrong"),
            answer("2026-11-05", "clean"),
        ]);
        assert_eq!(missed.passed_by, [Some("2026-11-05-clean".to_owned())]);
        let answers = [
            answer("2026-11-02", "clean"),
            answer("2026-11-03", "helped"),
        ];
        let of = skill_of("units", "units", &[], &answers, day("2026-11-03"));
        assert_eq!(of.last_answer.as_deref(), Some("2026-11-03-helped"));

        let item = check("2026-11-02", &[("2026-11-03", true), ("2026-11-06", true)]);
        let checked = from_items("units", &[&item], &[], day("2026-11-06"));
        assert_eq!(checked.passes, 2);
        assert_eq!(
            checked.passed_by,
            [Some("a2".to_owned()), Some("a3".to_owned())]
        );
        let failed = check("2026-11-02", &[("2026-11-03", true), ("2026-11-06", false)]);
        let failed = from_items("units", &[&failed], &[], day("2026-11-06"));
        assert!(failed.passed_by.is_empty(), "{:?}", failed.passed_by);
    }

    fn check(made_on: &str, answers: &[(&str, bool)]) -> Item {
        use crate::learner::FirstTry;
        use crate::learner::practice::{AttemptFacts, EventKind, ItemEvent, ItemFacts, derive};
        let attempt = |id: String, right: bool| AttemptFacts {
            attempt_id: id,
            mark: if right {
                FirstTry::Right
            } else {
                FirstTry::Wrong
            },
            help: crate::learner::AttemptHelp::None,
            cold: true,
            slow: false,
            confidence: None,
            paper: None,
            paper_question: None,
            description: String::new(),
        };
        let mut events = vec![ItemEvent {
            event_no: 1,
            kind: EventKind::Made,
            day: day(made_on),
            attempt: Some(attempt(format!("{made_on}-wrong"), false)),
        }];
        for (n, (on, right)) in answers.iter().enumerate() {
            let no = i64::try_from(n).unwrap() + 2;
            events.push(ItemEvent {
                event_no: no,
                kind: EventKind::Attempt,
                day: day(on),
                attempt: Some(attempt(format!("a{no}"), *right)),
            });
        }
        let facts = ItemFacts {
            item_id: "q".into(),
            origin: Origin::Chat,
            label: "units".into(),
            plan: None,
            row_no: None,
            paper: None,
            paper_question: None,
            logged_on: day(made_on),
            gap_type: None,
            what_went_wrong: String::new(),
            repair: String::new(),
            confidence: None,
            next_question: None,
            answer_key: None,
            dropped: None,
            base_passes: 0,
            base_next_on: None,
            base_last_pass_on: None,
            base_history: String::new(),
            base_misses: Vec::new(),
            created_at_ms: 0,
            events,
        };
        let state = derive(&facts, None);
        Item { facts, state }
    }

    #[test]
    fn a_pass_today_is_seen_when_the_skills_tied_items_got_there_on_different_days() {
        let x = check("2026-11-02", &[("2026-11-03", true)]);
        let mut y = check("2026-11-10", &[("2026-11-16", true)]);
        y.facts.item_id = "q2".into();
        for event in &mut y.facts.events {
            event.event_no += 10;
        }
        y.state = crate::learner::practice::derive(&y.facts, None);
        let today = day("2026-11-16");
        for items in [[&x, &y], [&y, &x]] {
            let skill = skill_of("units", "units", &items, &[], today);
            assert_eq!((skill.passes, skill.passes_before_today), (1, 0));
        }
        let skill = skill_of("units", "units", &[&x, &y], &[], day("2026-11-17"));
        assert_eq!((skill.passes, skill.passes_before_today), (1, 1));
        let mut z = check("2026-11-16", &[]);
        z.facts.item_id = "q3".into();
        for event in &mut z.facts.events {
            event.event_no += 20;
        }
        z.state = crate::learner::practice::derive(&z.facts, None);
        let skill = skill_of("units", "units", &[&x, &z], &[], today);
        assert_eq!((skill.passes, skill.passes_before_today), (0, 1));
    }

    #[test]
    fn a_skill_with_no_item_counts_its_clean_days_before_today() {
        let answers = [answer("2026-11-02", "clean"), answer("2026-11-16", "clean")];
        let skill = skill_of("units", "units", &[], &answers, day("2026-11-16"));
        assert_eq!((skill.passes, skill.passes_before_today), (2, 1));
    }

    fn next_pass(items: &[&Item], answers: &[Answer], today: &str) -> (Option<NaiveDate>, bool) {
        let skill = skill_of("units", "units", items, answers, day(today));
        (skill.next_on, skill.due)
    }

    #[test]
    fn a_skill_never_got_wrong_can_pass_again_from_the_day_after_its_last_answer() {
        let today = [answer("2026-11-16", "clean")];
        assert_eq!(
            next_pass(&[], &today, "2026-11-16"),
            (Some(day("2026-11-17")), false)
        );
        let yesterday = [answer("2026-11-15", "clean")];
        assert_eq!(
            next_pass(&[], &yesterday, "2026-11-16"),
            (Some(day("2026-11-16")), false)
        );
        let last_week = [answer("2026-11-09", "clean")];
        assert_eq!(
            next_pass(&[], &last_week, "2026-11-16"),
            (Some(day("2026-11-16")), false)
        );
        for mark in ["wrong", "helped", "declined"] {
            let answers = [answer("2026-11-12", "clean"), answer("2026-11-16", mark)];
            assert_eq!(
                next_pass(&[], &answers, "2026-11-16"),
                (Some(day("2026-11-17")), false),
                "{mark}"
            );
        }
        let proven = [
            answer("2026-11-02", "clean"),
            answer("2026-11-05", "clean"),
            answer("2026-11-09", "clean"),
        ];
        assert_eq!(next_pass(&[], &proven, "2026-11-16"), (None, false));
        assert_eq!(next_pass(&[], &[], "2026-11-16"), (None, false));
    }

    #[test]
    fn a_skill_with_a_check_waits_for_its_day_and_for_a_day_after_its_last_answer() {
        let made = check("2026-11-02", &[]);
        let miss = [answer("2026-11-02", "wrong")];
        assert_eq!(
            next_pass(&[&made], &miss, "2026-11-02"),
            (Some(day("2026-11-03")), false)
        );
        assert_eq!(
            next_pass(&[&made], &miss, "2026-11-05"),
            (Some(day("2026-11-03")), true)
        );
        let once = check("2026-11-02", &[("2026-11-03", true)]);
        let answers = [answer("2026-11-02", "wrong"), answer("2026-11-03", "clean")];
        assert_eq!(
            next_pass(&[&once], &answers, "2026-11-03"),
            (Some(day("2026-11-06")), false)
        );
        let helped = [
            answer("2026-11-02", "wrong"),
            answer("2026-11-05", "helped"),
        ];
        assert_eq!(
            next_pass(&[&made], &helped, "2026-11-05"),
            (Some(day("2026-11-06")), false)
        );
        let closed = check(
            "2026-11-02",
            &[
                ("2026-11-03", true),
                ("2026-11-06", true),
                ("2026-11-13", true),
            ],
        );
        assert_eq!(next_pass(&[&closed], &miss, "2026-11-16"), (None, false));
    }
}
