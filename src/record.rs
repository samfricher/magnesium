mod adapt;
mod attempts;
mod book;
mod carried;
mod commit;
mod evidence;
mod facts;
pub(crate) mod log;
mod memory;
mod noticed;
mod openings;
mod queue;
mod rules;
mod said;
pub(crate) mod schedule;
mod search;
mod shape;
mod standing;
mod state;
pub(crate) mod store;
mod turn;
mod untried;

use std::collections::BTreeSet;
use std::path::Path;
use std::process::ExitCode;

use rusqlite::{Connection, TransactionBehavior};
use serde_json::{Value, json};

use book::{Book, Rows, Task};
use schedule::{Schedule, current_target};
use store::{Done, fail};

use crate::course_map::Course;
use crate::message::{HostContext, NewMessage};
use crate::sql::Sql;
use crate::study_day::now_ms;
use crate::workspace::Workspace;

pub(crate) use adapt::PlanEvidence;
pub(crate) use evidence::{Evidence as RecordEvidence, ItemEvidence};
pub(crate) use log::{
    CutShort, keep_aside, keep_cut_reply, keep_replies_cut_short, keep_reply, unrecorded,
};
pub(crate) use search::RecordRequest;
use store::path;
pub(crate) use turn::{Dispute, SourceState, TurnRequest, day_in, thread_key};

const TASK_WORDS: usize = 600;

fn read_in<T>(
    conn: &Connection,
    course: &Course,
    now_ms: i64,
    then: impl FnOnce(&Book) -> T,
) -> Done<T> {
    let rows = Rows::read(conn, now_ms)?;
    Ok(then(&Book::of(conn, &rows, course, now_ms)))
}

fn read_with<T>(
    workspace: &Workspace,
    course: &Course,
    now_ms: i64,
    then: impl FnOnce(&Book) -> T,
) -> Done<Option<T>> {
    let conn = store::open_read(workspace)?;
    conn.map(|conn| read_in(&conn, course, now_ms, then))
        .transpose()
}

fn read<T>(workspace: &Workspace, now_ms: i64, then: impl FnOnce(&Book) -> T) -> Done<Option<T>> {
    let Some(conn) = store::open_read(workspace)? else {
        return Ok(None);
    };
    let rows = Rows::read(&conn, now_ms)?;
    let course = Course::load(workspace, &adapt::read(&rows, None));
    Ok(Some(then(&Book::of(&conn, &rows, &course, now_ms))))
}

pub(crate) fn evidence(
    workspace: &Workspace,
    course: &Course,
    target: Option<&str>,
    now_ms: i64,
) -> Result<Option<RecordEvidence>, String> {
    let found = read_with(workspace, course, now_ms, |book| {
        evidence::read(book, target)
    });
    Ok(found?)
}

pub(crate) fn plan_evidence(workspace: &Workspace) -> Result<Option<PlanEvidence>, String> {
    let found = read_with(workspace, &Course::default(), now_ms(), |book| {
        adapt::read(book, None)
    });
    Ok(found?)
}

pub(crate) fn beside_the_map(workspace: &Workspace, course: &Course, slug: &str) -> Value {
    let now_ms = now_ms();
    let told = |book: &Book| {
        let schedule = Schedule::of(book, Some(slug));
        let named = |item: &String| json!({"item": item, "title": course.map.title(item)});
        let carrying = schedule.sitting().iter().filter_map(|entry| {
            let carries = entry.carries.iter().filter(|item| **item != entry.item);
            let carries: Vec<Value> = carries.map(named).collect();
            let title = course.map.title(&entry.item);
            (!carries.is_empty())
                .then(|| json!({"task": entry.item, "title": title, "carries": carries}))
        });
        let target = course.target(Some(slug));
        json!({
            "not_tried": target.map(|target| untried::to_json(&course.map, target, &schedule.untried, &schedule.solved)),
            "sureness": evidence::sureness(book),
            "carrying": carrying.collect::<Vec<_>>(),
            "errors": evidence::errors(book),
        })
    };
    let kept = read_with(workspace, course, now_ms, told).ok().flatten();
    kept.unwrap_or_else(|| {
        let empty = store::in_memory();
        let found = empty.and_then(|empty| read_in(&empty, course, now_ms, told));
        found.unwrap_or_default()
    })
}

