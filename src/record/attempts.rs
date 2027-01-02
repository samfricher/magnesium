use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use super::book::{Answer, Book, Part, Task};
use super::schedule::{Schedule, current_target, pass_days};
use super::turn::{Mark, Outcome};
use crate::attempts::local_time;
use crate::course_map::Map;
use crate::pass_receipts::{Miss, receipt};

fn title<'a>(map: &'a Map, part: &'a Part) -> &'a String {
    let named = |id| map.item(id).map(|item| &item.title);
    named(&part.item)
        .or_else(|| named(&part.home))
        .unwrap_or(&part.item)
}

fn mark_of(part: &Part) -> Mark {
    match part.mark {
        Mark::Blank => Mark::Wrong,
        mark => mark,
    }
}

fn paper(answer: &Answer) -> Option<&String> {
    answer.test.as_ref().filter(|_| answer.is_test())
}

pub(super) fn papers_sat<'a>(book: &'a Book) -> BTreeSet<&'a String> {
    book.marks()
        .filter_map(|(answer, _)| paper(answer))
        .collect()
}

fn row(map: &Map, answer: &Answer, part: &Part, task: Option<&Task>) -> Value {
    let title = title(map, part);
    let on_test = answer.is_test();
    let reference = answer.reference.as_ref();
    let asked = reference
        .or_else(|| task.map(|task| &task.reference))
        .filter(|asked| !on_test && !asked.trim().is_empty() && **asked != part.item);
    json!({
        "attempt_id": format!("{}:{}", answer.id, part.item),
        "answered_at": local_time(answer.at),
        "question": asked.unwrap_or(title),
        "paper": paper(answer),
        "paper_question": reference.filter(|_| on_test),
        "mark": mark_of(part),
        "help": answer.help,
        "confidence": answer.sure,
        "label": title,
        "source": answer.source,
    })
}

pub(super) fn rows(book: &Book) -> Vec<Value> {
    let map = &book.course.map;
    let pass_day = pass_days(book);
    let mut before: BTreeMap<&str, Vec<Miss>> = BTreeMap::new();
    let mut passes: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    let mut rows = Vec::new();
    for (answer, part) in book.marks_by_time() {
        let mut row = row(map, answer, part, book.task(answer.task));
        let pass = pass_day.get(&(answer.no, &*part.home));
        row["cold"] = json!(part.outcome == Outcome::Pass);
        row["outcome"] = json!(part.outcome);
        row["error"] = json!(part.error);
        row["pass"] = json!(pass);
        row["corrected"] = json!(part.corrected);
        let earlier = before.entry(&part.home).or_default();
        if pass.is_some() {
            passes.entry(&part.home).or_default().push(rows.len());
            let days = earlier
                .last()
                .map(|last| (answer.day - last.day).num_days());
            let miss = earlier.iter().rfind(|answer| answer.mark != "right");
            let receipt = receipt(miss, days.filter(|days| *days > 0));
            if !receipt.is_empty() {
                row["receipt"] = json!(receipt);
            }
        }
        let note = part
            .note
            .as_ref()
            .map(|note| note.trim().trim_end_matches('.'));
        let label = note
            .filter(|note| !note.is_empty())
            .unwrap_or(title(map, part));
        earlier.push(Miss {
            day: answer.day,
            label: label.to_owned(),
            mark: super::turn::wire(mark_of(part)),
            paper: paper(answer).cloned(),
        });
        rows.push(row);
    }
    let plan = Schedule::of(book, current_target(book, None).as_deref());
    for (item, at) in passes {
        let Some(plan) = plan.items.get(item).filter(|plan| plan.on_list()) else {
            continue;
        };
        for row in &at {
            rows[*row]["needed"] = json!(plan.needed);
        }
        let last = &mut rows[at[at.len() - 1]];
        last["next_day"] = json!(plan.due.to_string());
        last["settled"] = json!(plan.settled);
        last["new_setting"] = json!(plan.new_setting_needed);
    }
    rows
}
