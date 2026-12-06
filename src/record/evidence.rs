use std::collections::BTreeMap;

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
    pub(crate) awaiting: usize,
    pub(crate) disputed: usize,
    pub(crate) shown: usize,
    pub(crate) tests: Vec<(String, String, i64)>,
    pub(crate) first_ms: Option<i64>,
    pub(crate) last_ms: Option<i64>,
    pub(crate) last_shown_ms: Option<i64>,
    pub(crate) choice: Option<String>,
    pub(crate) note: Option<String>,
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

pub(crate) fn read(conn: &Connection, view: Option<&RecordView>, now_ms: i64) -> Evidence {
    let mut evidence = Evidence::default();
    for (item, kind, test, mark, outcome, at) in rows(
        conn,
        "SELECT i.item, a.kind, coalesce(a.test, ''), i.mark, i.outcome, a.at_ms
           FROM marks i JOIN answers a ON a.answer_no = i.answer_no
          ORDER BY a.at_ms, a.answer_no",
        |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, i64>(5)?,
            ))
        },
    ) {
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
            "awaiting_second" => entry.awaiting += 1,
            "disputed" => entry.disputed += 1,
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
        let entry = evidence.items.entry(item).or_default();
        entry.shown = usize::try_from(count).unwrap_or(0);
        entry.last_shown_ms = Some(last);
        widen(&mut entry.first_ms, last, false);
    }
    for (item, choice) in rows(
        conn,
        "SELECT c.item, c.choice FROM choices c
          WHERE c.choice_no = (SELECT max(choice_no) FROM choices d WHERE d.item = c.item)",
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
    ) {
        evidence.items.entry(item).or_default().choice = (choice != "back").then_some(choice);
    }
    for (item, note) in rows(
        conn,
        "SELECT n.item, n.text FROM notes n
          WHERE n.answer_no = (SELECT max(m.answer_no) FROM notes m WHERE m.item = n.item)",
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
    ) {
        evidence.items.entry(item).or_default().note = Some(note);
    }
    evidence.practice_at = rows(
        conn,
        "SELECT at_ms FROM answers WHERE kind = 'practice' ORDER BY at_ms",
        |r| r.get::<_, i64>(0),
    );
    let slug = conn
        .query_row(
            "SELECT target FROM turns WHERE at_ms <= ?1 ORDER BY turn_no DESC LIMIT 1",
            [now_ms],
            |r| r.get::<_, Option<String>>(0),
        )
        .optional()
        .ok()
        .flatten()
        .flatten();
    let target = slug
        .as_deref()
        .and_then(|slug| view.and_then(|v| v.targets.iter().find(|t| t.slug == slug)));
    let plan = schedule::compute(conn, target, facts::sitting_start(conn, now_ms), now_ms);
    for (item, entry) in &mut evidence.items {
        entry.due = plan.items.get(item).is_some_and(|p| p.due_on(plan.today));
        entry.facts = facts::phrase(conn, item, now_ms);
    }
    evidence
}
