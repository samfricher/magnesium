use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use chrono::{Local, NaiveDate};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::gaplog::{self, GapLog};
use crate::runtime;
use crate::store::{PaperSitting, Store};

#[derive(Clone, Debug, Serialize)]
pub struct Exam {
    pub target: String,
    pub title: String,
    pub date: Option<String>,
    pub day: Option<String>,
    pub days_left: Option<i64>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Last {
    pub days_ago: Option<i64>,
    pub goal: String,
    pub stopped_at: Option<String>,
    pub next_action: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Paper {
    pub target: String,
    pub name: String,
    pub path: String,
    pub minutes: Option<u32>,
    pub sat: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HomeState {
    Ready,
    Empty,
    NotSetUp,
    NoRuntime,
    NeedsUpgrade,
    Unreadable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Opening {
    pub checks: u32,
}

#[derive(Clone, Debug, Serialize)]
pub struct Home {
    pub folder: String,
    pub name: String,
    pub state: HomeState,
    pub message: Option<String>,
    pub exam: Option<Exam>,
    pub last: Option<Last>,
    pub checks_due: Option<u32>,
    pub checks_alone: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unchecked: Option<runtime::Unchecked>,
    pub opening: Option<Opening>,
    pub first_due: Option<runtime::FirstDue>,
    pub pace_minutes: Option<f64>,
    pub can_count_today: Option<u32>,
    pub papers: Vec<Paper>,
    pub can_resume: bool,
    pub sitting: Option<PaperSitting>,
    pub block_minutes: u32,
}

pub fn today() -> NaiveDate {
    Local::now().date_naive()
}

pub fn day_label(date: NaiveDate) -> String {
    date.format("%a %-d %b").to_string()
}

fn text(value: &Value) -> Option<String> {
    value
        .as_str()
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_owned)
}

fn exam_of(plan: &Value) -> Option<Exam> {
    let target = text(&plan["target"])?;
    let date = text(&plan["date"]);
    Some(Exam {
        title: text(&plan["title"]).unwrap_or_else(|| target.clone()),
        day: date
            .as_deref()
            .and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok())
            .map(day_label),
        date,
        days_left: plan["days_left"].as_i64(),
        target,
    })
}

pub(crate) fn nearest_plan(plans: &[Value]) -> Option<&Value> {
    plans
        .iter()
        .filter(|plan| plan["days_left"].as_i64().is_some_and(|days| days >= 0))
        .min_by_key(|plan| plan["days_left"].as_i64())
        .or_else(|| plans.iter().find(|plan| plan["days_left"].is_null()))
        .or_else(|| plans.last())
}

pub(crate) fn root_of(digest: &Value, folder: &Path) -> PathBuf {
    text(&digest["study_folder"])
        .map(PathBuf::from)
        .filter(|root| root.is_dir())
        .unwrap_or_else(|| folder.to_path_buf())
}

fn upgrade_needed(digest: &Value) -> bool {
    digest["upgrade_needed"].as_bool() == Some(true)
}

pub fn needs_upgrade(folder: &Path) -> bool {
    runtime::digest(folder).is_ok_and(|digest| upgrade_needed(&digest))
}

pub fn root(folder: &Path) -> PathBuf {
    runtime::digest(folder)
        .map(|digest| root_of(&digest, folder))
        .unwrap_or_else(|_| folder.to_path_buf())
}

const KEY_WORDS: [&str; 13] = [
    "solution",
    "solutions",
    "answer",
    "answers",
    "marking",
    "markscheme",
    "markschemes",
    "memo",
    "memos",
    "rubric",
    "rubrics",
    "soln",
    "solns",
];

const PAPER_WORDS: [&str; 32] = [
    "assignment",
    "assignments",
    "diagnostic",
    "drill",
    "drills",
    "exam",
    "exams",
    "exercise",
    "exercises",
    "final",
    "finals",
    "grading",
    "homework",
    "hw",
    "lab",
    "mark",
    "marks",
    "midterm",
    "midterms",
    "mock",
    "mocks",
    "paper",
    "papers",
    "practice",
    "problem",
    "problems",
    "quiz",
    "scheme",
    "sheet",
    "sol",
    "test",
    "tutorial",
];

const AFTER_A_KEY: [&str; 40] = [
    "annotated",
    "clean",
    "copy",
    "corrected",
    "csv",
    "doc",
    "docx",
    "draft",
    "fixed",
    "for",
    "full",
    "handwritten",
    "htm",
    "html",
    "image",
    "jpeg",
    "jpg",
    "marked",
    "md",
    "new",
    "of",
    "official",
    "old",
    "only",
    "page",
    "pages",
    "pdf",
    "photo",
    "png",
    "posted",
    "revised",
    "scan",
    "scanned",
    "tex",
    "to",
    "txt",
    "typed",
    "updated",
    "version",
    "with",
];

fn name_words(name: &str) -> Vec<String> {
    let mut words = vec![String::new()];
    let mut before: Option<char> = None;
    for c in name.chars() {
        let turns = before.is_some_and(|b| {
            (b.is_lowercase() && c.is_uppercase()) || b.is_numeric() != c.is_numeric()
        });
        if !c.is_alphanumeric() || turns {
            words.push(String::new());
        }
        if c.is_alphanumeric()
            && let Some(word) = words.last_mut()
        {
            word.extend(c.to_lowercase());
        }
        before = Some(c);
    }
    words.retain(|word| !word.is_empty());
    words
}

fn is_key(word: &str) -> bool {
    matches!(word, "key" | "keys")
}

fn made_of_key_words(word: &str, marked: bool) -> bool {
    if word.is_empty() {
        return marked;
    }
    let rest_after = |parts: &[&str], marked: bool| {
        parts.iter().any(|part| {
            word.strip_prefix(part)
                .is_some_and(|rest| made_of_key_words(rest, marked))
        })
    };
    rest_after(&KEY_WORDS, true)
        || rest_after(&["key", "keys"], true)
        || rest_after(&PAPER_WORDS, marked)
        || rest_after(&["copy", "draft", "version"], marked)
}

fn follows_a_key(next: &str) -> bool {
    next.chars().count() == 1
        || next.starts_with(char::is_numeric)
        || PAPER_WORDS.contains(&next)
        || AFTER_A_KEY.contains(&next)
}

fn named_as_a_key(name: &str) -> bool {
    let words = name_words(name);
    words.iter().enumerate().any(|(at, word)| {
        let next = words.get(at + 1).map(String::as_str);
        if is_key(word) {
            next.is_none_or(follows_a_key)
        } else {
            made_of_key_words(word, false)
                || (matches!(word.as_str(), "mark" | "marks")
                    && next.is_some_and(|next| matches!(next, "scheme" | "schemes")))
        }
    })
}

pub fn looks_like_a_key(path: &Path) -> bool {
    path.file_stem()
        .is_some_and(|stem| named_as_a_key(&stem.to_string_lossy()))
        || path.components().any(|part| {
            let part = part.as_os_str().to_string_lossy().to_ascii_lowercase();
            part == "keys" || part == "solutions" || part == "answers"
        })
}

fn papers(root: &Path, target: &str, log: &GapLog) -> Vec<Paper> {
    let plan =
        fs::read_to_string(root.join("Study").join(target).join("plan.md")).unwrap_or_default();
    let facts = gaplog::read_plan(&plan);
    let dir = root.join("Study").join(target).join("papers");
    let Ok(entries) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut papers: Vec<Paper> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
                && !looks_like_a_key(path)
        })
        .filter_map(|path| {
            let name = path.file_stem()?.to_string_lossy().into_owned();
            let same = |other: &str| plain_name(other) == plain_name(&name);
            Some(Paper {
                target: target.to_owned(),
                minutes: facts
                    .paper_minutes
                    .iter()
                    .find(|(paper, _)| same(paper))
                    .map(|(_, minutes)| *minutes)
                    .or(facts.minutes),
                sat: log.scores.iter().any(|score| same(&score.paper)),
                path: format!(
                    "Study/{target}/papers/{}",
                    path.file_name()?.to_string_lossy()
                ),
                name,
            })
        })
        .collect();
    papers.sort_by(|a, b| a.sat.cmp(&b.sat).then_with(|| a.name.cmp(&b.name)));
    papers
}

