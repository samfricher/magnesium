use std::collections::BTreeMap;

use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::store::fail;
use super::turn::{AnswerKind, Committed, Mark, TurnRequest, wire};

const HARNESS: &str = include_str!("check.py");
const EXPR_BYTES: usize = 400;
const SCRIPT_BYTES: usize = 4000;
const TASK_TEXT_BYTES: usize = 2000;
const REASON_BYTES: usize = 600;
const SECONDS_AT_MOST: usize = 40;
const SUBMISSION_CHARS: usize = 12_000;

pub(crate) const SECOND_AGENT: &str = "magnesium:second-marker";
pub(crate) const SECOND_BY_TUTOR: &str = "Start the magnesium:second-marker agent once for each packet, with that packet's JSON as its whole prompt and nothing added: no mark, no working of yours, no hint. Send the verdicts it returns in second, with correct for any mark you now find wrong, before you reply. Your mark stands until you correct it.";
pub(crate) const SECOND_BY_WINDOW: &str = "The window hands each packet to the second marker and records what it finds. Where it disagrees with your mark, its finding comes back to you as a message. Your mark stands until you correct it.";

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SecondVerdict {
    Right,
    Partly,
    Wrong,
    Unclear,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SecondMark {
    #[schemars(description = "Answer id from the packet.")]
    pub(crate) answer: String,
    pub(crate) verdict: SecondVerdict,
    #[schemars(description = "Its reason, one or two lines.")]
    pub(crate) reason: String,
}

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
    Unavailable(String),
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
    if request.second.len() > SECONDS_AT_MOST {
        return Err(format!(
            "turn: at most {SECONDS_AT_MOST} second markings in one turn"
        ));
    }
    for second in &request.second {
        if second.answer.trim().is_empty() || second.reason.trim().is_empty() {
            return Err("turn: a second marking names the answer id and gives its reason".into());
        }
        if second.reason.len() > REASON_BYTES {
            return Err(format!(
                "turn: a second marking's reason is at most {REASON_BYTES} bytes"
            ));
        }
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
    let unavailable = |why: &str| -> Vec<Done> {
        jobs.iter()
            .map(|job| match job {
                Job::Pose(_) => Done::Posed(Posed::Unavailable(why.to_owned())),
                Job::Judge(..) => Done::Judged(Judged::unread("the check could not run here")),
            })
            .collect()
    };
    let Ok(nonce) = crate::workspace::os_random_hex(12) else {
        return unavailable("no randomness for the check run");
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
    let ran = match crate::compute::run_harness(code) {
        Ok(ran) => ran,
        Err(error) => return unavailable(&brief(&error, 200)),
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
                    Some(value) if value["unavailable"] == true => Posed::Unavailable(
                        text(value, "why").unwrap_or_else(|| "sympy is missing".to_owned()),
                    ),
                    Some(value) => Posed::Refused(
                        text(value, "why")
                            .unwrap_or_else(|| format!("{} did not run", check.kind.field())),
                    ),
                    None if timed_out => Posed::Unavailable(format!(
                        "{} ran past the 5 second limit this turn's checks share",
                        check.kind.field()
                    )),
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
        _ => Posed::Unavailable("the check did not run".to_owned()),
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

fn opening_of(conn: &Connection, asked: &Asked) -> Option<i64> {
    let reference = asked.opening_ref()?;
    conn.query_row(
        "SELECT opening_no FROM openings WHERE ref = ?1 AND at_ms >= ?2 ORDER BY opening_no DESC LIMIT 1",
        params![reference, asked.since],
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
    warnings: Vec<String>,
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
    let since = super::facts::sitting_start(conn, now_ms);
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
            Some(Done::Posed(Posed::Unavailable(why))) => {
                prepared.warnings.push(not_kept(&place, &why));
                Ok(None)
            }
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

fn keep_check(
    conn: &Connection,
    column: &str,
    owner: i64,
    kept: &Kept,
    now_ms: i64,
) -> Result<(), String> {
    conn.execute(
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
    )
    .map(|_| ())
    .map_err(fail)
}

fn not_kept(place: &str, why: &str) -> String {
    format!("the check on {place} was not kept: {why}. Mark its answer yourself.")
}

fn lowest(marks: impl Iterator<Item = Mark>) -> Option<Mark> {
    let rank = |mark: Mark| match mark {
        Mark::Blank => 0,
        Mark::Wrong => 1,
        Mark::Partly => 2,
        Mark::Right => 3,
    };
    marks.min_by_key(|mark| rank(*mark))
}

struct Checked {
    answer: String,
    question: Option<String>,
    judged: Judged,
    clash: Option<&'static str>,
}

fn clash(judged: &Judged, marks: &[Mark]) -> Option<&'static str> {
    if marks.is_empty() {
        return None;
    }
    match judged.verdict {
        Verdict::Fail if marks.iter().all(|m| *m == Mark::Right) => Some("right"),
        Verdict::Pass if marks.iter().all(|m| matches!(m, Mark::Wrong | Mark::Blank)) => {
            Some("wrong")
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
) -> Vec<Checked> {
    let alone = committed.answers.len() == 1;
    let since = super::facts::sitting_start(conn, now_ms);
    let mut checked = Vec::new();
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
                alone,
                since,
            },
        ) else {
            continue;
        };
        let judged = match guess {
            Some((check_no, judged)) if check_no == found.check_no => judged,
            _ => judge(&found.check, expr),
        };
        let _ = conn.execute(
            "INSERT OR IGNORE INTO answer_checks(answer_no, check_no, given, verdict, expected, why, at_ms)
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
        checked.push(Checked {
            answer: answered.id.clone(),
            question: answered.question.clone(),
            clash: clash(&judged, &marks),
            judged,
        });
    }
    checked
}

fn keep_posed(
    conn: &Connection,
    committed: &Committed,
    request: &TurnRequest,
    prepared: &mut Prepared,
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
            if let Some(kept) = &prepared.task
                && let Err(why) = keep_check(conn, "task_no", task_no, kept, now_ms)
            {
                prepared
                    .warnings
                    .push(not_kept(&format!("task {}", task.reference.trim()), &why));
            }
        }
    }
    let mut lost = Vec::new();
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
        if let Some(opening_no) = opening_no
            && let Err(why) = keep_check(conn, "opening_no", opening_no, kept, now_ms)
        {
            lost.push(not_kept(
                &format!("opening task {}", opening.reference.trim()),
                &why,
            ));
        }
    }
    prepared.warnings.extend(lost);
}

fn is_paper(request: &TurnRequest) -> bool {
    request.answers.len() >= 2 || request.answers.iter().any(|a| a.kind == AnswerKind::Test)
}

struct Target {
    answer_no: i64,
    answer: String,
    turn_no: i64,
    task_no: Option<i64>,
    task_ref: Option<String>,
    question: Option<String>,
    at_ms: i64,
    event: Option<String>,
}

fn target(conn: &Connection, answer: &str) -> Option<Target> {
    conn.query_row(
        "SELECT a.answer_no, a.answer_id, a.turn_no, a.task_no, k.ref, a.ref, t.at_ms, t.learner_event
           FROM answers a JOIN turns t ON t.turn_no = a.turn_no
           LEFT JOIN tasks k ON k.task_no = a.task_no
          WHERE a.answer_id = ?1",
        [answer],
        |r| {
            Ok(Target {
                answer_no: r.get(0)?,
                answer: r.get(1)?,
                turn_no: r.get(2)?,
                task_no: r.get(3)?,
                task_ref: r.get(4)?,
                question: r.get(5)?,
                at_ms: r.get(6)?,
                event: r.get(7)?,
            })
        },
    )
    .optional()
    .ok()
    .flatten()
}

fn asked_of(conn: &Connection, found: &Target) -> Asked {
    let answers: i64 = conn
        .query_row(
            "SELECT count(*) FROM answers WHERE turn_no = ?1",
            [found.turn_no],
            |r| r.get(0),
        )
        .unwrap_or(1);
    Asked {
        task_no: found.task_no,
        task_ref: found.task_ref.clone(),
        question: found.question.clone(),
        alone: answers <= 1,
        since: super::facts::sitting_start(conn, found.at_ms),
    }
}

fn whole_task(conn: &Connection, found: &Target) -> Option<String> {
    let task_no = found.task_no?;
    let part = found.question.as_deref().map(str::trim)?;
    let an_opening: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM openings WHERE ref = ?1)",
            [part],
            |r| r.get(0),
        )
        .unwrap_or(true);
    if an_opening {
        return None;
    }
    conn.query_row(
        "SELECT text FROM task_words WHERE task_no = ?1",
        [task_no],
        |r| r.get(0),
    )
    .optional()
    .ok()
    .flatten()
}