pub(crate) fn has_answers(conn: &Connection, id: &str) -> Result<bool, String> {
    let moves = state::Moves::load(conn).map_err(fail)?;
    let answered = conn.values::<String>("SELECT DISTINCT item FROM answer_items", []);
    let answered = answered.map_err(fail)?;
    Ok(answered.iter().any(|item| moves.home(item) == id))
}

pub(crate) struct Removal {
    pub(crate) item: String,
    pub(crate) answers: usize,
    pub(crate) moved_to: Option<String>,
}

pub(crate) fn off_the_map<T>(
    workspace: &Workspace,
    removed: &[String],
    moved: &[(String, String)],
    now_ms: i64,
    then: impl FnOnce() -> Result<T, String>,
) -> Result<(T, Vec<Removal>), String> {
    if moved.is_empty() && (removed.is_empty() || !path(workspace).is_file()) {
        return Ok((then()?, Vec::new()));
    }
    let mut conn = store::open(workspace)?;
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(fail)?;
    let moves = state::Moves::load(&tx).map_err(fail)?;
    let marked = tx.rows::<(i64, String)>("SELECT answer_no, item FROM answer_items", []);
    let marked = marked.map_err(fail)?.into_iter();
    let marked: BTreeSet<(String, i64)> = marked
        .map(|(answer, item)| (moves.home(&item), answer))
        .collect();
    let mut ids: Vec<&String> = removed.iter().collect();
    for (from, _) in moved {
        if !ids.contains(&from) {
            ids.push(from);
        }
    }
    let mut rows = Vec::new();
    let mut told = Vec::new();
    for id in ids {
        let to = moved.iter().find(|(from, _)| from == id);
        let to = to.map(|(_, to)| to.clone());
        let answers = marked.iter().filter(|(home, _)| home == id).count();
        if to.is_some() || answers > 0 {
            rows.push((id.clone(), to.clone()));
        }
        if answers > 0 {
            told.push(Removal {
                item: id.clone(),
                answers,
                moved_to: to,
            });
        }
    }
    state::write_moves(&tx, &rows, now_ms)?;
    let value = then()?;
    tx.commit().map_err(fail)?;
    Ok((value, told))
}

pub(crate) fn handle_turn(
    cwd: &Path,
    host: &HostContext,
    request: TurnRequest,
) -> Result<Value, String> {
    let workspace = Workspace::needed_at(cwd)?;
    commit::commit(&workspace, host, request, now_ms())
}

pub(crate) fn handle_record(cwd: &Path, request: &RecordRequest) -> Result<Value, String> {
    search::handle(&Workspace::needed_at(cwd)?, request)
}

fn opening_lines(book: &Book, thread: &str) -> Vec<String> {
    let schedule = Schedule::of(book, current_target(book, Some(thread)).as_deref());
    let mut lines = facts::state_lines(&schedule, thread);
    lines.extend(adapt::sitting_lines(&schedule));
    lines
}

pub(crate) fn state_text(workspace: &Workspace, host: &HostContext, now_ms: i64) -> Option<String> {
    let found = read(workspace, now_ms, |book| {
        let thread = thread_key(host);
        let mut lines = match book.turns.is_empty() {
            true => Vec::new(),
            false => opening_lines(book, &thread),
        };
        if !lines.is_empty() {
            lines.splice(1..1, open_task_words(book, &thread));
        }
        lines
    });
    let lines = found.ok()??;
    (!lines.is_empty()).then(|| lines.join("\n"))
}

pub(crate) fn carried(
    workspace: &Workspace,
    host: &HostContext,
    now_ms: i64,
    room: usize,
) -> Option<String> {
    let text = |book: &Book| carried::text(book, &thread_key(host), room);
    read(workspace, now_ms, text).ok()?
}

fn open_task_words(book: &Book, thread: &str) -> Option<String> {
    let set = book.turn(book.open_task(thread)?.turn);
    let text = log::text(book.conn, set.reply_event.as_ref()?)?;
    let end = carried::end_within(&text, TASK_WORDS);
    let again = carried::ask_again(book, set.at, "Ask")
        .map(|again| format!(" {again}"))
        .unwrap_or_default();
    Some(format!(
        "The reply that set the open task ended: \"{end}\"{again}"
    ))
}

