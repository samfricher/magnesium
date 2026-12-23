mod adapt;
mod carried;
mod check;
mod earlier;
mod evidence;
mod facts;
mod fit;
pub(crate) mod log;
mod lots;
mod metrics;
mod noticed;
mod old_store;
mod queue;
mod schedule;
mod search;
mod standing;
mod state;
pub(crate) mod store;
mod strikes;
mod turn;
mod untried;

#[cfg(test)]
mod links_tests;
#[cfg(test)]
mod log_tests;
#[cfg(test)]
mod lots_tests;
#[cfg(test)]
mod machine_tests;
#[cfg(test)]
mod metrics_tests;
#[cfg(test)]
mod noticed_tests;
#[cfg(test)]
mod queue_tests;
#[cfg(test)]
mod replay_tests;
#[cfg(test)]
mod rules_tests;
#[cfg(test)]
mod schedule_tests;
#[cfg(test)]
mod standing_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod untried_tests;

use std::path::Path;

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

use crate::message::HostContext;
use crate::workspace::Workspace;

pub(crate) use adapt::PlanEvidence;
pub(crate) use evidence::{Evidence as RecordEvidence, ItemEvidence};
pub(crate) use search::RecordRequest;
pub(crate) use turn::{TurnRequest, thread_key};
pub(crate) use untried::asks_what_it_uses;

pub(crate) fn evidence(
    workspace: &Workspace,
    view: Option<&crate::course_map::RecordView>,
    target: Option<&str>,
    now_ms: i64,
) -> Option<RecordEvidence> {
    let conn = store::open_read(workspace).ok()??;
    Some(evidence::read(&conn, view, target, now_ms))
}

pub(crate) fn errors(workspace: &Workspace, view: Option<&crate::course_map::RecordView>) -> Value {
    store::open_read(workspace)
        .ok()
        .flatten()
        .map(|conn| evidence::errors(&conn, view))
        .unwrap_or(Value::Null)
}

pub(crate) fn plan_evidence(workspace: &Workspace) -> Option<PlanEvidence> {
    let conn = store::open_read(workspace).ok()??;
    Some(adapt::read(&conn, None))
}

pub(crate) fn not_tried(
    workspace: &Workspace,
    view: &crate::course_map::RecordView,
    slug: &str,
    now_ms: i64,
) -> Value {
    let Some(target) = view.targets.iter().find(|t| t.slug == slug) else {
        return Value::Null;
    };
    let conn = store::open_read(workspace).ok().flatten();
    let found = schedule::untried_now(conn.as_deref(), view, target, now_ms);
    untried::to_json(view, target, &found)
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
    if (removed.is_empty() && moved.is_empty())
        || (moved.is_empty() && !store::path(workspace).is_file())
    {
        return Ok((then()?, Vec::new()));
    }
    let mut conn = store::open(workspace)?;
    let tx = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(store::fail)?;
    let moves = state::Moves::load(&tx);
    let mut answers: std::collections::BTreeMap<String, std::collections::BTreeSet<i64>> =
        Default::default();
    {
        let mut statement = tx
            .prepare("SELECT answer_no, item FROM answer_items")
            .map_err(store::fail)?;
        let rows = statement
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
            .map_err(store::fail)?;
        for row in rows {
            let (answer, item) = row.map_err(store::fail)?;
            answers.entry(moves.home(&item)).or_default().insert(answer);
        }
    }
    let mut ids: Vec<&String> = removed.iter().collect();
    for (from, _) in moved {
        if !ids.contains(&from) {
            ids.push(from);
        }
    }
    let mut rows = Vec::new();
    let mut told = Vec::new();
    for id in ids {
        let to = moved
            .iter()
            .find(|(from, _)| from == id)
            .map(|(_, to)| to.clone());
        let count = answers.get(id).map_or(0, std::collections::BTreeSet::len);
        if to.is_some() || count > 0 {
            rows.push((id.clone(), to.clone()));
        }
        if count > 0 {
            told.push(Removal {
                item: id.clone(),
                answers: count,
                moved_to: to,
            });
        }
    }
    state::write_moves(&tx, &rows, now_ms)?;
    let value = then()?;
    tx.commit().map_err(store::fail)?;
    Ok((value, told))
}

pub(crate) fn sureness(workspace: &Workspace) -> Value {
    store::open_read(workspace)
        .ok()
        .flatten()
        .map(|conn| evidence::sureness(&conn))
        .unwrap_or_else(|| json!([]))
}

pub(crate) fn sure_later(sureness: &Value) -> Value {
    evidence::sure_later(sureness).unwrap_or(Value::Null)
}

