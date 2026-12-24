use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{Connection, params};
use serde_json::{Value, json};

use super::book::{self, Book, Task};
use super::commit::Answered;
use super::store::Done;
use super::turn::{Mark, Posed, TaskRecord, TurnRequest, kept_words, part_of};
use crate::sql::{Sql, rows_of};

const HARNESS: &str = include_str!("check.py");
const EXPR_BYTES: usize = 400;
const SCRIPT_BYTES: usize = 4000;
const TASK_TEXT_BYTES: usize = 2000;
const TOLD_CHARS: usize = 300;
const RECHECK: &str = "Re-read the learner's working against the key. If your mark was wrong, send correct for it; if it stands, say why in a line. Say nothing of the check to the learner beyond what the working shows.";

rows_of! {
    struct Check {
        kind: String,
        source: String,
    }

    struct Stored {
        no: i64,
        kind: String,
        source: String,
    }

    struct Candidate {
        opening: i64,
        reference: String,
        turn: i64,
        thread: String,
        shared: bool,
        asked: bool,
    }
}

pub(crate) struct Kept {
    check: Check,
    expected: String,
}

pub(crate) struct Judged {
    pub(crate) verdict: &'static str,
    pub(crate) expected: Option<String>,
    pub(crate) why: Option<String>,
}

#[derive(Default)]
pub(crate) struct Prepared {
    pub(super) task: Option<Kept>,
    pub(super) openings: Vec<Option<Kept>>,
    judged: Vec<Option<(i64, String, Judged)>>,
}

#[derive(Clone)]
enum Ran {
    Gave(Value),
    Nothing,
    OutOfTime,
    Unavailable,
}

impl Check {
    pub(crate) fn chosen(expr: &Option<String>, script: &Option<String>) -> Option<Self> {
        let of = |kind: &str, source: &str| Self {
            kind: kind.to_owned(),
            source: source.to_owned(),
        };
        let expr = kept_words(expr.as_deref()).map(|source| of("expr", source));
        let script = script.as_deref().filter(|text| !text.trim().is_empty());
        expr.or_else(|| Some(of("script", script?)))
    }

    fn job(&self, does: &str, answer: Option<&str>) -> Value {
        json!({"mode": format!("{does}_{}", self.kind), "check": self.source, "answer": answer})
    }
}

pub(crate) fn shape(request: &TurnRequest) -> Result<(), String> {
    let task = request.reply.iter().filter_map(|reply| reply.task.as_ref());
    for TaskRecord {
        text, reference, ..
    } in task.clone()
    {
        if text
            .as_ref()
            .is_some_and(|text| text.len() > TASK_TEXT_BYTES)
        {
            return Err(format!(
                "turn: the text of task {} is longer than a task ({TASK_TEXT_BYTES} bytes)",
                reference.trim()
            ));
        }
    }
    let task = task.map(|task| {
        (
            "task",
            &task.reference,
            &task.check_expr,
            &task.check_script,
        )
    });
    let opening = request.opening.iter();
    let opening = opening.map(|o| ("opening task", &o.reference, &o.check_expr, &o.check_script));
    for (what, reference, expr, script) in task.chain(opening) {
        let place = format!("{what} {}", reference.trim());
        if kept_words(expr.as_deref())
            .and(kept_words(script.as_deref()))
            .is_some()
        {
            return Err(format!(
                "turn: {place} takes check_expr or check_script, not both"
            ));
        }
        let one_line = |t: &String| t.len() <= EXPR_BYTES && !t.trim().contains('\n');
        if !expr.as_ref().is_none_or(one_line) {
            return Err(format!(
                "turn: check_expr on {place} is one expression on one line, at most {EXPR_BYTES} bytes; use check_script for more"
            ));
        }
        if script
            .as_ref()
            .is_some_and(|text| text.len() > SCRIPT_BYTES)
        {
            return Err(format!(
                "turn: check_script on {place} is at most {SCRIPT_BYTES} bytes"
            ));
        }
    }
    let mut given = request
        .answers
        .iter()
        .filter_map(|answer| answer.expr.as_ref());
    if given.any(|expr| expr.len() > EXPR_BYTES) {
        return Err(format!(
            "turn: expr is the learner's final answer as one expression, at most {EXPR_BYTES} bytes; leave it out for prose"
        ));
    }
    Ok(())
}

fn python_text(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' | '\\' => out.extend(['\\', c]),
            c if c.is_ascii_graphic() || c == ' ' => out.push(c),
            c => out.push_str(&format!("\\U{:08x}", c as u32)),
        }
    }
    out + "\""
}

