use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::{runtime, study};

#[derive(Serialize)]
pub struct PlanItem {
    pub id: String,
    pub title: String,
    pub status: Status,
    pub solutions_given: usize,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Todo,
    Done,
}

#[derive(Default, Serialize)]
pub struct Plan {
    pub title: Option<String>,
    pub exam_date: Option<String>,
    pub items: Vec<PlanItem>,
    pub text: Option<String>,
}

#[derive(Clone, Default, Deserialize)]
pub struct Exam {
    pub target: String,
    title: Option<String>,
    date: Option<String>,
    days_left: Option<i64>,
    pub length_minutes: Option<u64>,
    #[serde(default)]
    blocks: Vec<Block>,
}

#[derive(Clone, Deserialize)]
struct Block {
    title: String,
    done: bool,
    solutions_given: usize,
}

pub fn read(folder: &Path) -> Result<Plan, String> {
    let Some(exam) = nearest(runtime::home(folder)?.plans) else {
        return Ok(Plan::default());
    };
    let place = study::enclosing_root(folder)
        .join("Study")
        .join(&exam.target);
    Ok(Plan {
        text: fs::read_to_string(place.join("plan.md")).ok(),
        title: exam.title.or(Some(exam.target)),
        exam_date: exam.date,
        items: items(exam.blocks),
    })
}

pub fn nearest(exams: Vec<Exam>) -> Option<Exam> {
    exams.into_iter().min_by_key(|exam| match exam.days_left {
        Some(days) if days >= 0 => (0, days),
        None => (1, 0),
        Some(past) => (2, -past),
    })
}

fn items(blocks: Vec<Block>) -> Vec<PlanItem> {
    let mut items: Vec<PlanItem> = Vec::new();
    for Block {
        title,
        done,
        solutions_given,
    } in blocks
    {
        let same = items.iter().filter(|item| item.title == title).count();
        let id = match same {
            0 => title.clone(),
            earlier => format!("{title}-{}", earlier + 1),
        };
        let status = if done { Status::Done } else { Status::Todo };
        items.push(PlanItem {
            id,
            title,
            status,
            solutions_given,
        });
    }
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_with_one_title_are_told_apart() {
        let block = |title: &str, done| Block {
            title: title.into(),
            done,
            solutions_given: 0,
        };
        let items = items(vec![
            block("Redo", true),
            block("Bayes", false),
            block("Redo", false),
        ]);
        let shown: Vec<_> = items.iter().map(|item| (&*item.id, &item.status)).collect();
        let (todo, done) = (&Status::Todo, &Status::Done);
        assert_eq!(shown, [("Redo", done), ("Bayes", todo), ("Redo-2", todo)]);
    }
}
