mod facts;
mod search;
pub(crate) mod store;
mod turn;

#[cfg(test)]
mod tests;

use std::path::Path;

use rusqlite::{OptionalExtension, params};
use serde_json::Value;

use crate::learner::HostContext;
use crate::workspace::Workspace;

pub(crate) use search::RecordRequest;
pub(crate) use turn::TurnRequest;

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
    turn::commit(&workspace, host, request, crate::learner::store::now_ms())
}

pub(crate) fn handle_record(cwd: &Path, request: RecordRequest) -> Result<Value, String> {
    let workspace = workspace_at(cwd)?;
    search::handle(&workspace, &request)
}

pub(crate) fn state_text(workspace: &Workspace, host: &HostContext, now_ms: i64) -> Option<String> {
    let conn = store::open_read(workspace).ok()??;
    let thread = turn::thread_key(host);
    let target: Option<String> = conn
        .query_row(
            "SELECT target FROM turns ORDER BY (thread = ?1) DESC, turn_no DESC LIMIT 1",
            [&thread],
            |r| r.get(0),
        )
        .optional()
        .ok()?
        .flatten();
    let any: bool = conn
        .query_row("SELECT EXISTS(SELECT 1 FROM turns)", [], |r| r.get(0))
        .ok()?;
    if !any {
        return None;
    }
    let view = crate::course_map::record_view(workspace);
    let lines = facts::state_lines(&conn, view.as_ref(), target.as_deref(), now_ms);
    (!lines.is_empty()).then(|| lines.join("\n"))
}

pub(crate) fn link_reply(
    workspace: &Workspace,
    host: &HostContext,
    event: &str,
) -> Result<(), String> {
    if store::open_read(workspace)?.is_none() {
        return Ok(());
    }
    let conn = store::open(workspace)?;
    conn.execute(
        "UPDATE turns SET reply_event = ?2
          WHERE turn_no = (SELECT max(turn_no) FROM turns WHERE thread = ?1) AND reply_event IS NULL",
        params![turn::thread_key(host), event],
    )
    .map_err(store::fail)?;
    Ok(())
}

pub(crate) fn open_task_line(workspace: &Workspace) -> Option<String> {
    let conn = store::open_read(workspace).ok()??;
    facts::open_task(&conn).map(|task| format!(" Open task: {task}."))
}

pub(crate) fn thread_uses_turn(workspace: &Workspace, host: &HostContext) -> bool {
    store::open_read(workspace)
        .ok()
        .flatten()
        .and_then(|conn| {
            conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM threads WHERE thread = ?1)
                     OR EXISTS(SELECT 1 FROM turns WHERE thread = ?1)",
                [turn::thread_key(host)],
                |r| r.get::<_, bool>(0),
            )
            .ok()
        })
        .unwrap_or(false)
}

pub(crate) fn open_lesson(
    workspace: &Workspace,
    learner: &crate::learner::LearnerStore,
    host: &HostContext,
) -> Result<(), String> {
    let conn = store::open(workspace)?;
    conn.execute(
        "INSERT OR IGNORE INTO threads(thread, opened_ms) VALUES(?1, ?2)",
        params![turn::thread_key(host), crate::learner::store::now_ms()],
    )
    .map_err(store::fail)?;
    let request_id = format!(
        "open-{}",
        crate::learner::store::new_id("b").map_err(|e| e.to_string())?
    );
    turn::bind(learner, host, &request_id)
}

pub(crate) const RECORDED_BY_TURN: &str = "This conversation records with turn: send this learner message's answer, marks, help and the task your reply sets in one turn call, before you reply. learning_step here only ends a sitting or asks for just the checks.";

pub(crate) fn records_by_turn(request: &Value) -> bool {
    [
        "observations",
        "memory_edits",
        "checkpoint",
        "event_dispositions",
        "reported_events",
    ]
    .iter()
    .any(|field| request.get(*field).is_some_and(|v| !v.is_null()))
}