fn run(jobs: &[Value]) -> Vec<Ran> {
    let none = vec![Ran::Unavailable; jobs.len()];
    if jobs.is_empty() {
        return none;
    }
    let Ok(nonce) = crate::workspace::os_random_hex(12) else {
        return none;
    };
    let nonce = format!("mg{nonce}:");
    let payload = python_text(&json!({"nonce": nonce, "jobs": jobs}).to_string());
    let code = format!("{HARNESS}\n_magnesium_check({payload})\n");
    let Ok(ran) = crate::compute::run_harness(code) else {
        return none;
    };
    let lines = ran["stdout"].as_str().unwrap_or_default().lines();
    let mut found: BTreeMap<usize, Value> = lines
        .filter_map(|line| {
            let (index, body) = line.strip_prefix(&nonce)?.split_once(':')?;
            Some((index.parse().ok()?, serde_json::from_str(body).ok()?))
        })
        .collect();
    let nothing = match ran["timed_out"] == true {
        true => Ran::OutOfTime,
        false => Ran::Nothing,
    };
    let each = 0..jobs.len();
    each.map(|at| found.remove(&at).map_or(nothing.clone(), Ran::Gave))
        .collect()
}

fn told(value: &Value, key: &str) -> Option<String> {
    let text = value[key].as_str()?.split_whitespace();
    let text = text.collect::<Vec<_>>().join(" ");
    Some(match text.char_indices().nth(TOLD_CHARS) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text,
    })
}

fn posed(check: Check, ran: Ran) -> Result<Option<Kept>, String> {
    let field = format!("check_{}", check.kind);
    match ran {
        Ran::Gave(value) if value["ok"] == true => told(&value, "expected")
            .map(|expected| Some(Kept { check, expected }))
            .ok_or_else(|| format!("{field} gave no expected value")),
        Ran::Gave(value) if value["unavailable"] == true => Ok(None),
        Ran::Gave(value) => {
            Err(told(&value, "why").unwrap_or_else(|| format!("{field} did not run")))
        }
        Ran::OutOfTime | Ran::Unavailable => Ok(None),
        Ran::Nothing => Err(format!("{field} stopped before it gave a result")),
    }
}

fn judged(ran: &Ran) -> Judged {
    let unread = |why: &str| Judged {
        verdict: "error",
        expected: None,
        why: Some(why.to_owned()),
    };
    match ran {
        Ran::Gave(value) => {
            let verdict = match value["verdict"].as_str() {
                Some("pass") => "pass",
                Some("fail") => "fail",
                _ => "error",
            };
            Judged {
                verdict,
                expected: told(value, "expected"),
                why: told(value, "why").filter(|_| verdict == "error"),
            }
        }
        Ran::OutOfTime => unread("the check ran out of time"),
        Ran::Nothing => unread("the check gave no result"),
        Ran::Unavailable => unread("the check could not run here"),
    }
}

fn check_for(
    conn: &Connection,
    task: &Task,
    named: Option<&str>,
    alone: bool,
) -> rusqlite::Result<Option<Stored>> {
    let whole = task.reference.trim();
    let question = named.unwrap_or(whole);
    if alone || question == whole {
        let own = "SELECT check_no AS no, kind, source FROM checks WHERE task_no = ?1";
        if let Some(found) = conn.row(own, [task.no])? {
            return Ok(Some(found));
        }
    }
    conn.row(
        "SELECT c.check_no AS no, c.kind, c.source FROM task_openings l
           JOIN openings o ON o.opening_no = l.opening_no
           JOIN checks c ON c.opening_no = o.opening_no
          WHERE l.task_no = ?1 AND lower(trim(o.ref)) = lower(?2)
          ORDER BY o.opening_no DESC LIMIT 1",
        params![task.no, question],
    )
}

pub(crate) fn prepare(book: &Book, open: Option<&Task>, request: &TurnRequest) -> Done<Prepared> {
    let mut jobs = Vec::new();
    let task = request.reply.as_ref().and_then(|reply| reply.task.as_ref());
    let task = task.and_then(|task| {
        let check = Check::chosen(&task.check_expr, &task.check_script)?;
        Some((format!("task {}", task.reference.trim()), check))
    });
    let openings = request.opening.iter().map(|opening| {
        let check = Check::chosen(&opening.check_expr, &opening.check_script)?;
        Some((format!("opening task {}", opening.reference.trim()), check))
    });
    let openings: Vec<_> = openings.collect();
    jobs.extend(
        task.iter()
            .chain(openings.iter().flatten())
            .map(|(_, check)| check.job("pose", None)),
    );
    let mut asked = Vec::new();
    for answer in &request.answers {
        let named = answer.question();
        let expr = kept_words(answer.expr.as_deref());
        asked.push(match open.zip(expr) {
            Some((task, expr)) if task.takes(book.conn, named)? => {
                let found = check_for(book.conn, task, named, request.answers.len() == 1)?;
                found.map(|found| (found.no, expr.to_owned(), found))
            }
            _ => None,
        });
    }
    for (_, expr, Stored { kind, source, .. }) in asked.iter().flatten() {
        let check = Check {
            kind: kind.clone(),
            source: source.clone(),
        };
        jobs.push(check.job("judge", Some(expr)));
    }
    let mut ran = run(&jobs).into_iter();
    let mut next = || ran.next().unwrap_or(Ran::Unavailable);
    let mut keep = |one: Option<(String, Check)>| {
        match one {
        None => Ok(None),
        Some((place, check)) => posed(check, next()).map_err(|why| {
            format!(
                "turn: the check on {place} was refused, and nothing of this turn was recorded: {why}. Fix it and send the turn again, or send it without the check. This message is for you, not the learner."
            )
        }),
    }
    };
    let task = keep(task)?;
    let openings = openings
        .into_iter()
        .map(&mut keep)
        .collect::<Result<_, _>>()?;
    let mut judge = |(check_no, expr, _)| (check_no, expr, judged(&next()));
    Ok(Prepared {
        task,
        openings,
        judged: asked.into_iter().map(|one| one.map(&mut judge)).collect(),
    })
}