fn question_of(conn: &Connection, found: &Target) -> Option<Value> {
    let asked = asked_of(conn, found);
    let own_words: Option<String> = asked.own_task().and_then(|task_no| {
        conn.query_row(
            "SELECT text FROM task_words WHERE task_no = ?1",
            [task_no],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten()
    });
    let opening: Option<(String, String)> = opening_of(conn, &asked).and_then(|opening_no| {
        conn.query_row(
            "SELECT text, key FROM openings WHERE opening_no = ?1",
            [opening_no],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .ok()
        .flatten()
    });
    let verdict: Option<(String, Option<String>)> = conn
        .query_row(
            "SELECT verdict, expected FROM answer_checks WHERE answer_no = ?1",
            [found.answer_no],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .ok()
        .flatten();
    let expected: Option<String> = verdict
        .as_ref()
        .and_then(|(_, expected)| expected.clone())
        .or_else(|| {
            let check_no = check_for(conn, &asked)?.check_no;
            conn.query_row(
                "SELECT expected FROM checks WHERE check_no = ?1",
                [check_no],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten()
        });
    let words = own_words
        .or_else(|| opening.as_ref().map(|(text, _)| text.clone()))
        .or_else(|| whole_task(conn, found));
    let key = opening.map(|(_, key)| key);
    if words.is_none() && key.is_none() && expected.is_none() {
        return None;
    }
    let mut question = json!({"answer": found.answer});
    if let Some(reference) = found.question.as_deref().or(found.task_ref.as_deref()) {
        question["ref"] = json!(reference);
    }
    if let Some(words) = words {
        question["question"] = json!(words);
    }
    if let Some(key) = key {
        question["key"] = json!(key);
    }
    if let Some(expected) = expected {
        question["expected"] = json!(expected);
    }
    if let Some((verdict, _)) = verdict {
        question["symbolic_verdict"] = json!(verdict);
    }
    Some(question)
}

pub(crate) fn packets(
    conn: &Connection,
    text_of: &dyn Fn(&str) -> Option<String>,
    committed: &Committed,
    request: &TurnRequest,
) -> Vec<Value> {
    let mut wanted: Vec<String> = committed
        .disputed
        .iter()
        .map(|d| d.answer.clone())
        .collect();
    if is_paper(request) {
        let sat: Vec<String> = committed
            .answers
            .iter()
            .map(|a| a.id.clone())
            .filter(|id| {
                target(conn, id).is_some_and(|found| {
                    found.task_no.is_some()
                        && found.question.is_some()
                        && found.question.as_deref().map(str::trim)
                            != found.task_ref.as_deref().map(str::trim)
                })
            })
            .collect();
        if sat.len() >= 2 || request.answers.iter().any(|a| a.kind == AnswerKind::Test) {
            wanted.extend(sat);
        }
    }
    let mut seen = std::collections::BTreeSet::new();
    let mut by_message: Vec<(String, Vec<Value>)> = Vec::new();
    for answer in wanted.into_iter().filter(|a| seen.insert(a.clone())) {
        let Some(found) = target(conn, &answer) else {
            continue;
        };
        let Some(event) = found.event.clone() else {
            continue;
        };
        let Some(question) = question_of(conn, &found) else {
            continue;
        };
        match by_message.iter_mut().find(|(e, _)| *e == event) {
            Some((_, questions)) => questions.push(question),
            None => by_message.push((event, vec![question])),
        }
    }
    by_message
        .into_iter()
        .filter_map(|(event, questions)| {
            let said = text_of(&event).filter(|text| !text.trim().is_empty())?;
            let submission = if said.chars().count() > SUBMISSION_CHARS {
                format!(
                    "{}\n[cut here: the message was longer]",
                    said.chars().take(SUBMISSION_CHARS).collect::<String>()
                )
            } else {
                said
            };
            Some(json!({"submission": submission, "questions": questions}))
        })
        .collect()
}

#[derive(Default)]
pub(crate) struct Seconded {
    lines: Vec<String>,
    clashes: Vec<String>,
    warnings: Vec<String>,
    key_disputed: bool,
}

fn standing(conn: &Connection, answer_no: i64, item: Option<&str>) -> Option<Mark> {
    let marks: Vec<String> = match item {
        Some(item) => conn
            .prepare("SELECT mark FROM marks WHERE answer_no = ?1 AND item = ?2")
            .and_then(|mut statement| {
                statement
                    .query_map(params![answer_no, item], |r| r.get(0))?
                    .collect()
            }),
        None => conn
            .prepare("SELECT mark FROM marks WHERE answer_no = ?1")
            .and_then(|mut statement| statement.query_map([answer_no], |r| r.get(0))?.collect()),
    }
    .unwrap_or_default();
    lowest(
        marks
            .iter()
            .filter_map(|mark| serde_json::from_value::<Mark>(json!(mark)).ok()),
    )
}

pub(crate) fn keep_second(conn: &Connection, seconds: &[SecondMark], now_ms: i64) -> Seconded {
    let mut out = Seconded::default();
    for second in seconds {
        let answer = second.answer.trim();
        let found: Option<(i64, Option<String>)> = conn
            .query_row(
                "SELECT answer_no, ref FROM answers WHERE answer_id = ?1",
                [answer],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .ok()
            .flatten();
        let Some((answer_no, question)) = found else {
            out.warnings.push(format!(
                "the second marking of {answer} was not kept: no such answer"
            ));
            continue;
        };
        let dispute: Option<(i64, String)> = conn
            .query_row(
                "SELECT dispute_no, item FROM disputes WHERE answer_no = ?1 ORDER BY dispute_no DESC LIMIT 1",
                [answer_no],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .ok()
            .flatten();
        let verdict = wire(&second.verdict);
        let reason = second.reason.trim();
        let written = conn.execute(
            "INSERT INTO second_opinions(answer_no, dispute_no, verdict, reason, at_ms)
             SELECT ?1, ?2, ?3, ?4, ?5
              WHERE NOT EXISTS (SELECT 1 FROM second_opinions
                                 WHERE answer_no = ?1 AND dispute_no IS ?2 AND verdict = ?3 AND reason = ?4)",
            params![
                answer_no,
                dispute.as_ref().map(|(no, _)| *no),
                verdict,
                reason,
                now_ms
            ],
        );
        if let Err(error) = written {
            out.warnings.push(format!(
                "the second marking of {answer} was not kept: {}",
                fail(error)
            ));
            continue;
        }
        let name = match question.as_deref().filter(|q| !q.trim().is_empty()) {
            Some(question) => format!("{question} ({answer})"),
            None => answer.to_owned(),
        };
        let mark = standing(
            conn,
            answer_no,
            dispute.as_ref().map(|(_, item)| item.as_str()),
        );
        let agrees = match (second.verdict, mark) {
            (SecondVerdict::Unclear, _) | (_, None) => None,
            (SecondVerdict::Right, Some(mark)) => Some(mark == Mark::Right),
            (SecondVerdict::Partly, Some(mark)) => Some(mark == Mark::Partly),
            (SecondVerdict::Wrong, Some(mark)) => Some(matches!(mark, Mark::Wrong | Mark::Blank)),
        };
        let marked = mark.map(|m| wire(&m)).unwrap_or_default();
        let disputed = reason.starts_with(KEY_DISPUTED);
        let reason = brief(reason, REASON_BYTES);
        match agrees {
            None => out.lines.push(format!(
                "{name}: the second marker could not tell ({reason}); your mark {marked} stands"
            )),
            Some(true) => out.lines.push(format!(
                "{name}: the second marker also finds it {verdict} ({reason})"
            )),
            Some(false) => {
                out.lines.push(format!(
                    "{name}: you marked {marked}, the second marker finds it {verdict} ({reason})"
                ));
                out.clashes
                    .push(format!("{name}: marked {marked}, second marker {verdict}"));
            }
        }
        if disputed {
            out.key_disputed = true;
            out.clashes
                .push(format!("{name}: the second marker disputes the key"));
        }
    }
    out
}

pub(crate) fn second_alone(request: &TurnRequest) -> bool {
    !request.second.is_empty()
        && request.ticket.is_none()
        && request.answers.is_empty()
        && request.reply.is_none()
        && request.answers_only.is_none()
        && request.leave.is_empty()
        && request.correct.is_empty()
        && request.dispute.is_empty()
        && !request.end_sitting
        && !request.just_checks
        && request.opening.is_empty()
        && request.plan.is_none()
}

pub(crate) const RECHECK: &str = "Re-read the learner's working against the key. If your mark was wrong, send correct for it; if it stands, say why in a line. Say nothing of the check or the second marker to the learner beyond what the working shows.";
const KEY_DISPUTED: &str = "Key disputed:";
pub(crate) const RECHECK_KEY: &str = "Where the second marker disputes the key, it worked the question itself and found the key wrong at the step it names: work that step yourself before you trust the key, and if the key was wrong, correct what you told the learner from it.";

fn tell_second(out: &mut Value, seconded: Seconded, clashes: &mut Vec<String>) -> bool {
    if !seconded.lines.is_empty() {
        out["second"] = json!(seconded.lines);
    }
    clashes.extend(seconded.clashes);
    push_warnings(out, seconded.warnings);
    seconded.key_disputed
}

fn push_warnings(out: &mut Value, warnings: Vec<String>) {
    if warnings.is_empty() {
        return;
    }
    match out.get_mut("warnings").and_then(Value::as_array_mut) {
        Some(list) => list.extend(warnings.into_iter().map(Value::String)),
        None => out["warnings"] = json!(warnings),
    }
}

fn tell_recheck(out: &mut Value, clashes: Vec<String>, key_disputed: bool) {
    if clashes.is_empty() {
        return;
    }
    let key = if key_disputed {
        format!(" {RECHECK_KEY}")
    } else {
        String::new()
    };
    out["recheck"] = json!(format!("{}. {RECHECK}{key}", clashes.join("; ")));
}

pub(crate) fn second_result(conn: &Connection, request: &TurnRequest, now_ms: i64) -> Value {
    let mut out = json!({});
    let mut clashes = Vec::new();
    let key_disputed = tell_second(
        &mut out,
        keep_second(conn, &request.second, now_ms),
        &mut clashes,
    );
    tell_recheck(&mut out, clashes, key_disputed);
    out
}

pub(crate) fn finish(
    conn: &Connection,
    text_of: &dyn Fn(&str) -> Option<String>,
    committed: &Committed,
    request: &TurnRequest,
    mut prepared: Prepared,
    out: &mut Value,
    now_ms: i64,
) {
    let guessed = std::mem::take(&mut prepared.guessed);
    let checked = judge_answers(conn, committed, request, guessed, now_ms);
    keep_posed(conn, committed, request, &mut prepared, now_ms);
    let mut clashes = Vec::new();
    if !checked.is_empty() {
        out["checked"] =
            json!(
            checked
                .iter()
                .map(|c| {
                    let mut entry =
                        json!({"answer": c.answer, "symbolic_verdict": c.judged.verdict.word()});
                    if let Some(question) = &c.question {
                        entry["ref"] = json!(question);
                    }
                    if let Some(expected) = &c.judged.expected {
                        entry["expected"] = json!(expected);
                    }
                    if c.judged.verdict == Verdict::Error {
                        entry["note"] = json!(format!(
                            "{}: mark it yourself; this is no mark against the learner",
                            c.judged.why.as_deref().unwrap_or("the check could not read the answer")
                        ));
                    }
                    entry
                })
                .collect::<Vec<_>>()
        );
        for c in &checked {
            let Some(marked) = c.clash else {
                continue;
            };
            let name = match &c.question {
                Some(question) => format!("{question} ({})", c.answer),
                None => c.answer.clone(),
            };
            let expected = c
                .judged
                .expected
                .as_deref()
                .map(|e| format!(" (expected {e})"))
                .unwrap_or_default();
            clashes.push(match c.judged.verdict {
                Verdict::Fail => format!(
                    "{name}: marked {marked}, but the answer sent in expr does not equal the pre-committed check{expected}"
                ),
                _ => format!(
                    "{name}: marked {marked}, but the answer sent in expr equals the pre-committed check{expected}"
                ),
            });
        }
    }
    let key_disputed = !request.second.is_empty()
        && tell_second(
            out,
            keep_second(conn, &request.second, now_ms),
            &mut clashes,
        );
    tell_recheck(out, clashes, key_disputed);
    push_warnings(out, std::mem::take(&mut prepared.warnings));
    if committed.disputed.is_empty() && !is_paper(request) {
        return;
    }
    let packets = packets(conn, text_of, committed, request);
    if !packets.is_empty() {
        let note = if crate::mcp::catalog::window_surface() {
            SECOND_BY_WINDOW
        } else {
            SECOND_BY_TUTOR
        };
        out["second_marker"] = json!({"agent": SECOND_AGENT, "packets": packets, "note": note});
    }
}

#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
mod tests;
