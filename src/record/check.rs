use std::collections::BTreeMap;

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

use super::turn::{Committed, Mark, TurnRequest};

const HARNESS: &str = include_str!("check.py");
const EXPR_BYTES: usize = 400;
const SCRIPT_BYTES: usize = 4000;
const TASK_TEXT_BYTES: usize = 2000;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Expr,
    Script,
}

impl Kind {
    fn word(self) -> &'static str {
        match self {
            Kind::Expr => "expr",
            Kind::Script => "script",
        }
    }

    fn field(self) -> &'static str {
        match self {
            Kind::Expr => "check_expr",
            Kind::Script => "check_script",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Check {
    pub(crate) kind: Kind,
    pub(crate) source: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Verdict {
    Pass,
    Fail,
    Error,
}

impl Verdict {
    pub(crate) fn word(self) -> &'static str {
        match self {
            Verdict::Pass => "pass",
            Verdict::Fail => "fail",
            Verdict::Error => "error",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Judged {
    pub(crate) verdict: Verdict,
    pub(crate) expected: Option<String>,
    pub(crate) why: Option<String>,
}

impl Judged {
    fn unread(why: &str) -> Self {
        Judged {
            verdict: Verdict::Error,
            expected: None,
            why: Some(why.to_owned()),
        }
    }
}

pub(crate) enum Posed {
    Kept(String),
    Refused(String),
    Unavailable,
}

pub(crate) enum Job<'a> {
    Pose(&'a Check),
    Judge(&'a Check, &'a str),
}

pub(crate) enum Done {
    Posed(Posed),
    Judged(Judged),
}

fn given(text: Option<&str>) -> Option<&str> {
    text.map(str::trim).filter(|t| !t.is_empty())
}

fn chosen(expr: Option<&str>, script: Option<&str>) -> Option<Check> {
    if let Some(source) = given(expr) {
        return Some(Check {
            kind: Kind::Expr,
            source: source.to_owned(),
        });
    }
    given(script)?;
    Some(Check {
        kind: Kind::Script,
        source: script.unwrap_or_default().to_owned(),
    })
}

fn sized(place: &str, expr: Option<&str>, script: Option<&str>) -> Result<(), String> {
    if given(expr).is_some() && given(script).is_some() {
        return Err(format!(
            "turn: {place} takes check_expr or check_script, not both"
        ));
    }
    if expr.is_some_and(|t| t.len() > EXPR_BYTES || t.trim().contains('\n')) {
        return Err(format!(
            "turn: check_expr on {place} is one expression on one line, at most {EXPR_BYTES} bytes; use check_script for more"
        ));
    }
    if script.is_some_and(|t| t.len() > SCRIPT_BYTES) {
        return Err(format!(
            "turn: check_script on {place} is at most {SCRIPT_BYTES} bytes"
        ));
    }
    Ok(())
}

pub(crate) fn shape(request: &TurnRequest) -> Result<(), String> {
    if let Some(task) = request.reply.as_ref().and_then(|r| r.task.as_ref()) {
        let place = format!("task {}", task.reference.trim());
        sized(
            &place,
            task.check_expr.as_deref(),
            task.check_script.as_deref(),
        )?;
        if task
            .text
            .as_ref()
            .is_some_and(|t| t.len() > TASK_TEXT_BYTES)
        {
            return Err(format!(
                "turn: the text of {place} is longer than a task ({TASK_TEXT_BYTES} bytes)"
            ));
        }
    }
    for opening in &request.opening {
        sized(
            &format!("opening task {}", opening.reference.trim()),
            opening.check_expr.as_deref(),
            opening.check_script.as_deref(),
        )?;
    }
    if request
        .answers
        .iter()
        .any(|a| a.expr.as_ref().is_some_and(|e| e.len() > EXPR_BYTES))
    {
        return Err(format!(
            "turn: expr is the learner's final answer as one expression, at most {EXPR_BYTES} bytes; leave it out for prose"
        ));
    }
    Ok(())
}

fn brief(text: &str, chars: usize) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() <= chars {
        return text;
    }
    format!("{}…", text.chars().take(chars).collect::<String>())
}

fn python_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if c.is_ascii_graphic() || c == ' ' => out.push(c),
            c if (c as u32) <= 0xffff => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push_str(&format!("\\U{:08x}", c as u32)),
        }
    }
    out.push('"');
    out
}