pub(crate) fn lesson_value(
    workspace: &Workspace,
    thread: Option<&str>,
) -> Result<Option<Value>, String> {
    Ok(read(workspace, now_ms(), |book| lesson_in(book, thread))?.flatten())
}

fn with_course<T>(
    workspace: &Workspace,
    now_ms: i64,
    then: impl FnOnce(&Book) -> T,
) -> Done<(Course, Option<T>)> {
    let found = read(workspace, now_ms, |book| (book.course.clone(), then(book)))?;
    Ok(match found {
        Some((course, found)) => (course, Some(found)),
        None => (Course::load(workspace, &PlanEvidence::default()), None),
    })
}

pub(crate) fn after_a_reply(
    workspace: &Workspace,
    thread: &str,
    now_ms: i64,
) -> Done<(Course, Value)> {
    let (course, found) = with_course(
        workspace,
        now_ms,
        |book| json!({"attempts": attempts::rows(book), "lesson": lesson_in(book, Some(thread))}),
    )?;
    Ok((course, found.unwrap_or_else(|| json!({"attempts": []}))))
}

fn lesson_in(book: &Book, thread: Option<&str>) -> Option<Value> {
    let conn = book.conn;
    let last_message = || {
        let last = "SELECT thread FROM messages ORDER BY message_no DESC LIMIT 1";
        conn.value(last, []).ok()
    };
    let opened = |thread: &str| {
        let known = "SELECT EXISTS(SELECT 1 FROM messages WHERE thread = ?1)";
        conn.value(known, [thread]).unwrap_or(false)
    };
    let thread: String = match thread {
        Some(thread) => (book.on_thread(thread).next().is_some() || opened(thread))
            .then(|| thread.to_owned())?,
        None => book
            .turns
            .last()
            .map(|turn| turn.thread.clone())
            .or_else(last_message)?,
    };
    let target = book
        .on_thread(&thread)
        .rev()
        .find_map(|turn| turn.target.clone());
    let open_task = book.left_open(&thread).and_then(|task| {
        let set = book.turn(task.turn);
        let text = log::text(conn, set.reply_event.as_ref()?)?;
        let check = task.posed != turn::Posed::StepSupplied
            && (can_pass(book, task) || asked_again_today(book, target.as_deref(), task));
        Some(json!({"text": text, "posed_at_ms": set.at, "check": check}))
    });
    let last_day = book
        .on_thread(&thread)
        .next_back()
        .map(|turn| turn.day)
        .or_else(|| log::last_day(conn, &thread));
    Some(json!({
        "goal": target.as_deref().unwrap_or("Lesson"),
        "last_day": last_day.map(|day| day.to_string()),
        "open_task": open_task,
    }))
}

fn asked_again_today(book: &Book, target: Option<&str>, task: &Task) -> bool {
    let posed_ms = book.turn(task.turn).at;
    let rechecked = read_in(book.conn, book.course, posed_ms, |then| {
        let schedule = Schedule::of(then, target);
        let mut plans = task
            .items
            .iter()
            .filter_map(|item| schedule.items.get(&**item));
        plans.any(|plan| plan.recheck)
    });
    rechecked.unwrap_or(false)
}

fn can_pass(book: &Book, task: &Task) -> bool {
    task.items.iter().any(|item| {
        let shown = book.last_shown(item, i64::MAX, Some(task.no));
        crate::study_day::pass_wait(shown, book.now).is_open()
    })
}

pub(crate) fn info(workspace: &Workspace) -> Done<Value> {
    let conn = store::open(workspace)?;
    let count = |table: &str| conn.value::<i64>(&format!("SELECT count(*) FROM {table}"), []);
    Ok(json!({
        "version": store::version(&conn)?,
        "messages": count("messages")?,
        "turns": count("turns")?,
        "answers": count("answers")?,
    }))
}

pub(crate) fn check_owner(workspace: &Workspace) -> Result<(), String> {
    Ok(store::open_read(workspace).map(drop)?)
}

pub(crate) fn any_lesson(workspace: &Workspace) -> Result<bool, String> {
    let any = "SELECT EXISTS(SELECT 1 FROM messages)";
    store::open(workspace)?.value(any, []).map_err(fail)
}