pub(super) fn keep(
    tx: &Connection,
    (column, owner): (&str, i64),
    kept: Option<Kept>,
    now_ms: i64,
) -> Done {
    if let Some(Kept { check, expected }) = kept {
        tx.execute(
            &format!(
                "INSERT OR IGNORE INTO checks({column}, kind, source, expected, at_ms) VALUES(?1, ?2, ?3, ?4, ?5)"
            ),
            params![owner, check.kind, check.source, expected, now_ms],
        )?;
    }
    Ok(())
}

fn clash(judged: &Judged, answered: &Answered) -> Option<String> {
    let mut marks = answered.marks.iter().map(|part| part.mark);
    let (marked, how) = match judged.verdict {
        "fail" if marks.all(|mark| mark == Mark::Right) => ("right", "does not equal"),
        "pass" if marks.all(|mark| matches!(mark, Mark::Wrong | Mark::Blank)) => {
            ("wrong", "equals")
        }
        _ => return None,
    };
    let expected = judged
        .expected
        .as_ref()
        .map(|value| format!(" (expected {value})"));
    let name = match &answered.question {
        Some(question) => format!("{question} ({})", answered.id),
        None => answered.id.clone(),
    };
    Some(format!(
        "{name}: marked {marked}, but the answer sent in expr {how} the pre-committed check{}",
        expected.unwrap_or_default()
    ))
}

impl Prepared {
    pub(super) fn judge(
        &self,
        tx: &Connection,
        answers: &[Answered],
        now_ms: i64,
    ) -> Done<Option<String>> {
        let mut clashes = Vec::new();
        for (answered, judged) in answers.iter().zip(&self.judged) {
            if let Some((check_no, expr, judged)) = judged {
                let Judged {
                    verdict,
                    expected,
                    why,
                } = judged;
                tx.execute(
                    "INSERT INTO main.answer_checks(answer_no, check_no, given, verdict, expected, why, at_ms)
                     VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![answered.no, check_no, expr, verdict, expected, why, now_ms],
                )?;
                clashes.extend(clash(judged, answered));
            }
        }
        Ok((!clashes.is_empty()).then(|| format!("{}. {RECHECK}", clashes.join("; "))))
    }
}

pub(super) fn link(tx: &Connection, turn_no: i64, task: Option<i64>, now_ms: i64) -> Done {
    let since = book::sitting_start(&book::turns(tx, now_ms)?, now_ms);
    let asking = tx.rows::<(i64, String, i64, String, Posed)>(
        "SELECT task_no, ref, turn_no, thread, posed FROM tasks
          WHERE turn_no = ?1 OR task_no = ?2 ORDER BY task_no = ?2, task_no",
        params![turn_no, task],
    )?;
    for (task_no, reference, set_in, thread, posed) in asking {
        let candidates = tx.rows::<Candidate>(
            "SELECT o.opening_no AS opening, o.ref AS reference, o.turn_no AS turn, w.thread,
                    EXISTS(SELECT 1 FROM json_each(o.items_json) i JOIN task_items t ON t.item = i.value
                            WHERE t.task_no = ?1) AS shared,
                    EXISTS(SELECT 1 FROM tasks b WHERE b.task_no < ?1 AND b.turn_no >= o.turn_no
                              AND (b.ref = o.ref COLLATE NOCASE OR b.ref = ?2 COLLATE NOCASE)) AS asked
               FROM openings o JOIN turns w ON w.turn_no = o.turn_no
              WHERE o.turn_no <= ?3 AND o.at_ms >= ?4
              ORDER BY o.turn_no = ?5 DESC, w.thread = ?6 DESC, o.opening_no DESC",
            params![task_no, reference, turn_no, since, set_in, thread],
        )?;
        let whole = reference.trim().to_lowercase();
        let name = |one: &Candidate| one.reference.trim().to_lowercase();
        let its_own = |one: &Candidate| one.turn == set_in && name(one) == whole;
        let paper = !candidates.iter().any(its_own);
        let mut taken = BTreeSet::new();
        for one in &candidates {
            let again = || posed != Posed::NewSetting && one.thread == thread;
            let asks = (paper && one.turn == set_in)
                || (part_of(&whole, &name(one)) && one.shared && (!one.asked || again()));
            if asks && taken.insert(name(one)) {
                tx.execute(
                    "INSERT OR IGNORE INTO task_openings(task_no, opening_no) VALUES(?1, ?2)",
                    params![task_no, one.opening],
                )?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
