mod adapt;
mod attempts;
mod book;
mod carried;
mod check;
mod commit;
mod evidence;
mod facts;
pub(crate) mod log;
mod memory;
mod noticed;
mod queue;
mod rules;
mod said;
mod schedule;
mod search;
mod shape;
mod standing;
mod state;
pub(crate) mod store;
mod strikes;
mod turn;
mod untried;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::ExitCode;

use rusqlite::{Connection, TransactionBehavior};
use serde_json::{Value, json};

use book::{Book, NO_MAP, Task};
use schedule::{Schedule, current_target};
use store::fail;

use crate::course_map::{RecordView, record_view};
use crate::message::{HostContext, NewMessage, Origin};
use crate::sql::Sql;
use crate::study_day::now_ms;
use crate::workspace::Workspace;

pub(crate) use adapt::PlanEvidence;
pub(crate) use evidence::{Evidence as RecordEvidence, ItemEvidence};
pub(crate) use log::{CutShort, keep_aside, keep_replies_cut_short, keep_reply};
pub(crate) use search::RecordRequest;
pub(crate) use store::{OpenedOnce, path};
pub(crate) use turn::{SourceState, Sureness, TurnRequest, thread_key};
pub(crate) use untried::asks_what_it_uses;

const TASK_WORDS: usize = 600;

fn read_in<T>(
    conn: &Connection,
    view: Option<&RecordView>,
    now_ms: i64,
    then: impl FnOnce(&Book) -> T,
) -> Result<T, String> {
    let book = Book::open(conn, view.unwrap_or(&NO_MAP), now_ms).map_err(fail)?;
    Ok(then(&book))
}

fn read_with<T>(
    workspace: &Workspace,
    view: Option<&RecordView>,
    now_ms: i64,
    then: impl FnOnce(&Book) -> T,
) -> Result<Option<T>, String> {
    let conn = store::open_read(workspace)?;
    conn.map(|conn| read_in(&conn, view, now_ms, then))
        .transpose()
}

fn read<T>(
    workspace: &Workspace,
    now_ms: i64,
    then: impl FnOnce(&Book) -> T,
) -> Result<Option<T>, String> {
    read_with(workspace, record_view(workspace).as_ref(), now_ms, then)
}

pub(crate) fn evidence(
    workspace: &Workspace,
    view: Option<&RecordView>,
    target: Option<&str>,
    now_ms: i64,
) -> Option<RecordEvidence> {
    let found = read_with(workspace, view, now_ms, |book| evidence::read(book, target));
    found.ok()??.ok()
}

pub(crate) fn errors(workspace: &Workspace, view: Option<&RecordView>) -> Value {
    let found = read_with(workspace, view, now_ms(), evidence::errors);
    found.ok().flatten().unwrap_or_default()
}

pub(crate) fn plan_evidence(workspace: &Workspace) -> Option<PlanEvidence> {
    read_with(workspace, None, now_ms(), |book| adapt::read(book, None)).ok()?
}

pub(crate) fn not_tried(
    workspace: &Workspace,
    view: &RecordView,
    slug: &str,
    now_ms: i64,
) -> Value {
    let Some(target) = view.target(Some(slug)) else {
        return Value::Null;
    };
    let list =
        |book: &Book| untried::to_json(view, target, &Schedule::of(book, Some(slug)).untried);
    let kept = read_with(workspace, Some(view), now_ms, list)
        .ok()
        .flatten();
    kept.unwrap_or_else(|| {
        let empty = store::in_memory();
        let found = empty.and_then(|empty| read_in(&empty, Some(view), now_ms, list));
        found.unwrap_or_default()
    })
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

pub(crate) fn sureness(workspace: &Workspace) -> Value {
    let found = read_with(workspace, None, now_ms(), evidence::sureness);
    found.ok().flatten().unwrap_or_else(|| json!([]))
}

pub(crate) fn sure_later(sureness: &Value) -> Value {
    evidence::sure_later(sureness).unwrap_or_default()
}

pub(crate) fn carrying(
    workspace: &Workspace,
    target: &str,
    now_ms: i64,
) -> Vec<(String, Vec<String>)> {
    let found = read(workspace, now_ms, |book| {
        let entries = Schedule::of(book, Some(target)).sitting(false).entries;
        let tasks = entries
            .into_iter()
            .filter(|entry| !entry.carries.is_empty());
        tasks.map(|entry| (entry.item, entry.carries)).collect()
    });
    found.ok().flatten().unwrap_or_default()
}

fn workspace_at(cwd: &Path) -> Result<Workspace, String> {
    Workspace::discover(cwd)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "no Magnesium study folder here; run `magnesium init` first".to_owned())
}