pub(crate) fn carrying(
    workspace: &Workspace,
    target: &str,
    now_ms: i64,
) -> Vec<(String, Vec<String>)> {
    let Ok(Some(found)) = schedule_value(workspace, Some(target), now_ms) else {
        return Vec::new();
    };
    found["sitting"]["queue"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| {
            let task = row["item"].as_str()?.to_owned();
            let carries: Vec<String> = row["carries"]
                .as_array()?
                .iter()
                .filter_map(|item| item.as_str().map(str::to_owned))
                .collect();
            (!carries.is_empty()).then_some((task, carries))
        })
        .collect()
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
    let workspace = workspace_at(cwd)?;
    turn::commit(&workspace, host, request, crate::study_day::now_ms())
}

pub(crate) fn handle_record(cwd: &Path, request: RecordRequest) -> Result<Value, String> {
    let workspace = workspace_at(cwd)?;
    search::handle(&workspace, &request)
}

pub(crate) fn state_text(workspace: &Workspace, host: &HostContext, now_ms: i64) -> Option<String> {
    let conn = store::open_read(workspace).ok()??;
    let thread = turn::thread_key(host);
    let any: bool = conn
        .query_row("SELECT EXISTS(SELECT 1 FROM turns)", [], |r| r.get(0))
        .ok()?;
    if !any {
        return None;
    }
    let view = crate::course_map::record_view(workspace);
    let target = schedule::current_target(&conn, view.as_ref(), Some(&thread), now_ms);
    let words = open_task_words(&conn, Some(&thread), now_ms);
    let lines = lines_of(
        workspace,
        &conn,
        view.as_ref(),
        &thread,
        target.as_deref(),
        now_ms,
        false,
    );
    let first = usize::from(!lines.is_empty());
    let mut lines = lines;
    lines.splice(first..first, words);
    (!lines.is_empty()).then(|| lines.join("\n"))
}

fn lines_of(
    workspace: &Workspace,
    conn: &rusqlite::Connection,
    view: Option<&crate::course_map::RecordView>,
    thread: &str,
    target: Option<&str>,
    now_ms: i64,
    checks_only: bool,
) -> Vec<String> {
    let mut lines = facts::state_lines(conn, view, Some(thread), target, now_ms, Some(checks_only));
    if !checks_only {
        lines.extend(adapt::sitting_lines(workspace, conn, target));
    }
    lines
}

pub(crate) struct Standing {
    pub(crate) target: Option<String>,
    pub(crate) lines: Vec<String>,
}

pub(crate) fn standing(workspace: &Workspace, host: &HostContext, now_ms: i64) -> Option<Standing> {
    let conn = store::open_read(workspace).ok()??;
    let thread = turn::thread_key(host);
    let view = crate::course_map::record_view(workspace);
    let target = schedule::current_target(&conn, view.as_ref(), Some(&thread), now_ms);
    let lines = lines_of(
        workspace,
        &conn,
        view.as_ref(),
        &thread,
        target.as_deref(),
        now_ms,
        false,
    );
    (!lines.is_empty()).then_some(Standing { target, lines })
}

pub(crate) fn carried(
    workspace: &Workspace,
    host: &HostContext,
    now_ms: i64,
    room: usize,
) -> Option<String> {
    let conn = store::open(workspace).ok()?;
    let view = crate::course_map::record_view(workspace);
    Some(carried::text(
        &conn,
        view.as_ref(),
        &turn::thread_key(host),
        now_ms,
        room,
    ))
}

pub(crate) fn opening_facts(
    workspace: &Workspace,
    host: &HostContext,
    now_ms: i64,
    checks_only: bool,
    carried: Option<String>,
) -> Option<String> {
    let conn = store::open(workspace).ok()?;
    let thread = turn::thread_key(host);
    let on_thread: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM turns WHERE thread = ?1)",
            [&thread],
            |r| r.get(0),
        )
        .ok()?;
    if carried.is_none() && on_thread && facts::sitting_start(&conn, now_ms) < now_ms {
        return None;
    }
    let view = crate::course_map::record_view(workspace);
    let target = schedule::current_target(&conn, view.as_ref(), Some(&thread), now_ms);
    let mut lines = lines_of(
        workspace,
        &conn,
        view.as_ref(),
        &thread,
        target.as_deref(),
        now_ms,
        checks_only,
    );
    match carried {
        Some(carried) => lines.push(format!("\n{carried}")),
        None => lines.extend(open_task_words(&conn, Some(&thread), now_ms)),
    }
    (!lines.is_empty()).then(|| lines.join("\n"))
}

const TASK_WORDS: usize = 600;

