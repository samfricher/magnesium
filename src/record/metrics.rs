use std::collections::{BTreeMap, BTreeSet};

use chrono::NaiveDate;
use rusqlite::Connection;
use serde_json::{Value, json};

use super::{evidence, fit};
use crate::course_map::RecordView;

pub(crate) const STATED: [(&str, f64); 3] =
    [("sure", 5.0 / 6.0), ("unsure", 0.5), ("guess", 1.0 / 6.0)];
pub(crate) const CHECKS_FOR_LOG_LOSS: usize = 30;
const UNTYPED: &str = "no knowledge type";

fn rows<T>(
    conn: &Connection,
    sql: &str,
    read: impl Fn(&rusqlite::Row<'_>) -> rusqlite::Result<T>,
) -> Vec<T> {
    let Ok(mut statement) = conn.prepare(sql) else {
        return Vec::new();
    };
    statement
        .query_map([], |row| read(row))
        .map(|found| found.filter_map(Result::ok).collect())
        .unwrap_or_default()
}

fn rounded(value: f64) -> f64 {
    (value * 10_000.0).round() / 10_000.0
}

fn share(part: usize, whole: usize) -> Option<f64> {
    (whole > 0).then(|| rounded(part as f64 / whole as f64))
}

#[derive(Default)]
struct Level {
    answers: usize,
    right: usize,
}

#[derive(Default)]
struct Sureness {
    levels: BTreeMap<&'static str, Level>,
}

impl Sureness {
    fn add(&mut self, said: &str, right: bool) {
        let Some((name, _)) = STATED.iter().find(|(name, _)| *name == said) else {
            return;
        };
        let level = self.levels.entry(name).or_default();
        level.answers += 1;
        level.right += usize::from(right);
    }

    fn to_json(&self) -> Value {
        let answers: usize = self.levels.values().map(|level| level.answers).sum();
        if answers == 0 {
            return json!({"answers": 0});
        }
        let total = answers as f64;
        let (mut brier, mut ece, mut bias) = (0.0, 0.0, 0.0);
        let mut levels = Vec::new();
        for (name, stated) in STATED {
            let Some(level) = self.levels.get(name) else {
                continue;
            };
            let (n, right) = (level.answers as f64, level.right as f64);
            let was_right = right / n;
            brier += right * (1.0 - stated).powi(2) + (n - right) * stated.powi(2);
            ece += n / total * (was_right - stated).abs();
            bias += n / total * (stated - was_right);
            levels.push(json!({
                "said": name,
                "stated": rounded(stated),
                "answers": level.answers,
                "right": level.right,
                "share_right": rounded(was_right),
            }));
        }
        json!({
            "answers": answers,
            "levels": levels,
            "brier": rounded(brier / total),
            "ece": rounded(ece),
            "overconfidence": rounded(bias),
        })
    }
}

fn calibration(conn: &Connection, view: Option<&RecordView>) -> Value {
    let marked: Vec<(String, String, String)> = rows(
        conn,
        "SELECT a.confidence, i.item, i.mark FROM marks i JOIN answers a ON a.answer_no = i.answer_no
          WHERE a.confidence IS NOT NULL AND a.help = 'none' AND coalesce(a.guess, 0) = 0
            AND (i.source IS NULL OR i.source = 'closed')
          ORDER BY a.at_ms, a.answer_no",
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    );
    let mut overall = Sureness::default();
    let mut by_type: BTreeMap<&str, Sureness> = BTreeMap::new();
    for (said, item, mark) in &marked {
        let right = mark == "right";
        overall.add(said, right);
        if let Some(view) = view {
            let known = view.kinds.get(item).map_or(UNTYPED, String::as_str);
            by_type.entry(known).or_default().add(said, right);
        }
    }
    let mut out = overall.to_json();
    out["counted"] = json!(
        "answers given with no help and not said to have the source open, where the learner said how sure they were before the mark; right is 1 and anything else is 0"
    );
    out["by_knowledge_type"] = Value::Object(
        by_type
            .iter()
            .map(|(known, found)| ((*known).to_owned(), found.to_json()))
            .collect(),
    );
    out["on_a_later_day"] = evidence::sureness(conn);
    out
}

fn forecast(conn: &Connection, now_ms: i64) -> Value {
    let found = fit::checks(conn, now_ms);
    let mut out = json!({
        "checks": found.len(),
        "checks_for_a_number": CHECKS_FOR_LOG_LOSS,
        "checks_for_a_fit": fit::CHECKS_TO_FIT,
        "log_loss_standard": null,
        "log_loss_constant": null,
        "last_fit": fit::last(conn).map(|fit| fit.to_json()),
    });
    if found.len() < CHECKS_FOR_LOG_LOSS {
        return out;
    }
    let recalled = found
        .iter()
        .filter(|item| item.reviews.last().is_some_and(|review| review.rating > 1))
        .count();
    let rate = recalled as f64 / found.len() as f64;
    let constant = if rate <= 0.0 || rate >= 1.0 {
        0.0
    } else {
        -(rate * rate.ln() + (1.0 - rate) * (1.0 - rate).ln())
    };
    out["log_loss_standard"] = json!(fit::standard_loss(&found).map(|loss| rounded(loss.into())));
    out["log_loss_constant"] = json!(rounded(constant));
    out["recalled"] = json!(rounded(rate));
    out
}

fn solutions(conn: &Connection) -> Value {
    let tasks: i64 = conn
        .query_row("SELECT count(*) FROM tasks", [], |r| r.get(0))
        .unwrap_or(0);
    let given: Vec<(i64, bool)> = rows(
        conn,
        "SELECT t.task_no,
                max(CASE WHEN k.message = 'explain' OR coalesce(
                      (SELECT w.state FROM wishes w
                        WHERE w.wish = 'answers_only' AND w.turn_no <= o.turn_no
                        ORDER BY w.wish_no DESC LIMIT 1), 0) = 1
                    THEN 1 ELSE 0 END)
           FROM tasks t
           JOIN task_items ti ON ti.task_no = t.task_no
           JOIN touches o ON o.item = ti.item AND o.how = 'worked' AND o.turn_no > t.turn_no
           JOIN turn_kinds k ON k.turn_no = o.turn_no
          WHERE o.turn_no = (
                  SELECT min(p.turn_no) FROM touches p
                    JOIN task_items pi ON pi.item = p.item AND pi.task_no = t.task_no
                   WHERE p.how = 'worked' AND p.turn_no > t.turn_no)
            AND o.turn_no < coalesce((SELECT min(a.turn_no) FROM answers a WHERE a.task_no = t.task_no), o.turn_no + 1)
            AND (t.closed_turn IS NULL OR o.turn_no <= t.closed_turn)
          GROUP BY t.task_no",
        |r| Ok((r.get(0)?, r.get(1)?)),
    );
    let asked = given.iter().filter(|(_, asked)| *asked).count();
    let unasked = given.len() - asked;
    json!({
        "tasks": tasks,
        "worked_before_an_attempt": given.len(),
        "learner_asked": asked,
        "unasked": unasked,
        "rate": share(unasked, usize::try_from(tasks).unwrap_or(0)),
        "counted": "tasks whose item the tutor worked in full after posing the task and before any answer to it; unasked leaves out turns where the learner asked for an explanation or had answers-only on",
    })
}

pub(super) fn called_slips(conn: &Connection) -> BTreeSet<(i64, String)> {
    let mut answers: BTreeMap<i64, std::collections::VecDeque<i64>> = BTreeMap::new();
    for (turn, answer) in rows(
        conn,
        "SELECT turn_no, answer_no FROM main.answers ORDER BY answer_no",
        |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)),
    ) {
        answers.entry(turn).or_default().push_back(answer);
    }
    let mut called = BTreeSet::new();
    for (turn, text) in rows(
        conn,
        "SELECT turn_no, record_json FROM (
           SELECT turn_no, 0 AS nth, record_json FROM turns
           UNION ALL SELECT turn_no, amendment_no, record_json FROM amendments)
          WHERE turn_no IN (SELECT turn_no FROM main.answers)
          ORDER BY turn_no, nth",
        |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
    ) {
        let Ok(record) = serde_json::from_str::<Value>(&text) else {
            continue;
        };
        for answer in record["answers"].as_array().into_iter().flatten() {
            let Some(answer_no) = answers.get_mut(&turn).and_then(|rows| rows.pop_front()) else {
                break;
            };
            if answer["help"].as_str().is_some_and(|help| help != "none") {
                continue;
            }
            for part in answer["items"].as_array().into_iter().flatten() {
                if part["error"] == "slip"
                    && part["mark"] != "right"
                    && let Some(item) = part["item"].as_str()
                {
                    called.insert((answer_no, item.trim().to_owned()));
                }
            }
        }
    }
    called
}