pub(crate) fn keep_prompt(
    workspace: &Workspace,
    host: &HostContext,
    message: &NewMessage,
    now_ms: i64,
) -> Result<bool, String> {
    let conn = store::open(workspace)?;
    let begins = log::sitting_begins(&conn, now_ms)?;
    log::capture_prompt(&conn, host, message, now_ms)?;
    Ok(begins)
}

pub(crate) fn turn_facts(
    workspace: &Workspace,
    host: &HostContext,
    now_ms: i64,
    room: usize,
) -> Vec<String> {
    let found = read(workspace, now_ms, |book| {
        let thread = thread_key(host);
        let target = current_target(book, Some(&thread));
        facts::turn_facts(&Schedule::of(book, target.as_deref()), &thread, room)
    });
    let kept = found.ok().flatten();
    kept.unwrap_or_else(|| facts::requests_fact(None, &[], room).into_iter().collect())
}

pub(crate) fn lesson_begun(workspace: &Workspace, host: &HostContext) -> Result<bool, String> {
    match store::open_read(workspace)? {
        Some(conn) => log::lesson_begun(&conn, host),
        None => Ok(false),
    }
}

pub(crate) fn closing(workspace: &Workspace, now_ms: i64) -> Option<crate::closing::Closing> {
    let closing = |book: &Book| Schedule::of(book, current_target(book, None).as_deref()).closing();
    read(workspace, now_ms, closing).ok()??
}

pub(crate) fn for_window(workspace: &Workspace, now_ms: i64) -> Done<(Course, Option<Value>)> {
    with_course(workspace, now_ms, |book| {
        let target = current_target(book, None);
        json!({
            "schedule": Schedule::of(book, target.as_deref()).to_json(),
            "papers_sat": attempts::papers_sat(book),
        })
    })
}

pub(crate) fn print_schedule(target: Option<&str>) -> ExitCode {
    by_hand(|workspace, now_ms| {
        let found = schedule_value(workspace, target, now_ms)?;
        Ok(found.unwrap_or_else(|| json!({"record": "none"})))
    })
}

pub(crate) fn by_hand(change: impl FnOnce(&Workspace, i64) -> Result<Value, String>) -> ExitCode {
    let done = Workspace::needed_here().and_then(|workspace| change(&workspace, now_ms()));
    crate::cli::show(done)
}

pub(crate) fn message_by_hand(workspace: &Workspace, event: &str) -> Result<Value, String> {
    store::open_read(workspace)?
        .and_then(|conn| log::kept(&conn, event))
        .map(|kept| json!({"speaker": kept.speaker, "text": kept.text}))
        .ok_or_else(|| "that message is not in this folder's log".to_owned())
}

pub(crate) fn standing_by_hand(
    workspace: &Workspace,
    add: Option<&str>,
    end: Option<&str>,
    moved: Option<&str>,
    every_course: bool,
    no_checks: bool,
    now_ms: i64,
) -> Result<Value, String> {
    if add.is_none() && end.is_none() && moved.is_none() {
        let conn = store::open_read(workspace)?;
        return Ok(json!({"standing": standing::to_json(conn.as_ref())?}));
    }
    let mut conn = store::open(workspace)?;
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(fail)?;
    if let Some(words) = add {
        standing::add(&tx, None, words, every_course, no_checks, now_ms)?;
    }
    let ending = match (end, moved) {
        (Some(id), _) => standing::end(&tx, id, now_ms)?.1,
        (None, Some(id)) => standing::rescope(&tx, id, every_course, now_ms)?,
        (None, None) => standing::Ending::default(),
    };
    tx.commit().map_err(fail)?;
    ending.finish(now_ms)?;
    Ok(json!({"standing": standing::to_json(Some(&conn))?}))
}

pub(crate) fn attempts(workspace: &Workspace) -> Done<Vec<Value>> {
    Ok(read(workspace, now_ms(), attempts::rows)?.unwrap_or_default())
}

pub(crate) fn schedule_value(
    workspace: &Workspace,
    target: Option<&str>,
    now_ms: i64,
) -> Done<Option<Value>> {
    read(workspace, now_ms, |book| {
        let target = target
            .map(str::to_owned)
            .or_else(|| current_target(book, None));
        Schedule::of(book, target.as_deref()).to_json()
    })
}
