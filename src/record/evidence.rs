use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{Connection, OptionalExtension};

use super::{facts, schedule};
use crate::course_map::RecordView;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ItemEvidence {
    pub(crate) answers: usize,
    pub(crate) passes: usize,
    pub(crate) practised: usize,
    pub(crate) helped: usize,
    pub(crate) missed: usize,
    pub(crate) shown: usize,
    pub(crate) tests: Vec<(String, String, i64)>,
    pub(crate) first_ms: Option<i64>,
    pub(crate) last_ms: Option<i64>,
    pub(crate) last_shown_ms: Option<i64>,
    pub(crate) choice: Option<String>,
    pub(crate) note: Option<String>,
    pub(crate) noticed: Option<serde_json::Value>,
    pub(crate) steps: usize,
    pub(crate) due: bool,
    pub(crate) facts: String,
}

#[derive(Debug, Default)]
pub(crate) struct Evidence {
    pub(crate) items: BTreeMap<String, ItemEvidence>,
    pub(crate) practice_at: Vec<i64>,
}

fn rows<T>(
    conn: &Connection,
    sql: &str,
    map: impl FnMut(&rusqlite::Row<'_>) -> rusqlite::Result<T>,
) -> Vec<T> {
    let Ok(mut statement) = conn.prepare(sql) else {
        return Vec::new();
    };
    statement
        .query_map([], map)
        .map(|rows| rows.flatten().collect())
        .unwrap_or_default()
}

fn widen(slot: &mut Option<i64>, at: i64, later: bool) {
    *slot = Some(match *slot {
        Some(old) if later => old.max(at),
        Some(old) => old.min(at),
        None => at,
    });
}

#[cfg(test)]
pub(crate) fn read(
    conn: &Connection,
    view: Option<&RecordView>,
    viewed: Option<&str>,
    now_ms: i64,
) -> Evidence {
    read_beside(conn, None, view, viewed, now_ms)
}

pub(crate) fn read_beside(
    conn: &Connection,
    log: Option<&Connection>,
    view: Option<&RecordView>,
    viewed: Option<&str>,
    now_ms: i64,
) -> Evidence {
    let mut evidence = Evidence::default();
    let moves = super::state::Moves::load(conn);
    let mut counted = BTreeSet::new();
    for (answer, item, kind, test, mark, outcome, at) in rows(
        conn,
        "SELECT a.answer_no, i.item, a.kind, coalesce(a.test, ''), i.mark, i.outcome, a.at_ms
           FROM marks i JOIN answers a ON a.answer_no = i.answer_no
          ORDER BY a.at_ms, a.answer_no, i.outcome = 'pass', i.outcome = 'practised'",
        |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, i64>(6)?,
            ))
        },
    ) {
        let item = moves.home(&item);
        if !counted.insert((answer, item.clone())) {
            continue;
        }
        let entry = evidence.items.entry(item).or_default();
        widen(&mut entry.first_ms, at, false);
        widen(&mut entry.last_ms, at, true);
        if kind == "test" {
            entry.tests.push((test, mark, at));
            continue;
        }
        entry.answers += 1;
        match outcome.as_str() {
            "pass" => entry.passes += 1,
            "practised" => entry.practised += 1,
            "helped" => entry.helped += 1,
            "missed" => entry.missed += 1,
            _ => {}
        }
    }
    for (item, count, last) in rows(
        conn,
        "SELECT x.item, count(*), max(t.at_ms) FROM touches x JOIN turns t ON t.turn_no = x.turn_no GROUP BY x.item",
        |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
            ))
        },
    ) {
        let entry = evidence.items.entry(moves.home(&item)).or_default();
        entry.shown += usize::try_from(count).unwrap_or(0);
        widen(&mut entry.last_shown_ms, last, true);
        widen(&mut entry.first_ms, last, false);
    }
    for (item, choice) in rows(
        conn,
        "SELECT item, choice FROM choices ORDER BY choice_no",
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
    ) {
        evidence.items.entry(moves.home(&item)).or_default().choice =
            (choice != "back").then_some(choice);
    }
    for (item, note) in rows(
        conn,
        "SELECT n.item, n.text FROM notes n JOIN answers a ON a.answer_no = n.answer_no
           LEFT JOIN marks m ON m.answer_no = n.answer_no AND m.item = n.item
          WHERE NOT (coalesce(m.mark, '') = 'right' AND a.help = 'none') ORDER BY n.answer_no",
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
    ) {
        evidence.items.entry(moves.home(&item)).or_default().note = Some(note);
    }
    evidence.practice_at = rows(
        conn,
        "SELECT at_ms FROM answers WHERE kind = 'practice' ORDER BY at_ms",
        |r| r.get::<_, i64>(0),
    );
    let mut noticed = super::noticed::rows(conn, &moves, now_ms);
    if let Some(log) = log {
        super::noticed::open_own_messages(log, &mut noticed);
    }
    let forms = super::noticed::forms(conn, &moves, &noticed, now_ms);
    let events = super::state::events(conn, now_ms);
    for item in noticed.keys().chain(forms.keys()).collect::<BTreeSet<_>>() {
        let events = events.get(item).map_or(&[][..], Vec::as_slice);
        let lines = super::noticed::to_json(
            noticed.get(item).map_or(&[], Vec::as_slice),
            forms.get(item).map_or(&[], Vec::as_slice),
            events,
        );
        let entry = evidence.items.entry(item.clone()).or_default();
        entry.steps = events.iter().filter(|event| event.step).count();
        entry.noticed = Some(lines);
    }
    let slug = viewed.map(str::to_owned).or_else(|| {
        conn.query_row(
            "SELECT target FROM turns WHERE at_ms <= ?1 ORDER BY turn_no DESC LIMIT 1",
            [now_ms],
            |r| r.get::<_, Option<String>>(0),
        )
        .optional()
        .ok()
        .flatten()
        .flatten()
    });
    let target = slug
        .as_deref()
        .and_then(|slug| view.and_then(|v| v.targets.iter().find(|t| t.slug == slug)));
    let plan = schedule::compute_in(
        conn,
        view,
        target,
        facts::sitting_start(conn, now_ms),
        now_ms,
    );
    for (item, entry) in &mut evidence.items {
        entry.due = plan.items.get(item).is_some_and(|p| p.due_on(plan.today));
        entry.facts = facts::phrase(conn, item, now_ms);
    }
    evidence
}