fn slips(conn: &Connection) -> Value {
    let mut kept: BTreeSet<(i64, String)> = BTreeSet::new();
    let mut counted: BTreeSet<(i64, String)> = BTreeSet::new();
    for (answer, item, slip) in rows(
        conn,
        "SELECT a.answer_no, i.item, coalesce(i.error = 'slip' AND a.help = 'none', 0)
           FROM answer_items i JOIN answers a ON a.answer_no = i.answer_no",
        |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, bool>(2)?,
            ))
        },
    ) {
        if slip {
            kept.insert((answer, item.clone()));
        }
        counted.insert((answer, item));
    }
    let called: BTreeSet<_> = called_slips(conn).intersection(&counted).cloned().collect();
    let recorded_as_gap = called.difference(&kept).count();
    json!({
        "called_a_slip": called.len(),
        "kept_as_a_slip": called.len() - recorded_as_gap,
        "recorded_as_a_gap": recorded_as_gap,
        "rate": share(recorded_as_gap, called.len()),
        "counted": "unaided answers not right that the tutor called a slip; one is recorded as a gap when the item already has a slip since its last pass",
    })
}

fn checks(conn: &Connection) -> Value {
    let found: Vec<(String, bool, bool)> = rows(
        conn,
        "SELECT c.verdict,
                NOT EXISTS(SELECT 1 FROM answer_items i WHERE i.answer_no = c.answer_no AND i.mark <> 'right'),
                EXISTS(SELECT 1 FROM marks m WHERE m.answer_no = c.answer_no AND m.mark <> m.first_mark)
           FROM answer_checks c",
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    );
    let count = |verdict: &str| found.iter().filter(|row| row.0 == verdict).count();
    let disagreed: Vec<&(String, bool, bool)> = found
        .iter()
        .filter(|(verdict, marked_right, _)| {
            (verdict == "fail" && *marked_right) || (verdict == "pass" && !*marked_right)
        })
        .collect();
    let corrected = disagreed.iter().filter(|row| row.2).count();
    let decided = count("pass") + count("fail");
    let computes: i64 = conn
        .query_row("SELECT count(*) FROM computes", [], |r| r.get(0))
        .unwrap_or(0);
    json!({
        "answers_checked": found.len(),
        "pass": count("pass"),
        "fail": count("fail"),
        "error": count("error"),
        "disagreed_with_the_first_mark": disagreed.len(),
        "corrected_after": corrected,
        "catch_rate": share(disagreed.len(), decided),
        "compute_calls": computes,
        "counted": "answers with a symbolic check; a check disagrees when it fails an answer first marked right in every part, or passes one first marked otherwise",
    })
}

