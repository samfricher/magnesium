use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::book::{Answer, Book, Part, Task};
use super::schedule::{Schedule, current_target, pass_days};
use super::store::Done;
use super::strikes;
use super::turn::Mark;
use crate::attempts::local_time;
use crate::course_map::RecordView;
use crate::pass_receipts::{Miss, Receipt};

fn title<'a>(view: &'a RecordView, part: &'a Part) -> &'a String {
    let named = |item| view.items.get(item);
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

fn row(view: &RecordView, answer: &Answer, part: &Part, task: Option<&Task>) -> Value {
    let title = title(view, part);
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
        "cold": false,
        "label": title,
        "from": "record",
        "item": part.item,
        "source": answer.source,
        "day": answer.day.to_string(),
    })
}

pub(super) fn rows(book: &Book) -> Done<Vec<Value>> {
    let view = book.view;
    let pass_day = pass_days(book);
    let mut before: BTreeMap<&str, Vec<Miss>> = BTreeMap::new();
    let mut passes: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    let mut rows = Vec::new();
    for (answer, part) in book.marks_by_time() {
        let mut row = row(view, answer, part, book.task(answer.task));
        let pass = pass_day.get(&(answer.no, &*part.home));
        row["cold"] = json!(part.outcome == "pass");
        row["outcome"] = json!(part.outcome);
        row["error"] = json!(part.error);
        row["pass"] = json!(pass);
        row["corrected"] = json!(part.corrected);
        let earlier = before.entry(&part.item).or_default();
        if pass.is_some() {
            passes.entry(&part.home).or_default().push(rows.len());
            let days = earlier
                .last()
                .map(|last| (answer.day - last.day).num_days());
            let receipt = Receipt {
                miss: earlier
                    .iter()
                    .rfind(|answer| answer.mark != "right")
                    .cloned(),
                days: days.filter(|days| *days > 0),
            };
            if receipt.miss.is_some() || receipt.days.is_some() {
                row["receipt"] = json!(receipt.text());
            }
        }
        let note = part
            .note
            .as_ref()
            .map(|note| note.trim().trim_end_matches('.'));
        let label = note
            .filter(|note| !note.is_empty())
            .unwrap_or(title(view, part));
        earlier.push(Miss {
            day: answer.day,
            label: label.to_owned(),
            mark: super::turn::wire(&mark_of(part)),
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
    for answer in &strikes::struck(book.conn)? {
        for part in &answer.parts {
            let mut row = row(view, answer, part, None);
            row["struck"] = json!(true);
            rows.push(row);
        }
    }
    rows.sort_by(|a, b| a["answered_at"].as_str().cmp(&b["answered_at"].as_str()));
    Ok(rows)
}