pub(crate) fn handle_turn(
    cwd: &Path,
    host: &HostContext,
    request: TurnRequest,
) -> Result<Value, String> {
    commit::commit(&workspace_at(cwd)?, host, request, now_ms())
}

pub(crate) fn handle_record(cwd: &Path, request: RecordRequest) -> Result<Value, String> {
    search::handle(&workspace_at(cwd)?, &request)
}

pub(crate) struct Standing {
    pub(crate) target: Option<String>,
    pub(crate) lines: Vec<String>,
}

fn opening_lines(workspace: &Workspace, book: &Book, thread: &str, checks_only: bool) -> Standing {
    let target = current_target(book, Some(thread));
    let schedule = Schedule::of(book, target.as_deref());
    let mut lines = facts::state_lines(&schedule, thread, Some(checks_only));
    if !checks_only {
        lines.extend(adapt::sitting_lines(workspace, &schedule));
    }
    Standing { target, lines }
}

pub(crate) fn state_text(workspace: &Workspace, host: &HostContext, now_ms: i64) -> Option<String> {
    let found = read(workspace, now_ms, |book| {
        let thread = thread_key(host);
        let mut lines = match book.turns.is_empty() {
            true => Vec::new(),
            false => opening_lines(workspace, book, &thread, false).lines,
        };
        if !lines.is_empty() {
            lines.splice(1..1, open_task_words(book, &thread));
        }
        lines
    });
    let lines = found.ok()??;
    (!lines.is_empty()).then(|| lines.join("\n"))
}

pub(crate) fn standing(workspace: &Workspace, host: &HostContext, now_ms: i64) -> Option<Standing> {
    let lines = |book: &Book| opening_lines(workspace, book, &thread_key(host), false);
    let found = read(workspace, now_ms, lines).ok()??;
    (!found.lines.is_empty()).then_some(found)
}

pub(crate) fn carried(
    workspace: &Workspace,
    host: &HostContext,
    now_ms: i64,
    room: usize,
) -> Option<String> {
    let conn = store::open(workspace).ok()?;
    let text = |book: &Book| carried::text(book, &thread_key(host), room);
    read_in(&conn, record_view(workspace).as_ref(), now_ms, text).ok()
}

pub(crate) fn opening_facts(
    workspace: &Workspace,
    host: &HostContext,
    now_ms: i64,
    checks_only: bool,
    carried: Option<String>,
) -> Option<String> {
    let conn = store::open(workspace).ok()?;
    let thread = thread_key(host);
    let found = read_in(&conn, record_view(workspace).as_ref(), now_ms, |book| {
        let on_thread = book.turns.iter().any(|turn| turn.thread == thread);
        if carried.is_none() && on_thread && book.since < now_ms {
            return Vec::new();
        }
        let mut lines = opening_lines(workspace, book, &thread, checks_only).lines;
        match carried {
            Some(carried) => lines.push(format!("\n{carried}")),
            None => lines.extend(open_task_words(book, &thread)),
        }
        lines
    });
    let lines = found.ok()?;
    (!lines.is_empty()).then(|| lines.join("\n"))
}

fn open_task_words(book: &Book, thread: &str) -> Option<String> {
    let set = book.turn(book.open_task(Some(thread))?.turn);
    let text = log::text(book.conn, set.reply_event.as_ref()?)?;
    let text = text.trim();
    let start = text
        .char_indices()
        .rev()
        .nth(TASK_WORDS - 1)
        .map_or(0, |(at, _)| at);
    let cut = if start > 0 { "…" } else { "" };
    let again = if crate::sittings::local_day(set.at) < book.today {
        format!(
            " It was set {}. Ask its question again as it stands, with no recap, rule or reminder before it: what comes back unaided shows what stayed.",
            book.when(set.at)
        )
    } else {
        String::new()
    };
    Some(format!(
        "The reply that set the open task ended: \"{cut}{}\"{again}",
        &text[start..]
    ))
}

