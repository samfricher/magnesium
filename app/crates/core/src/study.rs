use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::keys::looks_like_a_key;
use crate::{plan, runtime};

#[derive(Serialize)]
pub struct Paper {
    pub name: String,
    pub path: String,
    pub minutes: Option<u64>,
    pub sat: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HomeState {
    Ready,
    NotSetUp,
    Unreadable,
}

#[derive(Serialize)]
pub struct Home {
    pub folder: String,
    pub name: String,
    pub state: HomeState,
    pub message: Option<String>,
    pub checks_due: usize,
    pub next_up: Option<NextUp>,
    pub papers: Vec<Paper>,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct NextUp {
    pub name: String,
    pub day: Option<String>,
    pub block: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Course {
    active: bool,
    pub plans: Vec<plan::Exam>,
    map_problem: Option<String>,
    record: Option<Record>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Record {
    schedule: Schedule,
    papers_sat: Vec<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Schedule {
    items: Vec<Item>,
    sitting: Sitting,
}

#[derive(Deserialize)]
struct Item {
    due_now: bool,
}

#[derive(Default, Deserialize)]
struct Sitting {
    queue: Vec<Queued>,
}

#[derive(Deserialize)]
struct Queued {
    item: String,
    title: Option<String>,
    last_day: Option<String>,
    paper: Vec<String>,
    block: Option<Block>,
}

#[derive(Deserialize)]
struct Block {
    title: String,
}

impl Schedule {
    fn next_up(self) -> Option<NextUp> {
        let first = self.sitting.queue.into_iter().next()?;
        let block = first.block.map(|block| block.title);
        let task = first.title.unwrap_or(first.item);
        let on_paper = !first.paper.is_empty();
        Some(NextUp {
            name: block.clone().filter(|_| on_paper).unwrap_or(task),
            day: first.last_day.filter(|_| !on_paper),
            block,
        })
    }
}

pub fn enclosing_root(folder: &Path) -> PathBuf {
    let kept = |dir: &&Path| {
        let record = fs::symlink_metadata(dir.join(".magnesium"));
        record.is_ok_and(|found| found.is_dir())
    };
    folder.ancestors().find(kept).unwrap_or(folder).into()
}

pub fn named(folder: &Path) -> String {
    let name = folder.file_name().unwrap_or(folder.as_os_str());
    name.to_string_lossy().into_owned()
}

pub fn home(folder: &Path) -> Home {
    let (course, state, message) = match runtime::home(folder) {
        Ok(mut course) if course.active => {
            let why = course.map_problem.take();
            let message = why.map(|why| format!("Your record is safe, but {why}"));
            (course, HomeState::Ready, message)
        }
        Ok(course) => (course, HomeState::NotSetUp, Some("This space isn’t set up for Magnesium yet. Setting it up adds a hidden folder for the record of your answers and leaves your own files as they are.".to_owned())),
        Err(error) => (Course::default(), HomeState::Unreadable, Some(format!("Magnesium could not read this space: {error}."))),
    };
    let Record {
        schedule,
        papers_sat,
    } = course.record.unwrap_or_default();
    let exam = plan::nearest(course.plans);
    Home {
        folder: folder.to_string_lossy().into_owned(),
        name: named(folder),
        state,
        message,
        checks_due: schedule.items.iter().filter(|item| item.due_now).count(),
        next_up: schedule.next_up(),
        papers: exam.map_or_else(Vec::new, |exam| papers(folder, &exam, &papers_sat)),
    }
}

fn plain(name: &str) -> String {
    name.to_ascii_lowercase()
        .replace(|c: char| !c.is_ascii_alphanumeric(), "")
}

fn papers(folder: &Path, exam: &plan::Exam, sat: &[String]) -> Vec<Paper> {
    let place = Path::new("Study").join(&exam.target).join("papers");
    let files = fs::read_dir(enclosing_root(folder).join(&place));
    let files = files.into_iter().flatten().flatten();
    let paper = |file: fs::DirEntry| {
        let path = place.join(file.file_name());
        let is_pdf = path.extension()?.eq_ignore_ascii_case("pdf");
        let name = path.file_stem()?.to_string_lossy().into_owned();
        (is_pdf && !looks_like_a_key(&path)).then(|| Paper {
            path: path.to_string_lossy().into_owned(),
            minutes: exam.length_minutes,
            sat: sat.iter().any(|sat| plain(sat) == plain(&name)),
            name,
        })
    };
    let mut papers: Vec<Paper> = files.filter_map(paper).collect();
    papers.sort_by(|a, b| (a.sat, &a.name).cmp(&(b.sat, &b.name)));
    papers
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    #[test]
    fn the_schedule_says_what_comes_first_and_a_paper_by_its_block() {
        let first = |paper: Value| {
            let queue = json!([{"item": "b", "title": "drill two", "last_day": "2026-12-03",
                "paper": paper, "block": {"n": 2, "title": "Certificates"}}]);
            let schedule = json!({"sitting": {"queue": queue}, "items": []});
            let next = Schedule::deserialize(schedule).unwrap().next_up().unwrap();
            (next.name, next.day)
        };
        let day = Some("2026-12-03".to_owned());
        assert_eq!(first(json!([])), ("drill two".into(), day));
        assert_eq!(first(json!(["f25.q1"])), ("Certificates".into(), None));
        let new = Course::deserialize(json!({"active": true, "plans": [], "record": null}));
        assert!(new.unwrap().record.is_none());
        let empty = Schedule::deserialize(json!({"record": "none"})).unwrap();
        assert_eq!(empty.next_up(), None);
    }
}