fn gap_log(root: &Path, target: &str) -> GapLog {
    fs::read_to_string(root.join("Study").join(target).join("gap-log.md"))
        .map(|text| gaplog::read_gap_log(&text))
        .unwrap_or_default()
}

pub fn home(folder: &Path, store: &Store) -> Home {
    let mut home = blank_home(folder, store);
    fill_home(&mut home, folder, store);
    home
}

fn blank_home(folder: &Path, store: &Store) -> Home {
    let name = folder
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| folder.to_string_lossy().into_owned());
    let remembered = store.folder(folder);
    Home {
        folder: folder.to_string_lossy().into_owned(),
        name,
        state: HomeState::Ready,
        message: None,
        exam: None,
        last: None,
        checks_due: Some(0),
        checks_alone: None,
        unchecked: None,
        opening: None,
        first_due: None,
        pace_minutes: None,
        can_count_today: None,
        papers: Vec::new(),
        can_resume: remembered.session_id.is_some(),
        sitting: remembered.paper.clone(),
        block_minutes: store.block_minutes(),
    }
}

fn fill_home(home: &mut Home, folder: &Path, store: &Store) {
    let remembered = store.folder(folder);
    if runtime::program().is_none() {
        home.state = HomeState::NoRuntime;
        home.message = Some(
            "The magnesium program is not installed, or the window cannot find it. Install Magnesium, then open the window again."
                .into(),
        );
        return;
    }
    let digest = match runtime::digest(folder) {
        Ok(digest) => digest,
        Err(error) => {
            home.state = HomeState::Unreadable;
            home.message = Some(format!("Magnesium could not read this space: {error}."));
            return;
        }
    };
    if digest["active"].as_bool() != Some(true) {
        home.state = HomeState::NotSetUp;
        home.message = Some(
            "This space isn’t set up for Magnesium yet. Setting it up adds a hidden folder for the record of your answers and leaves your own files as they are."
                .into(),
        );
        return;
    }
    if upgrade_needed(&digest) {
        home.state = HomeState::NeedsUpgrade;
        home.message = Some(
            "This space’s record is in an older form. Upgrade it to study here. Magnesium keeps a copy of your record before it changes it."
                .into(),
        );
        return;
    }
    let root = root_of(&digest, folder);
    let plans = digest["plans"].as_array().cloned().unwrap_or_default();
    let earlier = digest["record"]["sessions"]
        .as_array()
        .and_then(|sessions| sessions.first());
    home.exam = nearest_plan(&plans).and_then(exam_of);

    if let Some(checks) = runtime::record_checks(folder) {
        home.checks_due = Some(checks.due);
        home.can_count_today = Some(checks.due);
        home.checks_alone = Some(checks.sitting);
        home.unchecked = checks.unchecked;
        home.first_due = checks.first;
        home.pace_minutes = checks.pace_minutes;
        home.opening = (checks.begins && checks.sitting > 0).then_some(Opening {
            checks: checks.sitting,
        });
    }

    let lesson = runtime::lesson(folder, None).flatten();
    let stopped_day = remembered
        .stopped_ms
        .and_then(chrono::DateTime::from_timestamp_millis)
        .map(|utc| utc.with_timezone(&Local).date_naive());
    let stopped_at = |last_active: Option<NaiveDate>| {
        let current = match (stopped_day, last_active) {
            (Some(stopped), Some(active)) => stopped >= active,
            _ => true,
        };
        remembered
            .stopped_at
            .clone()
            .filter(|line| current && !line.trim().is_empty())
    };
    let day = |value: &Value| {
        text(value).and_then(|day| NaiveDate::parse_from_str(&day, "%Y-%m-%d").ok())
    };
    home.last = match &lesson {
        Some(lesson) => {
            let last_active = lesson
                .last_day
                .as_deref()
                .and_then(|day| NaiveDate::parse_from_str(day, "%Y-%m-%d").ok());
            Some(Last {
                goal: goal_of(&lesson.goal, &plans),
                days_ago: lesson
                    .days_ago
                    .or_else(|| last_active.map(|active| (today() - active).num_days())),
                stopped_at: stopped_at(last_active),
                next_action: None,
            })
        }
        None => earlier.and_then(|session| {
            Some(Last {
                goal: text(&session["goal"])?,
                days_ago: session["days_ago"].as_i64(),
                stopped_at: stopped_at(day(&session["last_active"])),
                next_action: text(&session["next_action"])
                    .or_else(|| text(&session["current_problem"])),
            })
        }),
    };
    if let Some(exam) = &home.exam {
        home.papers = papers(&root, &exam.target, &gap_log(&root, &exam.target));
        if home.papers.iter().any(|paper| !paper.sat) {
            let answered: BTreeSet<String> = runtime::marks(folder)
                .into_iter()
                .flatten()
                .filter(|mark| mark.record && !mark.struck)
                .filter_map(|mark| mark.paper)
                .map(|paper| plain_name(&paper))
                .collect();
            for paper in &mut home.papers {
                paper.sat = paper.sat || answered.contains(&plain_name(&paper.name));
            }
            home.papers
                .sort_by(|a, b| a.sat.cmp(&b.sat).then_with(|| a.name.cmp(&b.name)));
        }
    }
    if earlier.is_none() && plans.is_empty() && lesson.is_none() {
        home.state = HomeState::Empty;
    }
}