pub(crate) fn lesson_value(
    workspace: &Workspace,
    thread: Option<&str>,
) -> Result<Option<Value>, String> {
    Ok(read(workspace, now_ms(), |book| lesson_in(book, thread))?.flatten())
}

fn lesson_in(book: &Book, thread: Option<&str>) -> Option<Value> {
    let conn = book.conn;
    let last_message = || {
        let last = conn.row(
            "SELECT thread FROM messages ORDER BY message_no DESC LIMIT 1",
            [],
        );
        last.ok().flatten().map(|(thread,)| thread)
    };
    let opened = |thread: &str| {
        let known = "SELECT EXISTS(SELECT 1 FROM threads WHERE thread = ?1)";
        conn.value(known, [thread]).unwrap_or(false)
    };
    let thread: String = match thread {
        Some(thread) => {
            let taught = book.turns.iter().any(|turn| turn.thread == thread);
            (taught || opened(thread)).then(|| thread.to_owned())?
        }
        None => book
            .turns
            .last()
            .map(|turn| turn.thread.clone())
            .or_else(last_message)?,
    };
    let turns = || book.turns.iter().rev().filter(|turn| turn.thread == thread);
    let target = turns().find_map(|turn| turn.target.clone());
    let mut tasks = book.tasks.iter();
    let open = tasks.rfind(|task| task.closed.is_none() && task.thread == thread);
    let open_task = open.and_then(|task| {
        let set = book.turn(task.turn);
        let text = log::text(conn, set.reply_event.as_ref()?)?;
        let check = task.posed != turn::Posed::StepSupplied
            && (can_pass(book, task) || asked_again_today(book, target.as_deref(), task));
        Some(json!({"kind": "task", "text": text, "posed_at_ms": set.at, "whole_reply": true, "check": check}))
    });
    let last_day = turns()
        .next()
        .map(|turn| turn.day)
        .or_else(|| log::last_day(conn, &thread));
    Some(json!({
        "thread": thread,
        "goal": target.as_deref().unwrap_or("Lesson"),
        "last_day": last_day.map(|day| day.to_string()),
        "days_ago": last_day.map(|day| (book.today - day).num_days()),
        "status": "active",
        "learning_on": true,
        "steps": [],
        "open_task": open_task,
        "answers_only": facts::answers_only(book),
    }))
}