fn cadence(conn: &Connection, today: NaiveDate) -> Value {
    let days: Vec<NaiveDate> = rows(conn, "SELECT DISTINCT day FROM turns ORDER BY day", |r| {
        r.get::<_, String>(0)
    })
    .into_iter()
    .filter_map(|day| day.parse().ok())
    .collect();
    let (Some(first), Some(last)) = (days.first(), days.last()) else {
        return json!({"days": 0});
    };
    let mut gaps: Vec<i64> = days
        .windows(2)
        .map(|pair| (pair[1] - pair[0]).num_days())
        .collect();
    gaps.sort_unstable();
    let median = match gaps.len() {
        0 => None,
        n if n % 2 == 1 => Some(gaps[n / 2] as f64),
        n => Some((gaps[n / 2 - 1] + gaps[n / 2]) as f64 / 2.0),
    };
    let within = |span: i64| {
        days.iter()
            .filter(|day| (0..span).contains(&(today - **day).num_days()))
            .count()
    };
    json!({
        "days": days.len(),
        "first": first.to_string(),
        "last": last.to_string(),
        "days_since_last": (today - *last).num_days(),
        "in_last_7": within(7),
        "in_last_28": within(28),
        "median_gap_days": median,
        "longest_gap_days": gaps.last(),
        "counted": "study days with at least one recorded turn; a study day turns at the rollover hour",
    })
}

pub(crate) fn read(conn: &Connection, view: Option<&RecordView>, now_ms: i64) -> Value {
    json!({
        "record": "found",
        "as_of": crate::sittings::local_day(now_ms).to_string(),
        "calibration": calibration(conn, view),
        "forecast": forecast(conn, now_ms),
        "full_solutions": solutions(conn),
        "slips": slips(conn),
        "symbolic_checks": checks(conn),
        "return_cadence": cadence(conn, crate::sittings::local_day(now_ms)),
    })
}

fn percent(value: &Value) -> String {
    value
        .as_f64()
        .map_or_else(|| "none yet".to_owned(), |v| format!("{:.0}%", v * 100.0))
}