fn plain_name(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_lowercase()
}

fn goal_of(goal: &str, plans: &[Value]) -> String {
    plans
        .iter()
        .find(|plan| plan["target"].as_str() == Some(goal))
        .and_then(|plan| text(&plan["title"]))
        .unwrap_or_else(|| goal.to_owned())
}

#[derive(Clone, Debug, Serialize)]
pub struct Card {
    pub folder: String,
    pub name: String,
    pub state: HomeState,
    pub exam: Option<Exam>,
    pub goal: Option<String>,
    pub days_ago: Option<i64>,
    pub due: u32,
    pub sitting: Option<PaperSitting>,
}

pub fn card(folder: &Path, store: &Store) -> Card {
    let home = home(folder, store);
    Card {
        goal: home.last.as_ref().map(|last| last.goal.clone()),
        days_ago: home.last.as_ref().and_then(|last| last.days_ago),
        due: home.checks_due.unwrap_or(0),
        folder: home.folder,
        name: home.name,
        state: home.state,
        exam: home.exam,
        sitting: home.sitting,
    }
}

fn shelf_order(card: &Card, opened: usize) -> (bool, i64, usize) {
    let days = card
        .exam
        .as_ref()
        .and_then(|exam| exam.days_left)
        .filter(|days| *days >= 0)
        .unwrap_or(i64::MAX);
    (card.sitting.is_none(), days, opened)
}