pub(crate) fn run(jobs: &[Job<'_>]) -> Vec<Done> {
    if jobs.is_empty() {
        return Vec::new();
    }
    let unavailable = || -> Vec<Done> {
        jobs.iter()
            .map(|job| match job {
                Job::Pose(_) => Done::Posed(Posed::Unavailable),
                Job::Judge(..) => Done::Judged(Judged::unread("the check could not run here")),
            })
            .collect()
    };
    let Ok(nonce) = crate::workspace::os_random_hex(12) else {
        return unavailable();
    };
    let nonce = format!("mg{nonce}:");
    let payload = json!({
        "nonce": nonce,
        "jobs": jobs.iter().map(|job| match job {
            Job::Pose(check) => json!({"mode": format!("pose_{}", check.kind.word()), "check": check.source}),
            Job::Judge(check, answer) => json!({"mode": format!("judge_{}", check.kind.word()), "check": check.source, "answer": answer}),
        }).collect::<Vec<_>>(),
    });
    let code = format!(
        "{HARNESS}\n_magnesium_check({})\n",
        python_text(&payload.to_string())
    );
    let Ok(ran) = crate::compute::run_harness(code) else {
        return unavailable();
    };
    let mut found: BTreeMap<usize, Value> = BTreeMap::new();
    for line in ran["stdout"].as_str().unwrap_or_default().lines() {
        if let Some((index, body)) = line
            .strip_prefix(nonce.as_str())
            .and_then(|rest| rest.split_once(':'))
            && let Ok(index) = index.parse::<usize>()
            && let Ok(value) = serde_json::from_str::<Value>(body)
        {
            found.insert(index, value);
        }
    }
    let timed_out = ran["timed_out"] == true;
    let text = |value: &Value, key: &str| value[key].as_str().map(|t| brief(t, 300));
    jobs.iter()
        .enumerate()
        .map(|(index, job)| {
            let result = found.get(&index);
            match job {
                Job::Pose(check) => Done::Posed(match result {
                    Some(value) if value["ok"] == true => match text(value, "expected") {
                        Some(expected) => Posed::Kept(expected),
                        None => {
                            Posed::Refused(format!("{} gave no expected value", check.kind.field()))
                        }
                    },
                    Some(value) if value["unavailable"] == true => Posed::Unavailable,
                    Some(value) => Posed::Refused(
                        text(value, "why")
                            .unwrap_or_else(|| format!("{} did not run", check.kind.field())),
                    ),
                    None if timed_out => Posed::Unavailable,
                    None => Posed::Refused(format!(
                        "{} stopped before it gave a result",
                        check.kind.field()
                    )),
                }),
                Job::Judge(..) => Done::Judged(match result {
                    Some(value) => {
                        let verdict = match value["verdict"].as_str() {
                            Some("pass") => Verdict::Pass,
                            Some("fail") => Verdict::Fail,
                            _ => Verdict::Error,
                        };
                        Judged {
                            verdict,
                            expected: text(value, "expected"),
                            why: text(value, "why").filter(|_| verdict == Verdict::Error),
                        }
                    }
                    None if timed_out => Judged::unread("the check ran out of time"),
                    None => Judged::unread("the check gave no result"),
                }),
            }
        })
        .collect()
}

#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
pub(crate) fn pose(check: &Check) -> Posed {
    match run(&[Job::Pose(check)]).pop() {
        Some(Done::Posed(posed)) => posed,
        _ => Posed::Unavailable,
    }
}

pub(crate) fn judge(check: &Check, answer: &str) -> Judged {
    match run(&[Job::Judge(check, answer)]).pop() {
        Some(Done::Judged(judged)) => judged,
        _ => Judged::unread("the check gave no result"),
    }
}

struct Stored {
    check_no: i64,
    check: Check,
}

fn stored(row: &rusqlite::Row<'_>) -> rusqlite::Result<Stored> {
    let kind: String = row.get(1)?;
    Ok(Stored {
        check_no: row.get(0)?,
        check: Check {
            kind: if kind == "script" {
                Kind::Script
            } else {
                Kind::Expr
            },
            source: row.get(2)?,
        },
    })
}

struct Asked {
    task_no: Option<i64>,
    task_ref: Option<String>,
    question: Option<String>,
    items: Vec<String>,
    alone: bool,
    since: i64,
}

impl Asked {
    fn own_task(&self) -> Option<i64> {
        let same = match (&self.question, &self.task_ref) {
            (Some(question), Some(task)) => question.trim() == task.trim(),
            _ => false,
        };
        self.task_no.filter(|_| self.alone || same)
    }

    fn opening_ref(&self) -> Option<&str> {
        self.question
            .as_deref()
            .or(self.task_ref.as_deref().filter(|_| self.alone))
            .map(str::trim)
            .filter(|r| !r.is_empty())
    }
}

fn written_since(conn: &Connection, task_no: Option<i64>, now_ms: i64) -> i64 {
    let set_ms = task_no.and_then(|task_no| {
        conn.query_row(
            "SELECT t.at_ms FROM tasks k JOIN turns t ON t.turn_no = k.turn_no WHERE k.task_no = ?1",
            [task_no],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten()
    });
    super::facts::sitting_start(conn, set_ms.unwrap_or(now_ms))
}

pub(super) const FOR_A_FORM_POSED_BEFORE: &str = "EXISTS(SELECT 1 FROM tasks k JOIN tasks b
       ON b.ref = o.ref COLLATE NOCASE AND b.turn_no >= o.turn_no AND b.turn_no < k.turn_no
    WHERE k.task_no = ?1 AND k.posed = 'new_setting')";

fn opening_of(conn: &Connection, asked: &Asked) -> Option<i64> {
    let reference = asked.opening_ref()?;
    conn.query_row(
        &format!(
            "SELECT o.opening_no FROM openings o WHERE o.ref = ?2 COLLATE NOCASE AND o.at_ms >= ?3
                AND EXISTS(SELECT 1 FROM json_each(o.items_json) i
                            WHERE i.value IN (SELECT value FROM json_each(?4))
                               OR i.value IN (SELECT item FROM task_items WHERE task_no = ?1))
                AND NOT {FOR_A_FORM_POSED_BEFORE}
              ORDER BY o.opening_no DESC LIMIT 1"
        ),
        params![
            asked.task_no,
            reference,
            asked.since,
            json!(asked.items).to_string()
        ],
        |r| r.get(0),
    )
    .optional()
    .ok()
    .flatten()
}

fn check_for(conn: &Connection, asked: &Asked) -> Option<Stored> {
    if let Some(task_no) = asked.own_task()
        && let Some(found) = conn
            .query_row(
                "SELECT check_no, kind, source FROM checks WHERE task_no = ?1",
                [task_no],
                stored,
            )
            .optional()
            .ok()
            .flatten()
    {
        return Some(found);
    }
    let opening_no = opening_of(conn, asked)?;
    conn.query_row(
        "SELECT check_no, kind, source FROM checks WHERE opening_no = ?1",
        [opening_no],
        stored,
    )
    .optional()
    .ok()
    .flatten()
}

fn open_task(conn: &Connection, thread: &str) -> Option<(i64, String)> {
    conn.query_row(
        "SELECT k.task_no, k.ref FROM tasks k WHERE k.closed_turn IS NULL
            AND (k.thread = ?1 OR NOT EXISTS(SELECT 1 FROM tasks m WHERE m.thread = ?1))
          ORDER BY k.task_no DESC LIMIT 1",
        [thread],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .optional()
    .ok()
    .flatten()
}

struct Kept {
    check: Check,
    expected: String,
}

#[derive(Default)]
pub(crate) struct Prepared {
    task: Option<Kept>,
    openings: Vec<Option<Kept>>,
    guessed: Vec<Option<(i64, Judged)>>,
}

pub(crate) fn prepare(
    conn: &Connection,
    thread: &str,
    request: &TurnRequest,
    now_ms: i64,
) -> Result<Prepared, String> {
    let task = request.reply.as_ref().and_then(|r| r.task.as_ref());
    let task_check = task.and_then(|t| chosen(t.check_expr.as_deref(), t.check_script.as_deref()));
    let opening_checks: Vec<Option<Check>> = request
        .opening
        .iter()
        .map(|o| chosen(o.check_expr.as_deref(), o.check_script.as_deref()))
        .collect();
    let mut prepared = Prepared {
        openings: opening_checks.iter().map(|_| None).collect(),
        guessed: request.answers.iter().map(|_| None).collect(),
        ..Prepared::default()
    };
    let alone = request.answers.len() == 1;
    let open = open_task(conn, thread);
    let since = written_since(conn, open.as_ref().map(|(task_no, _)| *task_no), now_ms);
    let guesses: Vec<Option<Stored>> = request
        .answers
        .iter()
        .map(|answer| {
            given(answer.expr.as_deref())?;
            check_for(
                conn,
                &Asked {
                    task_no: open.as_ref().map(|(task_no, _)| *task_no),
                    task_ref: open.as_ref().map(|(_, reference)| reference.clone()),
                    question: given(answer.reference.as_deref())
                        .map(str::to_owned)
                        .or_else(|| {
                            open.as_ref()
                                .filter(|_| alone)
                                .map(|(_, reference)| reference.clone())
                        }),
                    items: answer
                        .items
                        .iter()
                        .map(|item| item.item.trim().to_owned())
                        .collect(),
                    alone,
                    since,
                },
            )
        })
        .collect();
    let mut jobs = Vec::new();
    if let Some(check) = &task_check {
        jobs.push(Job::Pose(check));
    }
    for check in opening_checks.iter().flatten() {
        jobs.push(Job::Pose(check));
    }
    for (answer, guess) in request.answers.iter().zip(&guesses) {
        if let (Some(expr), Some(found)) = (given(answer.expr.as_deref()), guess) {
            jobs.push(Job::Judge(&found.check, expr));
        }
    }
    let mut done = run(&jobs).into_iter();
    let mut posed = |check: &Check, place: String| -> Result<Option<Kept>, String> {
        match done.next() {
            Some(Done::Posed(Posed::Kept(expected))) => Ok(Some(Kept {
                check: check.clone(),
                expected,
            })),
            Some(Done::Posed(Posed::Refused(why))) => Err(format!(
                "turn: the check on {place} was refused, and nothing of this turn was recorded: {why}. Fix it and send the turn again, or send it without the check. This message is for you, not the learner."
            )),
            _ => Ok(None),
        }
    };
    let mut kept_task = None;
    if let (Some(check), Some(task)) = (&task_check, task) {
        kept_task = posed(check, format!("task {}", task.reference.trim()))?;
    }
    let mut kept_openings = Vec::new();
    for (check, opening) in opening_checks.iter().zip(&request.opening) {
        kept_openings.push(match check {
            Some(check) => posed(check, format!("opening task {}", opening.reference.trim()))?,
            None => None,
        });
    }
    prepared.task = kept_task;
    prepared.openings = kept_openings;
    for (slot, guess) in prepared.guessed.iter_mut().zip(guesses) {
        if let Some(found) = guess
            && let Some(Done::Judged(judged)) = done.next()
        {
            *slot = Some((found.check_no, judged));
        }
    }
    Ok(prepared)
}

fn keep_check(conn: &Connection, column: &str, owner: i64, kept: &Kept, now_ms: i64) {
    let _ = conn.execute(
        &format!(
            "INSERT OR IGNORE INTO checks({column}, kind, source, expected, at_ms) VALUES(?1, ?2, ?3, ?4, ?5)"
        ),
        params![
            owner,
            kept.check.kind.word(),
            kept.check.source,
            kept.expected,
            now_ms
        ],
    );
}

fn clash(judged: &Judged, marks: &[Mark]) -> Option<String> {
    if marks.is_empty() {
        return None;
    }
    let expected = judged
        .expected
        .as_deref()
        .map(|e| format!(" (expected {e})"))
        .unwrap_or_default();
    match judged.verdict {
        Verdict::Fail if marks.iter().all(|m| *m == Mark::Right) => Some(format!(
            "marked right, but the answer sent in expr does not equal the pre-committed check{expected}"
        )),
        Verdict::Pass if marks.iter().all(|m| matches!(m, Mark::Wrong | Mark::Blank)) => {
            Some(format!(
                "marked wrong, but the answer sent in expr equals the pre-committed check{expected}"
            ))
        }
        _ => None,
    }
}

fn judge_answers(
    conn: &Connection,
    committed: &Committed,
    request: &TurnRequest,
    guessed: Vec<Option<(i64, Judged)>>,
    now_ms: i64,
) -> Vec<String> {
    let alone = committed.answers.len() == 1;
    let mut clashes = Vec::new();
    for ((answered, sent), guess) in committed
        .answers
        .iter()
        .zip(&request.answers)
        .zip(guessed.into_iter().chain(std::iter::repeat_with(|| None)))
    {
        let Some(expr) = given(sent.expr.as_deref()) else {
            continue;
        };
        let Some((answer_no, task_no, task_ref)) = conn
            .query_row(
                "SELECT a.answer_no, a.task_no, k.ref FROM answers a LEFT JOIN tasks k ON k.task_no = a.task_no
                  WHERE a.answer_id = ?1",
                [&answered.id],
                |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, Option<i64>>(1)?,
                        r.get::<_, Option<String>>(2)?,
                    ))
                },
            )
            .optional()
            .ok()
            .flatten()
        else {
            continue;
        };
        let Some(found) = check_for(
            conn,
            &Asked {
                task_no,
                task_ref,
                question: answered.question.clone(),
                items: answered
                    .marks
                    .iter()
                    .map(|(item, ..)| item.clone())
                    .collect(),
                alone,
                since: written_since(conn, task_no, now_ms),
            },
        ) else {
            continue;
        };
        let judged = match guess {
            Some((check_no, judged)) if check_no == found.check_no => judged,
            _ => judge(&found.check, expr),
        };
        let _ = conn.execute(
            "INSERT OR IGNORE INTO main.answer_checks(answer_no, check_no, given, verdict, expected, why, at_ms)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                answer_no,
                found.check_no,
                expr,
                judged.verdict.word(),
                judged.expected,
                judged.why,
                now_ms
            ],
        );
        let marks: Vec<Mark> = answered.marks.iter().map(|(_, mark, _, _)| *mark).collect();
        if let Some(clash) = clash(&judged, &marks) {
            let name = match &answered.question {
                Some(question) => format!("{question} ({})", answered.id),
                None => answered.id.clone(),
            };
            clashes.push(format!("{name}: {clash}"));
        }
    }
    clashes
}