fn asked_again_today(book: &Book, target: Option<&str>, task: &Task) -> bool {
    let posed_ms = book.turn(task.turn).at;
    let rechecked = read_in(book.conn, Some(book.view), posed_ms, |then| {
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
    let rollover = crate::study_day::Rollover::current();
    rules::Past::of(book).is_ok_and(|past| {
        task.items.iter().any(|item| {
            let shown = past.last_shown(item, i64::MAX, Some(task.no));
            crate::study_day::pass_eligible(shown, book.now, rollover)
                && past.named_beside(item, Some(task.no), book.now).is_none()
        })
    })
}

pub(crate) const SCHEMA: &str = "magnesium-record/1";

pub(crate) fn info(workspace: &Workspace) -> Result<Value, String> {
    let conn = store::open(workspace)?;
    let count = |table: &str| -> Result<i64, String> {
        conn.value(&format!("SELECT count(*) FROM {table}"), [])
            .map_err(fail)
    };
    Ok(json!({
        "version": store::version(&conn)?,
        "messages": count("messages")?,
        "turns": count("turns")?,
        "answers": count("answers")?,
    }))
}

pub(crate) fn check_owner(workspace: &Workspace) -> Result<(), String> {
    store::open_read(workspace).map(drop)
}

pub(crate) fn any_lesson(workspace: &Workspace) -> Result<bool, String> {
    let any = "SELECT EXISTS(SELECT 1 FROM threads) OR EXISTS(SELECT 1 FROM messages)";
    store::open(workspace)?.value(any, []).map_err(fail)
}

pub(crate) fn keep_prompt(
    workspace: &Workspace,
    host: &HostContext,
    message: &NewMessage,
    now_ms: i64,
) -> Result<String, String> {
    let conn = store::open(workspace)?;
    log::capture(&conn, host, message, Origin::HostObserved, now_ms)
}

pub(crate) fn turn_facts(
    workspace: &Workspace,
    host: &HostContext,
    now_ms: i64,
    checks_only: bool,
) -> Vec<(&'static str, String)> {
    let found = read(workspace, now_ms, |book| {
        let thread = thread_key(host);
        let target = current_target(book, Some(&thread));
        facts::turn_facts(&Schedule::of(book, target.as_deref()), &thread, checks_only)
    });
    let kept = found.ok().flatten();
    kept.unwrap_or_else(|| facts::requests_fact(None, &[]).into_iter().collect())
}

pub(crate) fn lesson_open(workspace: &Workspace, host: &HostContext) -> Result<bool, String> {
    match store::open_read(workspace)? {
        Some(conn) => log::lesson_open(&conn, host),
        None => Ok(false),
    }
}

pub(crate) fn open_lesson(workspace: &Workspace, host: &HostContext) -> Result<(), String> {
    log::open_lesson(&*store::open(workspace)?, host, now_ms())
}

pub(crate) fn closing(workspace: &Workspace, now_ms: i64) -> Option<crate::closing::Closing> {
    let closing = |book: &Book| Schedule::of(book, current_target(book, None).as_deref()).closing();
    read(workspace, now_ms, closing).ok()??
}

fn printed(command: &str, done: impl FnOnce(&Workspace) -> Result<String, String>) -> ExitCode {
    let cwd = std::env::current_dir().map_err(|e| e.to_string());
    match cwd
        .and_then(|cwd| workspace_at(&cwd))
        .and_then(|workspace| done(&workspace))
    {
        Ok(text) => {
            println!("{text}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{command}: {error}");
            ExitCode::FAILURE
        }
    }
}

pub(crate) fn print_schedule(target: Option<&str>, as_of: Option<&str>, as_json: bool) -> ExitCode {
    printed("magnesium schedule", |workspace| {
        let now_ms = match as_of {
            Some(text) => chrono::DateTime::parse_from_rfc3339(text)
                .map_err(|e| format!("--as-of {text}: {e}"))?
                .timestamp_millis(),
            None => now_ms(),
        };
        let found = schedule_value(workspace, target, now_ms)?;
        let value = found.unwrap_or_else(|| json!({"record": "none"}));
        if as_json {
            return serde_json::to_string_pretty(&value).map_err(fail);
        }
        Ok(schedule::text(&value))
    })
}

pub(crate) fn by_hand(change: impl FnOnce(&Workspace, i64) -> Result<Value, String>) -> ExitCode {
    printed("magnesium", |workspace| {
        Ok(change(workspace, now_ms())?.to_string())
    })
}

pub(crate) fn strike_by_hand(
    workspace: &Workspace,
    line: Option<i64>,
    explained: Option<(i64, String)>,
    struck: bool,
    now_ms: i64,
) -> Result<Value, String> {
    let conn = store::open(workspace)?;
    let item = match (line, explained) {
        (Some(line), _) => noticed::strike(&conn, line, struck, now_ms)?,
        (None, Some((turn, item))) => noticed::strike_form(&conn, turn, &item, struck, now_ms)?,
        (None, None) => return Err("name a line, or a turn and its item".to_owned()),
    };
    Ok(json!({"item": item, "struck": struck}))
}

pub(crate) fn message_by_hand(workspace: &Workspace, event: &str) -> Result<Value, String> {
    store::open_read(workspace)?
        .and_then(|conn| log::message(&conn, event))
        .map(|(speaker, text)| json!({"speaker": speaker, "text": text}))
        .ok_or_else(|| "that message is not in this folder's log".to_owned())
}

pub(crate) fn standing_by_hand(
    workspace: &Workspace,
    add: Option<&str>,
    end: Option<&str>,
    moved: Option<&str>,
    every_course: bool,
    now_ms: i64,
) -> Result<Value, String> {
    if add.is_none() && end.is_none() && moved.is_none() {
        let conn = store::open_read(workspace)?;
        return Ok(json!({"standing": standing::to_json(conn.as_deref())}));
    }
    let mut conn = store::open(workspace)?;
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(fail)?;
    if let Some(words) = add {
        standing::add(&tx, None, words, every_course, false, now_ms)?;
    }
    let ending = match (end, moved) {
        (Some(id), _) => standing::end(&tx, id, now_ms)?.1,
        (None, Some(id)) => standing::rescope(&tx, id, every_course, now_ms)?,
        (None, None) => standing::Ending::default(),
    };
    tx.commit().map_err(fail)?;
    ending.finish(now_ms)?;
    Ok(json!({"standing": standing::to_json(Some(&conn))}))
}

pub(crate) fn answer_rows(
    workspace: &Workspace,
    now_ms: i64,
) -> Result<Option<Vec<Value>>, String> {
    read(workspace, now_ms, attempts::rows)
}

pub(crate) fn struck_rows(workspace: &Workspace) -> Result<Vec<Value>, String> {
    let Some(conn) = store::open_read(workspace)? else {
        return Ok(Vec::new());
    };
    let view = record_view(workspace).unwrap_or_default();
    let mut struck = strikes::struck(&conn).map_err(fail)?;
    struck.sort_by_key(|answer| answer.at);
    let mut rows = Vec::new();
    for (answer, part) in struck
        .iter()
        .flat_map(|a| a.parts.iter().map(move |part| (a, part)))
    {
        let mut row = attempts::row(&view, answer, part, None);
        row["struck"] = json!(true);
        rows.push(row);
    }
    Ok(rows)
}

pub(crate) fn strike(
    workspace: &Workspace,
    answer: &str,
    struck: bool,
    now_ms: i64,
) -> Result<bool, String> {
    strikes::strike(&mut *store::open(workspace)?, answer, struck, now_ms)
}

pub(crate) fn print_strike(answer: &str, struck: bool) -> ExitCode {
    by_hand(|workspace, now_ms| {
        let changed = strike(workspace, answer, struck, now_ms)?;
        let conn = store::open(workspace)?;
        let thread = conn.row::<(String,)>(
            "SELECT t.thread FROM main.answers a JOIN main.turns t ON t.turn_no = a.turn_no WHERE a.answer_id = ?1",
            [answer.trim()],
        );
        let thread = thread.ok().flatten();
        let conversation = thread
            .as_ref()
            .and_then(|(thread,)| thread.rsplit_once(':'));
        let conversation = conversation.map(|(_, id)| id);
        Ok(json!({"struck": struck, "changed": changed, "conversation": conversation}))
    })
}

pub(crate) struct Conversation {
    pub(crate) target: Option<String>,
    pub(crate) last_ms: i64,
    pub(crate) open_task: bool,
}

pub(crate) fn conversations(workspace: &Workspace) -> Result<Vec<Conversation>, String> {
    let found = read_with(workspace, None, now_ms(), |book| {
        let mut threads: BTreeMap<&str, (i64, i64)> = BTreeMap::new();
        for turn in &book.turns {
            let last = threads.entry(&turn.thread).or_default();
            *last = (turn.at.max(last.0), turn.no);
        }
        let mut latest: Vec<_> = threads.into_iter().collect();
        latest.sort_by_key(|(_, last)| std::cmp::Reverse(*last));
        let conversation = |(thread, (last_ms, _)): (&str, _)| {
            let mut turns = book.turns.iter().rev().filter(|turn| turn.thread == thread);
            let mut tasks = book.tasks.iter();
            Conversation {
                target: turns.find_map(|turn| turn.target.clone()),
                last_ms,
                open_task: tasks.any(|task| task.closed.is_none() && task.thread == thread),
            }
        };
        latest.into_iter().take(50).map(conversation).collect()
    });
    Ok(found?.unwrap_or_default())
}

pub(crate) fn schedule_value(
    workspace: &Workspace,
    target: Option<&str>,
    now_ms: i64,
) -> Result<Option<Value>, String> {
    read(workspace, now_ms, |book| {
        let target = target
            .map(str::to_owned)
            .or_else(|| current_target(book, None));
        Schedule::of(book, target.as_deref()).to_json()
    })
}