fn open_task_words(
    conn: &rusqlite::Connection,
    thread: Option<&str>,
    now_ms: i64,
) -> Option<String> {
    let (event, set_at): (Option<String>, i64) = conn
        .query_row(
            &format!(
                "SELECT t.reply_event, t.at_ms FROM tasks k JOIN turns t ON t.turn_no = k.turn_no
                  WHERE k.closed_turn IS NULL AND (?1 IS NULL OR {})
                  ORDER BY k.task_no DESC LIMIT 1",
                turn::tasks_of("?1", "")
            ),
            [thread],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .ok()
        .flatten()?;
    let text = log::text(conn, &event?)?;
    let chars: Vec<char> = text.trim().chars().collect();
    let kept: String = chars[chars.len().saturating_sub(TASK_WORDS)..]
        .iter()
        .collect();
    let cut = if chars.len() > TASK_WORDS { "…" } else { "" };
    let again = if crate::sittings::local_day(set_at) < crate::sittings::local_day(now_ms) {
        format!(
            " It was set {}. Ask its question again as it stands, with no recap, rule or reminder before it: what comes back unaided shows what stayed.",
            facts::when(set_at, now_ms)
        )
    } else {
        String::new()
    };
    Some(format!(
        "The reply that set the open task ended: \"{cut}{kept}\"{again}"
    ))
}

pub(crate) fn lesson_value(
    workspace: &Workspace,
    thread: Option<&str>,
) -> Result<Option<Value>, String> {
    let Some(conn) = store::open_read(workspace)? else {
        return Ok(None);
    };
    let found: Option<String> = match thread {
        Some(thread) => conn.query_row(
            "SELECT thread FROM threads WHERE thread = ?1
             UNION SELECT thread FROM turns WHERE thread = ?1
             UNION SELECT thread FROM earlier_lessons WHERE thread = ?1 LIMIT 1",
            [thread],
            |r| r.get(0),
        ),
        None => conn.query_row(
            &format!(
                "SELECT coalesce((SELECT thread FROM turns ORDER BY turn_no DESC LIMIT 1),
                                 (SELECT thread FROM {} ORDER BY {} LIMIT 1))",
                log::IN_PLACE,
                log::NEWEST_FIRST
            ),
            [],
            |r| r.get(0),
        ),
    }
    .optional()
    .map_err(store::fail)?
    .flatten();
    let Some(thread) = found else {
        return Ok(None);
    };
    let target: Option<String> = conn
        .query_row(
            "SELECT target FROM turns WHERE thread = ?1 AND target IS NOT NULL ORDER BY turn_no DESC LIMIT 1",
            [&thread],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten();
    let earlier_goal: Option<String> = conn
        .query_row(
            "SELECT goal FROM earlier_lessons WHERE thread = ?1 AND trim(goal) <> ''",
            [&thread],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten();
    let task: Option<(Option<String>, i64, i64, String)> = conn
        .query_row(
            "SELECT t.reply_event, t.at_ms, k.task_no, k.posed FROM tasks k JOIN turns t ON t.turn_no = k.turn_no
              WHERE k.closed_turn IS NULL AND k.thread = ?1
              ORDER BY k.task_no DESC LIMIT 1",
            [&thread],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()
        .ok()
        .flatten();
    let now_ms = crate::study_day::now_ms();
    let view = crate::course_map::record_view(workspace);
    let own_ids = view.as_ref().is_none_or(|view| view.items.is_empty());
    let open_task = task.and_then(|(event, at_ms, task_no, posed)| {
        let text = log::text(&conn, &event?)?;
        let check = posed != "step_supplied"
            && (can_pass(&conn, task_no, own_ids, now_ms)
                || asked_again_today(&conn, view.as_ref(), target.as_deref(), task_no, now_ms));
        Some(json!({"kind": "task", "text": text, "posed_at_ms": at_ms, "whole_reply": true, "check": check}))
    });
    let last_day: Option<String> = conn
        .query_row(
            "SELECT day FROM turns WHERE thread = ?1 ORDER BY turn_no DESC LIMIT 1",
            [&thread],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten()
        .or_else(|| log::last_day(&conn, &thread));
    let days_ago = last_day
        .as_deref()
        .and_then(|day| chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d").ok())
        .map(|day| (crate::sittings::local_day(now_ms) - day).num_days());
    Ok(Some(json!({
        "thread": thread,
        "goal": target.or(earlier_goal).unwrap_or_else(|| "Lesson".to_owned()),
        "last_day": last_day,
        "days_ago": days_ago,
        "status": "active",
        "learning_on": true,
        "steps": [],
        "open_task": open_task,
        "answers_only": facts::answers_only(&conn, facts::sitting_start(&conn, crate::study_day::now_ms())),
    })))
}

fn asked_again_today(
    conn: &Connection,
    view: Option<&crate::course_map::RecordView>,
    target: Option<&str>,
    task_no: i64,
    now_ms: i64,
) -> bool {
    let found =
        target.and_then(|slug| view.and_then(|v| v.targets.iter().find(|t| t.slug == slug)));
    let posed_ms: i64 = conn
        .query_row(
            "SELECT t.at_ms FROM tasks k JOIN turns t ON t.turn_no = k.turn_no WHERE k.task_no = ?1",
            [task_no],
            |r| r.get(0),
        )
        .unwrap_or(now_ms);
    let schedule = schedule::compute_in(
        conn,
        view,
        found,
        facts::sitting_start(conn, posed_ms),
        posed_ms,
    );
    let items: Vec<String> = conn
        .prepare("SELECT item FROM task_items WHERE task_no = ?1")
        .and_then(|mut statement| {
            statement
                .query_map([task_no], |r| r.get(0))?
                .collect::<Result<_, _>>()
        })
        .unwrap_or_default();
    items
        .iter()
        .any(|item| schedule.items.get(item).is_some_and(|plan| plan.recheck))
}

fn can_pass(conn: &Connection, task_no: i64, own_ids: bool, now_ms: i64) -> bool {
    let rollover = crate::study_day::Rollover::current();
    let items: Vec<String> = conn
        .prepare("SELECT item FROM task_items WHERE task_no = ?1")
        .and_then(|mut statement| {
            statement
                .query_map([task_no], |r| r.get(0))?
                .collect::<Result<_, _>>()
        })
        .unwrap_or_default();
    items.iter().any(|item| {
        turn::last_shown(conn, item, i64::MAX, Some(task_no))
            .is_ok_and(|shown| crate::study_day::pass_eligible(shown, now_ms, rollover))
            && !(own_ids
                && turn::named_beside(conn, item, Some(task_no), now_ms)
                    .is_ok_and(|beside| beside.is_some()))
    })
}

pub(crate) use store::{OpenedOnce, path};

pub(crate) const SCHEMA: &str = "magnesium-record/1";

pub(crate) fn info(workspace: &Workspace) -> Result<Value, String> {
    let (conn, earlier_waits) = store::open_and_say(workspace)?;
    let count = |table: &str| -> Result<i64, String> {
        conn.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
            .map_err(store::fail)
    };
    Ok(json!({
        "version": store::version(&conn)?,
        "messages": count("messages")?,
        "turns": count("turns")?,
        "answers": count("answers")?,
        "earlier_answers": count("earlier_answers")?,
        "earlier_stores": old_store::brought_in(&conn)?,
        "earlier_store_waits": earlier_waits,
    }))
}

pub(crate) fn check_owner(workspace: &Workspace) -> Result<(), String> {
    store::open_read(workspace).map(|_| ())
}

pub(crate) struct Begun {
    pub(crate) any_lesson: bool,
    pub(crate) earlier_waits: Option<String>,
}

pub(crate) fn set_up(workspace: &Workspace) -> Result<Begun, String> {
    let (conn, earlier_waits) = store::open_and_say(workspace)?;
    Ok(Begun {
        any_lesson: conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM threads) OR EXISTS(SELECT 1 FROM messages)
                     OR EXISTS(SELECT 1 FROM earlier_lessons)",
                [],
                |r| r.get(0),
            )
            .map_err(store::fail)?,
        earlier_waits,
    })
}

pub(crate) fn keep_prompt(
    workspace: &Workspace,
    host: &HostContext,
    message: &crate::message::NewMessage,
    now_ms: i64,
) -> Result<String, String> {
    let conn = store::open(workspace)?;
    let kept = log::capture(
        &conn,
        host,
        message,
        crate::message::Origin::HostObserved,
        now_ms,
    )?;
    let view = crate::course_map::record_view(workspace);
    let target =
        schedule::current_target(&conn, view.as_ref(), Some(&turn::thread_key(host)), now_ms);
    draw(workspace, &conn, view.as_ref(), target.as_deref(), now_ms);
    Ok(kept)
}

fn draw(
    workspace: &Workspace,
    conn: &Connection,
    view: Option<&crate::course_map::RecordView>,
    target: Option<&str>,
    now_ms: i64,
) {
    if let Err(error) = lots::begin_day(conn, view, target, now_ms) {
        let _ = crate::problems::note(
            workspace,
            crate::problems::Sender::Tutor,
            Some(&format!("today's lots were not drawn: {error}")),
            now_ms,
        );
    }
}

pub(crate) fn keep_reply(
    workspace: &Workspace,
    host: &HostContext,
    key: &str,
    text: &str,
) -> Result<(), String> {
    let Some(conn) = in_lesson(workspace, host)? else {
        return Ok(());
    };
    let captured = log::capture(
        &conn,
        host,
        &crate::message::NewMessage {
            key: key.to_owned(),
            speaker: crate::message::Speaker::Tutor,
            kind: crate::message::DELIVERY.into(),
            text: text.to_owned(),
            metadata: crate::message::Metadata {
                delivery: Some("observed".into()),
                ..Default::default()
            },
        },
        crate::message::Origin::HostObserved,
        crate::study_day::now_ms(),
    );
    let event = match captured {
        Err(error) if error.starts_with(ALREADY_KEPT) => {
            return aside(&conn, host, key, text, crate::study_day::now_ms());
        }
        captured => captured?,
    };
    conn.execute(
        "UPDATE turns SET reply_event = ?2
          WHERE turn_no = (SELECT max(turn_no) FROM turns WHERE thread = ?1) AND reply_event IS NULL",
        params![turn::thread_key(host), event],
    )
    .map_err(store::fail)?;
    Ok(())
}

pub(crate) fn keep_aside(
    workspace: &Workspace,
    host: &HostContext,
    key: &str,
    text: &str,
) -> Result<(), String> {
    let Some(conn) = in_lesson(workspace, host)? else {
        return Ok(());
    };
    aside(&conn, host, key, text, crate::study_day::now_ms())
}

pub(crate) fn keep_replies_cut_short(
    workspace: &Workspace,
    host: &HostContext,
    said: Vec<(String, crate::asides::Said)>,
) -> Result<(), String> {
    if said.is_empty() {
        return Ok(());
    }
    let Some(conn) = in_lesson(workspace, host)? else {
        return Ok(());
    };
    let opened: Option<i64> = conn
        .query_row(
            "SELECT min(captured_ms) FROM messages WHERE host_kind = ?1 AND host_thread_id = ?2",
            params![host.host_kind, host.host_thread_id],
            |r| r.get(0),
        )
        .map_err(store::fail)?;
    for (key, said) in said {
        let kept: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM messages WHERE host_kind = ?1 AND host_thread_id = ?2
                                 AND external_event_key = ?3 AND speaker = 'tutor')",
                params![host.host_kind, host.host_thread_id, key],
                |r| r.get(0),
            )
            .map_err(store::fail)?;
        let at_ms = said.at_ms.unwrap_or_else(crate::study_day::now_ms);
        if !kept && opened.is_some_and(|opened| at_ms >= opened) {
            aside(&conn, host, &key, &said.words, at_ms)?;
        }
    }
    Ok(())
}

pub(crate) fn under_way(workspace: &Workspace) -> bool {
    store::open_read(workspace)
        .ok()
        .flatten()
        .is_some_and(|conn| {
            conn.query_row("SELECT EXISTS(SELECT 1 FROM turns)", [], |r| r.get(0))
                .unwrap_or(false)
        })
}

const ALREADY_KEPT: &str = "event_key_conflict";
const MOST_ASIDES: usize = 40;

fn aside(
    conn: &Connection,
    host: &HostContext,
    key: &str,
    text: &str,
    at_ms: i64,
) -> Result<(), String> {
    for nth in 1..=MOST_ASIDES {
        let kept = log::capture(
            conn,
            host,
            &crate::message::NewMessage {
                key: if nth == 1 {
                    key.to_owned()
                } else {
                    format!("{key}:{nth}")
                },
                speaker: crate::message::Speaker::Tutor,
                kind: crate::message::ASIDE.into(),
                text: text.to_owned(),
                metadata: crate::message::Metadata::default(),
            },
            crate::message::Origin::HostObserved,
            at_ms,
        );
        match kept {
            Err(error) if error.starts_with(ALREADY_KEPT) => {}
            kept => return kept.map(drop),
        }
    }
    Ok(())
}

fn in_lesson(workspace: &Workspace, host: &HostContext) -> Result<Option<store::Record>, String> {
    if store::open_read(workspace)?.is_none() {
        return Ok(None);
    }
    let conn = store::open(workspace)?;
    Ok(log::lesson_open(&conn, host)?.then_some(conn))
}

pub(crate) fn turn_facts(
    workspace: &Workspace,
    host: &HostContext,
    now_ms: i64,
    checks_only: bool,
) -> Vec<(&'static str, String)> {
    let Some(conn) = store::open_read(workspace).ok().flatten() else {
        return facts::requests_fact(None, &[], &[]).into_iter().collect();
    };
    let view = crate::course_map::record_view(workspace);
    facts::turn_facts(
        &conn,
        view.as_ref(),
        &turn::thread_key(host),
        now_ms,
        checks_only,
    )
}

pub(crate) fn lesson_open(workspace: &Workspace, host: &HostContext) -> Result<bool, String> {
    match store::open_read(workspace)? {
        Some(conn) => log::lesson_open(&conn, host),
        None => Ok(false),
    }
}

pub(crate) fn open_lesson(workspace: &Workspace, host: &HostContext) -> Result<(), String> {
    log::open_lesson(&*store::open(workspace)?, host, crate::study_day::now_ms())
}

pub(crate) fn closing(workspace: &Workspace, now_ms: i64) -> Option<crate::closing::Closing> {
    let conn = store::open_read(workspace).ok()??;
    let view = crate::course_map::record_view(workspace);
    let target = schedule::current_target(&conn, view.as_ref(), None, now_ms);
    schedule::closing(&conn, view.as_ref(), target.as_deref(), now_ms)
}

pub(crate) fn print_schedule(
    target: Option<&str>,
    as_of: Option<&str>,
    as_json: bool,
    fit_first: bool,
) -> std::process::ExitCode {
    let result = (|| -> Result<Value, String> {
        let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
        let workspace = workspace_at(&cwd)?;
        let now_ms = match as_of {
            Some(text) => chrono::DateTime::parse_from_rfc3339(text)
                .map_err(|e| format!("--as-of {text}: {e}"))?
                .timestamp_millis(),
            None => crate::study_day::now_ms(),
        };
        if fit_first && store::open_read(&workspace)?.is_some() {
            fit::run(&mut *store::open(&workspace)?, now_ms)?;
        }
        Ok(schedule_value(&workspace, target, now_ms)?
            .unwrap_or_else(|| serde_json::json!({"record": "none"})))
    })();
    match result {
        Ok(value) if as_json => {
            println!(
                "{}",
                serde_json::to_string_pretty(&value).unwrap_or_default()
            );
            std::process::ExitCode::SUCCESS
        }
        Ok(value) => {
            println!("{}", schedule::text(&value));
            std::process::ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("magnesium schedule: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}

pub(crate) fn metrics_value(workspace: &Workspace, now_ms: i64) -> Result<Value, String> {
    let Some(conn) = store::open_read(workspace)? else {
        return Ok(serde_json::json!({"record": "none"}));
    };
    let empty: bool = conn
        .query_row("SELECT NOT EXISTS(SELECT 1 FROM turns)", [], |r| r.get(0))
        .map_err(store::fail)?;
    if empty {
        return Ok(serde_json::json!({"record": "none"}));
    }
    let view = crate::course_map::record_view(workspace);
    Ok(metrics::read(&conn, view.as_ref(), now_ms))
}

pub(crate) fn by_hand(
    change: impl FnOnce(&Workspace, i64) -> Result<Value, String>,
) -> std::process::ExitCode {
    let done = std::env::current_dir()
        .map_err(|e| e.to_string())
        .and_then(|cwd| workspace_at(&cwd))
        .and_then(|workspace| change(&workspace, crate::study_day::now_ms()));
    match done {
        Ok(value) => {
            println!("{value}");
            std::process::ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("magnesium: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}

pub(crate) fn strike_by_hand(
    workspace: &Workspace,
    line: Option<i64>,
    explained: Option<(i64, String)>,
    struck: bool,
    now_ms: i64,
) -> Result<Value, String> {
    let mut conn = store::open(workspace)?;
    let item = match (line, explained) {
        (Some(line), _) => noticed::strike(&mut conn, line, struck, now_ms)?,
        (None, Some((turn, item))) => noticed::strike_form(&mut conn, turn, &item, struck, now_ms)?,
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
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(store::fail)?;
    if let Some(words) = add {
        standing::add(&tx, None, words, every_course, false, now_ms)?;
    }
    let ending = match (end, moved) {
        (Some(id), _) => standing::end(&tx, id, now_ms)?.1,
        (None, Some(id)) => standing::rescope(&tx, id, every_course, now_ms)?.1,
        (None, None) => standing::Ending::default(),
    };
    tx.commit().map_err(store::fail)?;
    ending.finish(now_ms)?;
    Ok(json!({"standing": standing::to_json(Some(&conn))}))
}

pub(crate) fn print_metrics(as_json: bool) -> std::process::ExitCode {
    let result = (|| -> Result<Value, String> {
        let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
        metrics_value(&workspace_at(&cwd)?, crate::study_day::now_ms())
    })();
    match result {
        Ok(value) if as_json => {
            println!(
                "{}",
                serde_json::to_string_pretty(&value).unwrap_or_default()
            );
            std::process::ExitCode::SUCCESS
        }
        Ok(value) => {
            println!("{}", metrics::text(&value));
            std::process::ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("magnesium metrics: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}

pub(crate) fn answer_rows(
    workspace: &Workspace,
    now_ms: i64,
) -> Result<Option<Vec<Value>>, String> {
    let Some(conn) = store::open_read(workspace)? else {
        return Ok(None);
    };
    let view = crate::course_map::record_view(workspace);
    let slug = schedule::current_target(&conn, view.as_ref(), None, now_ms);
    let target = slug
        .as_deref()
        .and_then(|slug| view.as_ref()?.targets.iter().find(|t| t.slug == slug));
    let start = facts::sitting_start(&conn, now_ms);
    let plan = schedule::compute_in(&conn, view.as_ref(), target, start, now_ms);
    let pass_day = schedule::pass_day_of(&conn, now_ms);
    let moves = state::Moves::load(&conn);
    let mut statement = conn
        .prepare(
            "SELECT a.answer_no, a.answer_id, i.item, a.at_ms, a.kind, a.test, a.ref, a.help,
                    a.confidence, i.mark, i.outcome, t.learner_event, i.source, k.ref, i.error, a.day
               FROM marks i JOIN answers a ON a.answer_no = i.answer_no
               JOIN turns t ON t.turn_no = a.turn_no
               LEFT JOIN tasks k ON k.task_no = a.task_no
              WHERE a.at_ms <= ?1
              ORDER BY a.at_ms, a.answer_no, i.item",
        )
        .map_err(store::fail)?;
    let found = statement
        .query_map([now_ms], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, Option<String>>(5)?,
                r.get::<_, Option<String>>(6)?,
                r.get::<_, String>(7)?,
                r.get::<_, Option<String>>(8)?,
                r.get::<_, String>(9)?,
                r.get::<_, String>(10)?,
                r.get::<_, Option<String>>(11)?,
                r.get::<_, Option<String>>(12)?,
                r.get::<_, Option<String>>(13)?,
                r.get::<_, Option<String>>(14)?,
                r.get::<_, Option<String>>(15)?,
            ))
        })
        .map_err(store::fail)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(store::fail)?;
    let corrected: std::collections::BTreeSet<(i64, String)> = conn
        .prepare("SELECT DISTINCT answer_no, item FROM corrections")
        .and_then(|mut statement| {
            statement
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect()
        })
        .map_err(store::fail)?;
    let notes: std::collections::BTreeMap<(i64, String), String> = conn
        .prepare("SELECT answer_no, item, text FROM notes")
        .and_then(|mut statement| {
            statement
                .query_map([], |r| Ok(((r.get(0)?, r.get(1)?), r.get(2)?)))?
                .collect()
        })
        .map_err(store::fail)?;
    let mut before: std::collections::BTreeMap<String, Vec<crate::pass_receipts::Miss>> =
        Default::default();
    let mut pass_rows: std::collections::BTreeMap<String, Vec<usize>> = Default::default();
    let mut rows = Vec::new();
    for (
        answer_no,
        answer_id,
        item,
        at_ms,
        kind,
        test,
        reference,
        help,
        confidence,
        mark,
        outcome,
        _,
        source,
        task,
        error,
        kept_day,
    ) in &found
    {
        let home = moves.home(item);
        let pass = pass_day.get(&(*answer_no, home.clone())).copied();
        if pass.is_some() {
            pass_rows.entry(home.clone()).or_default().push(rows.len());
        }
        let title = view
            .as_ref()
            .and_then(|v| v.items.get(item).or_else(|| v.items.get(&home)))
            .cloned()
            .unwrap_or_else(|| item.clone());
        let on_test = kind == "test";
        let asked = (if on_test {
            None
        } else {
            reference.clone().or_else(|| task.clone())
        })
        .filter(|q| !q.trim().is_empty() && q != item)
        .unwrap_or_else(|| title.clone());
        rows.push(json!({
            "attempt_id": format!("{answer_id}:{item}"),
            "answered_at": crate::attempts::local_time(*at_ms),
            "question": asked,
            "paper": if on_test { test.clone() } else { None },
            "paper_question": if on_test { reference.clone() } else { None },
            "mark": if mark == "blank" { "wrong" } else { mark.as_str() },
            "marks": Value::Null,
            "out_of": Value::Null,
            "help": help,
            "confidence": confidence,
            "cold": outcome == "pass",
            "seconds": Value::Null,
            "label": title,
            "kind": Value::Null,
            "no_start": false,
            "from": "record",
            "item": item,
            "outcome": outcome,
            "error": error,
            "source": source,
            "pass": pass,
            "corrected": corrected.contains(&(*answer_no, item.clone())),
        }));
        let day = kept_day
            .as_deref()
            .and_then(|day| chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d").ok())
            .unwrap_or_else(|| crate::sittings::local_day(*at_ms));
        if let Some(row) = rows.last_mut() {
            row["day"] = json!(day.to_string());
        }
        let earlier = before.entry(item.clone()).or_default();
        if pass.is_some() {
            let receipt = crate::pass_receipts::Receipt {
                miss: earlier
                    .iter()
                    .rev()
                    .find(|answer| answer.mark != "right")
                    .cloned(),
                days: earlier
                    .last()
                    .map(|answer| (day - answer.day).num_days())
                    .filter(|days| *days > 0),
            };
            if receipt.miss.is_some() || receipt.days.is_some() {
                let row = rows.len() - 1;
                rows[row]["receipt"] = json!(receipt.text());
            }
        }
        earlier.push(crate::pass_receipts::Miss {
            day,
            label: notes
                .get(&(*answer_no, item.clone()))
                .map(|note| note.trim().trim_end_matches('.').to_owned())
                .filter(|note| !note.is_empty())
                .unwrap_or_else(|| title.clone()),
            mark: if mark == "blank" {
                "wrong".to_owned()
            } else {
                mark.clone()
            },
            paper: if on_test { test.clone() } else { None },
        });
    }
    for (item, at) in pass_rows {
        let Some(found) = plan.items.get(&item).filter(|p| p.on_list()) else {
            continue;
        };
        for row in &at {
            rows[*row]["needed"] = json!(found.needed);
        }
        let Some(last) = at.last().copied() else {
            continue;
        };
        if let Some(day) = found.due {
            rows[last]["next_day"] = json!(day.to_string());
        }
        rows[last]["settled"] = json!(found.settled);
        rows[last]["new_setting"] = json!(found.new_setting_needed);
    }
    Ok(Some(rows))
}

pub(crate) fn struck_rows(workspace: &Workspace) -> Result<Vec<Value>, String> {
    let Some(conn) = store::open_read(workspace)? else {
        return Ok(Vec::new());
    };
    let view = crate::course_map::record_view(workspace);
    strikes::struck(&conn)?
        .into_iter()
        .map(|row| {
            let title = view
                .as_ref()
                .and_then(|v| v.items.get(&row.item))
                .unwrap_or(&row.item);
            let on_test = row.test.is_some();
            let asked = row
                .reference
                .as_ref()
                .filter(|asked| !on_test && !asked.trim().is_empty() && **asked != row.item)
                .unwrap_or(title);
            Ok(json!({
                "attempt_id": format!("{}:{}", row.answer, row.item),
                "answered_at": crate::attempts::local_time(row.at_ms),
                "question": asked,
                "paper": row.test,
                "paper_question": row.reference.as_ref().filter(|_| on_test),
                "mark": if row.mark == "blank" { "wrong" } else { row.mark.as_str() },
                "marks": Value::Null,
                "out_of": Value::Null,
                "help": row.help,
                "confidence": row.confidence,
                "cold": false,
                "seconds": Value::Null,
                "label": title,
                "kind": Value::Null,
                "no_start": false,
                "from": "record",
                "item": row.item,
                "source": row.source,
                "day": row.day,
                "struck": true,
            }))
        })
        .collect()
}

pub(crate) fn strike(
    workspace: &Workspace,
    answer: &str,
    struck: bool,
    now_ms: i64,
) -> Result<bool, String> {
    let own_ids = !crate::course_map::names_items(workspace);
    strikes::strike(
        &mut *store::open(workspace)?,
        answer,
        struck,
        own_ids,
        now_ms,
    )
}

fn conversation_of(workspace: &Workspace, answer: &str) -> Option<String> {
    let thread: String = store::open_read(workspace)
        .ok()??
        .query_row(
            "SELECT t.thread FROM main.answers a JOIN main.turns t ON t.turn_no = a.turn_no WHERE a.answer_id = ?1",
            [answer.trim()],
            |r| r.get(0),
        )
        .ok()?;
    thread.rsplit_once(':').map(|(_, id)| id.to_owned())
}

pub(crate) fn print_strike(answer: &str, struck: bool) -> std::process::ExitCode {
    let result = std::env::current_dir()
        .map_err(|e| e.to_string())
        .and_then(|cwd| workspace_at(&cwd))
        .and_then(|workspace| {
            let changed = strike(&workspace, answer, struck, crate::study_day::now_ms())?;
            Ok((changed, conversation_of(&workspace, answer)))
        });
    match result {
        Ok((changed, conversation)) => {
            println!(
                "{}",
                json!({"struck": struck, "changed": changed, "conversation": conversation})
            );
            std::process::ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("magnesium: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}

pub(crate) fn earlier_answers(workspace: &Workspace) -> Result<Vec<Value>, String> {
    earlier::rows(workspace)
}

pub(crate) struct Conversation {
    pub(crate) target: Option<String>,
    pub(crate) last_ms: i64,
    pub(crate) open_task: bool,
}

pub(crate) fn conversations(workspace: &Workspace) -> Result<Vec<Conversation>, String> {
    let Some(conn) = store::open_read(workspace)? else {
        return Ok(Vec::new());
    };
    let mut statement = conn
        .prepare(
            "SELECT (SELECT u.target FROM turns u WHERE u.thread = t.thread AND u.target IS NOT NULL
                      ORDER BY u.turn_no DESC LIMIT 1),
                    max(t.at_ms),
                    EXISTS(SELECT 1 FROM tasks k WHERE k.thread = t.thread AND k.closed_turn IS NULL)
               FROM turns t GROUP BY t.thread ORDER BY max(t.at_ms) DESC, max(t.turn_no) DESC LIMIT 50",
        )
        .map_err(store::fail)?;
    statement
        .query_map([], |r| {
            Ok(Conversation {
                target: r.get(0)?,
                last_ms: r.get(1)?,
                open_task: r.get(2)?,
            })
        })
        .map_err(store::fail)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(store::fail)
}

pub(crate) fn schedule_value(
    workspace: &Workspace,
    target: Option<&str>,
    now_ms: i64,
) -> Result<Option<Value>, String> {
    let Some(conn) = store::open_read(workspace)? else {
        return Ok(None);
    };
    let view = crate::course_map::record_view(workspace);
    let target = target
        .map(str::to_owned)
        .or_else(|| schedule::current_target(&conn, view.as_ref(), None, now_ms));
    Ok(Some(schedule::to_json(
        &conn,
        view.as_ref(),
        target.as_deref(),
        now_ms,
    )))
}

pub(crate) fn exported<T>(
    workspace: &Workspace,
    read: impl FnOnce(&Connection) -> Result<T, String>,
) -> Result<Option<T>, String> {
    let Some(conn) = store::open_read(workspace)? else {
        return Ok(None);
    };
    let snapshot = conn.unchecked_transaction().map_err(store::fail)?;
    read(&snapshot).map(Some)
}