fn keep_posed(
    conn: &Connection,
    committed: &Committed,
    request: &TurnRequest,
    prepared: &Prepared,
    now_ms: i64,
) {
    if let Some(task) = request.reply.as_ref().and_then(|r| r.task.as_ref()) {
        let task_no: Option<i64> = conn
            .query_row(
                "SELECT task_no FROM tasks WHERE closed_turn IS NULL AND ref = ?1 AND thread = ?2 ORDER BY task_no DESC LIMIT 1",
                params![task.reference.trim(), committed.thread],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten();
        if let Some(task_no) = task_no {
            if let Some(text) = given(task.text.as_deref()) {
                let _ = conn.execute(
                    "INSERT OR IGNORE INTO task_words(task_no, text, at_ms) VALUES(?1, ?2, ?3)",
                    params![task_no, text, now_ms],
                );
            }
            if let Some(kept) = &prepared.task {
                keep_check(conn, "task_no", task_no, kept, now_ms);
            }
        }
    }
    for (opening, kept) in request.opening.iter().zip(&prepared.openings) {
        let Some(kept) = kept else {
            continue;
        };
        let opening_no: Option<i64> = conn
            .query_row(
                "SELECT opening_no FROM openings WHERE turn_no = ?1 AND ref = ?2 ORDER BY opening_no DESC LIMIT 1",
                params![committed.turn_no, opening.reference.trim()],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten();
        if let Some(opening_no) = opening_no {
            keep_check(conn, "opening_no", opening_no, kept, now_ms);
        }
    }
}

pub(crate) const RECHECK: &str = "Re-read the learner's working against the key. If your mark was wrong, send correct for it; if it stands, say why in a line. Say nothing of the check to the learner beyond what the working shows.";

pub(crate) fn finish(
    conn: &Connection,
    committed: &Committed,
    request: &TurnRequest,
    mut prepared: Prepared,
    out: &mut Value,
    now_ms: i64,
) {
    let guessed = std::mem::take(&mut prepared.guessed);
    let clashes = judge_answers(conn, committed, request, guessed, now_ms);
    keep_posed(conn, committed, request, &prepared, now_ms);
    if !clashes.is_empty() {
        out["recheck"] = json!(format!("{}. {RECHECK}", clashes.join("; ")));
    }
}

#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
mod tests;