fn calibration_lines(name: &str, found: &Value, out: &mut Vec<String>) {
    let answers = found["answers"].as_u64().unwrap_or(0);
    if answers == 0 {
        return;
    }
    let levels = found["levels"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|level| {
            format!(
                "{} {} of {} right",
                level["said"].as_str().unwrap_or(""),
                level["right"],
                level["answers"]
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    out.push(format!(
        "  {name}: {answers} answers ({levels}). Brier {:.3}, ECE {:.3}, overconfidence {:+.3}.",
        found["brier"].as_f64().unwrap_or(0.0),
        found["ece"].as_f64().unwrap_or(0.0),
        found["overconfidence"].as_f64().unwrap_or(0.0),
    ));
}

pub(crate) fn text(value: &Value) -> String {
    if value["record"] != "found" {
        return "No record of answers yet.".to_owned();
    }
    let mut out = vec![format!(
        "Metrics as of {}",
        value["as_of"].as_str().unwrap_or("")
    )];
    out.push(String::new());
    out.push("Sureness against marks".to_owned());
    let calibration = &value["calibration"];
    if calibration["answers"].as_u64().unwrap_or(0) == 0 {
        out.push("  No unaided answer has a stated sureness yet.".to_owned());
    } else {
        calibration_lines("All", calibration, &mut out);
        for (known, found) in calibration["by_knowledge_type"]
            .as_object()
            .into_iter()
            .flatten()
        {
            calibration_lines(known, found, &mut out);
        }
        out.push(
            "  Sure counts as 0.83, unsure as 0.50, guess as 0.17. Overconfidence above zero means more sure than right."
                .to_owned(),
        );
    }
    for row in calibration["on_a_later_day"]
        .as_array()
        .into_iter()
        .flatten()
    {
        out.push(format!(
            "  Said {}: asked again on a later day {} times, right with no help {}.",
            row["said"].as_str().unwrap_or(""),
            row["asked_later"],
            row["held"]
        ));
    }
    out.push(String::new());
    out.push("Forecast of recall".to_owned());
    let forecast = &value["forecast"];
    match forecast["log_loss_standard"].as_f64() {
        Some(loss) => out.push(format!(
            "  {} checks, {} recalled. Log loss {:.3} with the standard weights, {:.3} for a constant guess.",
            forecast["checks"],
            percent(&forecast["recalled"]),
            loss,
            forecast["log_loss_constant"].as_f64().unwrap_or(0.0)
        )),
        None => out.push(format!(
            "  {} of the {} checks a number needs.",
            forecast["checks"], forecast["checks_for_a_number"]
        )),
    }
    if let Some(why) = forecast["last_fit"]["why"].as_str() {
        out.push(format!("  Last fit: {why}."));
    }
    out.push(String::new());
    out.push("The tutor".to_owned());
    let solutions = &value["full_solutions"];
    out.push(format!(
        "  Full solution before an attempt, unasked: {} of {} tasks ({}); asked for: {}.",
        solutions["unasked"],
        solutions["tasks"],
        percent(&solutions["rate"]),
        solutions["learner_asked"]
    ));
    let slips = &value["slips"];
    out.push(format!(
        "  Called a slip: {}; recorded as a gap instead: {} ({}).",
        slips["called_a_slip"],
        slips["recorded_as_a_gap"],
        percent(&slips["rate"])
    ));
    let checks = &value["symbolic_checks"];
    out.push(format!(
        "  Symbolic checks: {} answers, {} disagreed with the first mark ({}), {} corrected after.",
        checks["answers_checked"],
        checks["disagreed_with_the_first_mark"],
        percent(&checks["catch_rate"]),
        checks["corrected_after"]
    ));
    out.push(String::new());
    out.push("Coming back".to_owned());
    let cadence = &value["return_cadence"];
    if cadence["days"].as_u64().unwrap_or(0) == 0 {
        out.push("  No study day yet.".to_owned());
    } else {
        out.push(format!(
            "  {} study days from {} to {}; {} in the last 7 days, {} in the last 28.",
            cadence["days"],
            cadence["first"].as_str().unwrap_or(""),
            cadence["last"].as_str().unwrap_or(""),
            cadence["in_last_7"],
            cadence["in_last_28"]
        ));
        if let Some(median) = cadence["median_gap_days"].as_f64() {
            out.push(format!(
                "  Median gap {median} days, longest {} days, last studied {} days ago.",
                cadence["longest_gap_days"], cadence["days_since_last"]
            ));
        }
    }
    out.join("\n")
}
