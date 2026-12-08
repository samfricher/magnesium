use std::collections::BTreeMap;
use std::time::Duration;

use rusqlite::{Connection, OpenFlags, TransactionBehavior, params};
use serde_json::{Value, json};

use super::store::{self, fail};
use crate::workspace::Workspace;

#[derive(Clone, Debug, PartialEq)]
struct State {
    mark: String,
    marks: Option<f64>,
    help: String,
    cold: bool,
    slow: bool,
    kind: Option<String>,
    no_start: bool,
}

struct Older {
    answer: String,
    answered_ms: i64,
    question: String,
    paper: Option<String>,
    paper_question: Option<String>,
    label: String,
    out_of: Option<f64>,
    confidence: Option<String>,
    seconds: Option<i64>,
    learner_event: Option<String>,
    observation: Option<String>,
    session: Option<String>,
    state: State,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Imported {
    pub(crate) answers: usize,
    pub(crate) corrections: usize,
}

fn older(workspace: &Workspace) -> Result<Vec<Older>, String> {
    let path = workspace.store_path();
    crate::workspace::reject_symlink_components(&path, workspace.control()).map_err(fail)?;
    if crate::learner::store::needs_upgrade(&path).map_err(fail)? {
        return Ok(Vec::new());
    }
    if !std::fs::symlink_metadata(&path).is_ok_and(|found| found.is_file() && found.len() > 0) {
        return Ok(Vec::new());
    }
    let conn =
        Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(fail)?;
    conn.busy_timeout(Duration::from_secs(2)).map_err(fail)?;
    let (owner, version): (String, i64) = conn
        .query_row(
            "SELECT workspace_id, schema_version FROM workspace_meta WHERE singleton = 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(fail)?;
    if version != crate::learner::store::SCHEMA_VERSION {
        return Err(fail(
            "the answers kept before this record are in a form this version cannot read",
        ));
    }
    if owner != workspace.id().map_err(fail)? {
        return Err(fail(
            "the answers kept before this record belong to another study folder",
        ));
    }
    let mut statement = conn
        .prepare(
            "SELECT attempt_id, answered_at_ms, question, paper, paper_question, label, mark, marks,
                    out_of, help, confidence, cold, slow, seconds, problem_kind, no_start,
                    response_event_id, observation_id, session_id
               FROM attempts ORDER BY answered_at_ms, attempt_no",
        )
        .map_err(fail)?;
    statement
        .query_map([], |r| {
            Ok(Older {
                answer: r.get(0)?,
                answered_ms: r.get(1)?,
                question: r.get(2)?,
                paper: r.get(3)?,
                paper_question: r.get(4)?,
                label: r.get(5)?,
                out_of: r.get(8)?,
                confidence: r.get(10)?,
                seconds: r.get(13)?,
                learner_event: r.get(16)?,
                observation: r.get(17)?,
                session: r.get(18)?,
                state: State {
                    mark: r.get(6)?,
                    marks: r.get(7)?,
                    help: r.get(9)?,
                    cold: r.get(11)?,
                    slow: r.get(12)?,
                    kind: r.get(14)?,
                    no_start: r.get(15)?,
                },
            })
        })
        .map_err(fail)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(fail)
}

fn kept(conn: &Connection) -> bool {
    conn.query_row(
        "SELECT count(*) = 2 FROM sqlite_master
          WHERE type = 'table' AND name IN ('earlier_answers', 'earlier_corrections')",
        [],
        |r| r.get(0),
    )
    .unwrap_or(false)
}

const AS_IT_STANDS: &str = "
  FROM earlier_answers a
  LEFT JOIN earlier_corrections c ON c.answer = a.answer
   AND c.correction_no = (SELECT max(d.correction_no) FROM earlier_corrections d WHERE d.answer = a.answer)";

fn states(conn: &Connection) -> Result<BTreeMap<String, State>, String> {
    if !kept(conn) {
        return Ok(BTreeMap::new());
    }
    let mut statement = conn
        .prepare(&format!(
            "SELECT a.answer, coalesce(c.mark, a.mark),
                    CASE WHEN c.correction_no IS NULL THEN a.marks ELSE c.marks END,
                    coalesce(c.help, a.help), coalesce(c.cold, a.cold), coalesce(c.slow, a.slow),
                    CASE WHEN c.correction_no IS NULL THEN a.kind ELSE c.kind END,
                    coalesce(c.no_start, a.no_start){AS_IT_STANDS}"
        ))
        .map_err(fail)?;
    statement
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                State {
                    mark: r.get(1)?,
                    marks: r.get(2)?,
                    help: r.get(3)?,
                    cold: r.get(4)?,
                    slow: r.get(5)?,
                    kind: r.get(6)?,
                    no_start: r.get(7)?,
                },
            ))
        })
        .map_err(fail)?
        .collect::<Result<_, _>>()
        .map_err(fail)
}