pub fn library(folders: &[String], store: &Store) -> Vec<Card> {
    let mut cards: Vec<(usize, Card)> = std::thread::scope(|scope| {
        let readers: Vec<_> = folders
            .iter()
            .enumerate()
            .map(|(opened, folder)| scope.spawn(move || (opened, card(Path::new(folder), store))))
            .collect();
        readers
            .into_iter()
            .filter_map(|reader| reader.join().ok())
            .collect()
    });
    cards.sort_by_key(|(opened, card)| shelf_order(card, *opened));
    cards.into_iter().map(|(_, card)| card).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_nearest_exam_that_is_not_past_is_chosen() {
        let plans = vec![
            json!({"target": "old", "days_left": -3}),
            json!({"target": "final", "days_left": 30}),
            json!({"target": "midterm-1", "days_left": 7, "title": "Midterm 1", "date": "2026-11-17"}),
            json!({"target": "topic", "days_left": null}),
        ];
        let exam = nearest_plan(&plans).and_then(exam_of).unwrap();
        assert_eq!(exam.target, "midterm-1");
        assert_eq!(exam.day.as_deref(), Some("Tue 17 Nov"));
    }

    #[test]
    fn a_folder_of_topics_only_still_has_a_plan() {
        let plans = vec![
            json!({"target": "old", "days_left": -3}),
            json!({"target": "topic", "days_left": null}),
        ];
        assert_eq!(nearest_plan(&plans).unwrap()["target"], "topic");
    }

    #[test]
    fn the_library_puts_a_running_paper_first_then_the_nearest_exam() {
        let card = |days: Option<i64>, sitting: bool| Card {
            folder: String::new(),
            name: String::new(),
            state: HomeState::Ready,
            exam: Some(Exam {
                target: "exam".into(),
                title: "Exam".into(),
                date: None,
                day: None,
                days_left: days,
            }),
            goal: None,
            days_ago: None,
            due: 0,
            sitting: sitting.then(PaperSitting::default),
        };
        let mut cards = [
            (0, card(Some(20), false)),
            (1, card(None, false)),
            (2, card(Some(-2), false)),
            (3, card(Some(3), false)),
            (4, card(Some(40), true)),
        ];
        cards.sort_by_key(|(opened, card)| shelf_order(card, *opened));
        let order: Vec<usize> = cards.iter().map(|(opened, _)| *opened).collect();
        assert_eq!(order, [4, 3, 0, 1, 2]);
    }

    #[test]
    fn answer_keys_are_recognised_by_name() {
        assert!(looks_like_a_key(Path::new("Study/m/papers/PaperB-key.pdf")));
        assert!(looks_like_a_key(Path::new("Study/m/keys/PaperB.pdf")));
        assert!(looks_like_a_key(Path::new("A3 Solutions.pdf")));
        assert!(!looks_like_a_key(Path::new("Study/m/papers/PaperB.pdf")));
    }

    #[test]
    fn an_answer_key_stays_closed_however_its_name_is_written() {
        for name in [
            "MockA-KEY.pdf",
            "MockA-KEY copy.pdf",
            "MockA-KEY (1).pdf",
            "MockA-KEY.pdf.txt",
            "Mock-B-KEY.md",
            "Drills-KEY.md",
            "drills-key.md",
            "p2-key.tex",
            "mock-final-1-key.md",
            "PaperB-key2.pdf",
            "PaperB-keyV2.pdf",
            "AnswerKey.pdf",
            "answerkey.pdf",
            "ANSWERKEYS.pdf",
            "midtermkey.pdf",
            "key.pdf",
            "keys.txt",
            "Key to Test 1.pdf",
            "key-for-mock-a.pdf",
            "key_version_b.pdf",
            "Key - Midterm 1.pdf",
            "Key A.pdf",
            "test1_key_final.pdf",
            "test1_key_draft.pdf",
            "key-solutions.pdf",
            "midterm-key-corrected.pdf",
            "midterm-solutions.pdf",
            "midtermsolutions.pdf",
            "practice-midterm-Sp18-SOLUTION.pdf",
            "Textbook-Answers-Ch8.pdf",
            "A3-Answers-Q3.md",
            "hw3soln.pdf",
            "MarkScheme.pdf",
            "mark-scheme.pdf",
            "marking guide.pdf",
            "A2 rubric.pdf",
            "memo.pdf",
        ] {
            assert!(
                looks_like_a_key(&Path::new("Materials").join(name)),
                "{name} was taken for an ordinary file"
            );
        }
        assert!(looks_like_a_key(Path::new("Materials/Solutions/ps1.pdf")));
        assert!(looks_like_a_key(Path::new("Materials/answers/ps1.pdf")));
    }

    #[test]
    fn a_name_that_only_contains_the_letters_of_a_key_word_is_an_ordinary_file() {
        for name in [
            "memoization.hs",
            "Memoize.hs",
            "memory.pdf",
            "monkey.hs",
            "turkey.csv",
            "keyboard.md",
            "Keynote.pdf",
            "keyof.ts",
            "hockey-stick.pdf",
            "key-concepts.md",
            "KeyConcepts.md",
            "Week 3 key ideas.pdf",
            "public-key-cryptography.pdf",
            "key-value-stores.md",
            "keys_and_values.py",
            "resolution-proofs.pdf",
            "dissolution.pdf",
            "unanswered.md",
            "benchmarking.py",
            "remarks.md",
        ] {
            assert!(
                !looks_like_a_key(&Path::new("Materials").join(name)),
                "{name} was taken for an answer key"
            );
        }
    }
}