pub(crate) fn errors(conn: &Connection, view: Option<&RecordView>) -> serde_json::Value {
    let found: Vec<(String, Option<String>, Option<String>, String)> = rows(
        conn,
        "SELECT i.item, i.error, n.text, a.day FROM marks i JOIN answers a ON a.answer_no = i.answer_no
           LEFT JOIN notes n ON n.answer_no = i.answer_no AND n.item = i.item
          WHERE i.mark <> 'right' AND a.help = 'none' AND coalesce(a.guess, 0) = 0
          ORDER BY a.at_ms DESC, a.answer_no DESC",
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    );
    let count = |kind: Option<&str>| found.iter().filter(|row| row.1.as_deref() == kind).count();
    let latest = found
        .iter()
        .filter(|row| row.1.as_deref() == Some("slip"))
        .take(5)
        .map(|(item, _, note, day)| {
            serde_json::json!({
                "item": item,
                "title": view.and_then(|v| v.items.get(item)),
                "note": note,
                "day": day,
            })
        })
        .collect::<Vec<_>>();
    serde_json::json!({
        "slips": count(Some("slip")),
        "gaps": count(Some("gap")),
        "unsaid": count(None),
        "latest_slips": latest,
    })
}

pub(crate) fn errors_line(conn: &Connection, view: Option<&RecordView>) -> Option<String> {
    let value = errors(conn, view);
    let slips = value["slips"].as_u64().filter(|n| *n > 0)?;
    let latest = value["latest_slips"]
        .as_array()
        .into_iter()
        .flatten()
        .take(3)
        .map(|row| {
            let name = row["title"].as_str().or(row["item"].as_str()).unwrap_or("");
            match row["note"].as_str() {
                Some(note) => format!("{name} ({note})"),
                None => name.to_owned(),
            }
        })
        .collect::<Vec<_>>();
    Some(format!(
        "Answers not right, with no help, so far: {slips} from a slip (the right method, with an arithmetic, sign or copying error), {} from a gap, {} with no kind said. Latest slips: {}.",
        value["gaps"].as_u64().unwrap_or(0),
        value["unsaid"].as_u64().unwrap_or(0),
        latest.join("; ")
    ))
}

pub(crate) const LATER_CHECKS_FOR_A_SENTENCE: u64 = 7;

pub(crate) fn sure_later(sureness: &serde_json::Value) -> Option<serde_json::Value> {
    let sure = sureness
        .as_array()?
        .iter()
        .find(|row| row["said"] == "sure")?;
    let asked = sure["asked_later"].as_u64()?;
    (asked >= LATER_CHECKS_FOR_A_SENTENCE)
        .then(|| serde_json::json!({"asked": asked, "held": sure["held"]}))
}

pub(crate) fn sureness(conn: &Connection) -> serde_json::Value {
    let marked: Vec<(Option<String>, String, String, String, String)> = rows(
        conn,
        "SELECT a.confidence, i.item, i.mark, a.help, a.day FROM marks i JOIN answers a ON a.answer_no = i.answer_no
          WHERE a.kind = 'practice' AND coalesce(a.guess, 0) = 0 ORDER BY a.at_ms, a.answer_no",
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
    );
    let mut out = Vec::new();
    for level in ["sure", "unsure", "guess"] {
        let (mut parts, mut right, mut asked_later, mut held) = (0, 0, 0, 0);
        for (at, (confidence, item, mark, _, day)) in marked.iter().enumerate() {
            if confidence.as_deref() != Some(level) {
                continue;
            }
            parts += 1;
            if mark == "right" {
                right += 1;
            }
            if let Some((_, _, later_mark, later_help, _)) = marked[at + 1..]
                .iter()
                .find(|(_, other, _, _, other_day)| other == item && other_day > day)
            {
                asked_later += 1;
                if later_mark == "right" && later_help == "none" {
                    held += 1;
                }
            }
        }
        if parts > 0 {
            out.push(serde_json::json!({"said": level, "parts": parts, "right": right, "asked_later": asked_later, "held": held}));
        }
    }
    serde_json::Value::Array(out)
}