pub(crate) fn import(workspace: &Workspace, now_ms: i64) -> Result<Imported, String> {
    let older = older(workspace)?;
    if older.is_empty() {
        return Ok(Imported::default());
    }
    let held = match store::open_read(workspace)? {
        Some(conn) => states(&conn)?,
        None => BTreeMap::new(),
    };
    if older
        .iter()
        .all(|row| held.get(&row.answer) == Some(&row.state))
    {
        return Ok(Imported::default());
    }
    let mut conn = store::open(workspace)?;
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(fail)?;
    let held = states(&tx)?;
    let mut imported = Imported::default();
    for row in &older {
        let state = &row.state;
        match held.get(&row.answer) {
            None => {
                tx.execute(
                    "INSERT INTO earlier_answers(answer, answered_ms, question, paper, paper_question, label,
                            mark, marks, out_of, help, confidence, cold, slow, seconds, kind, no_start,
                            learner_event, observation, session, imported_ms)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20)",
                    params![
                        row.answer,
                        row.answered_ms,
                        row.question,
                        row.paper,
                        row.paper_question,
                        row.label,
                        state.mark,
                        state.marks,
                        row.out_of,
                        state.help,
                        row.confidence,
                        state.cold,
                        state.slow,
                        row.seconds,
                        state.kind,
                        state.no_start,
                        row.learner_event,
                        row.observation,
                        row.session,
                        now_ms
                    ],
                )
                .map_err(fail)?;
                imported.answers += 1;
            }
            Some(standing) if standing != state => {
                tx.execute(
                    "INSERT INTO earlier_corrections(answer, mark, marks, help, cold, slow, kind, no_start, imported_ms)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                    params![
                        row.answer,
                        state.mark,
                        state.marks,
                        state.help,
                        state.cold,
                        state.slow,
                        state.kind,
                        state.no_start,
                        now_ms
                    ],
                )
                .map_err(fail)?;
                imported.corrections += 1;
            }
            Some(_) => {}
        }
    }
    tx.commit().map_err(fail)?;
    Ok(imported)
}

pub(crate) fn read(conn: &Connection) -> Result<Vec<Value>, String> {
    if !kept(conn) {
        return Ok(Vec::new());
    }
    let mut statement = conn
        .prepare(&format!(
            "SELECT a.answer, a.answered_ms, a.question, a.paper, a.paper_question, coalesce(c.mark, a.mark),
                    CASE WHEN c.correction_no IS NULL THEN a.marks ELSE c.marks END, a.out_of,
                    coalesce(c.help, a.help), a.confidence, coalesce(c.cold, a.cold), a.seconds, a.label,
                    a.observation, a.learner_event, a.session,
                    CASE WHEN c.correction_no IS NULL THEN a.kind ELSE c.kind END,
                    coalesce(c.no_start, a.no_start){AS_IT_STANDS}
              WHERE a.learner_event IS NULL
                 OR a.learner_event NOT IN (SELECT learner_event FROM turns WHERE learner_event IS NOT NULL)
              ORDER BY a.answered_ms, a.rowid"
        ))
        .map_err(fail)?;
    statement
        .query_map([], |r| {
            Ok(json!({
                "attempt_id": r.get::<_, String>(0)?,
                "answered_at": crate::attempts::local_time(r.get(1)?),
                "question": r.get::<_, String>(2)?,
                "paper": r.get::<_, Option<String>>(3)?,
                "paper_question": r.get::<_, Option<String>>(4)?,
                "mark": r.get::<_, String>(5)?,
                "marks": r.get::<_, Option<f64>>(6)?,
                "out_of": r.get::<_, Option<f64>>(7)?,
                "help": r.get::<_, String>(8)?,
                "confidence": r.get::<_, Option<String>>(9)?,
                "cold": r.get::<_, bool>(10)?,
                "seconds": r.get::<_, Option<i64>>(11)?,
                "label": r.get::<_, String>(12)?,
                "observation_id": r.get::<_, Option<String>>(13)?,
                "response_event_id": r.get::<_, Option<String>>(14)?,
                "session_id": r.get::<_, Option<String>>(15)?,
                "kind": r.get::<_, Option<String>>(16)?,
                "no_start": r.get::<_, bool>(17)?,
            }))
        })
        .map_err(fail)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(fail)
}

pub(crate) fn rows(workspace: &Workspace) -> Result<Vec<Value>, String> {
    import(workspace, crate::learner::store::now_ms())?;
    match store::open_read(workspace)? {
        Some(conn) => read(&conn),
        None => Ok(Vec::new()),
    }
}
