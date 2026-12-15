use std::collections::BTreeSet;

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

use super::turn::{Committed, Mark, wire};
use crate::course_map::RecordView;

const SITTING_GAP_MS: i64 = 3 * 60 * 60 * 1000;
const LISTED: usize = 6;
const MISSES: usize = 20;
const OPEN_TASK_CHARS: usize = 200;
const WRAPPER: [&str; 3] = [
    "1. Ask how they prepared: what they did, for how long, and how much of it was answering from a blank page.",
    "2. Go through each lost mark with them and sort it: a gap (could not do it), recognised but not recalled (knew it on sight, could not produce it), or a slip (could do it, did it wrong).",
    "3. Have them state one rule for next time, aimed at the largest kind, as \"If <situation>, then I <action>\". Save their words with course_map write, facts.study_rule, on this target; the next plan is built on it.",
];
pub(crate) const DISPUTED: &str = "The learner disputes these marks. Look again at what they sent, attachments included, and at your key. Send correct for a mark that was wrong; where it stands, say why in a line or two.";

fn rows<T>(
    conn: &Connection,
    sql: &str,
    params: impl rusqlite::Params,
    map: impl FnMut(&rusqlite::Row<'_>) -> rusqlite::Result<T>,
) -> Vec<T> {
    let Ok(mut statement) = conn.prepare(sql) else {
        return Vec::new();
    };
    statement
        .query_map(params, map)
        .map(|rows| rows.flatten().collect())
        .unwrap_or_default()
}

pub(crate) fn sitting_start(conn: &Connection, now_ms: i64) -> i64 {
    let times = rows(
        conn,
        "SELECT t.at_ms, EXISTS(SELECT 1 FROM sitting_ends e WHERE e.turn_no = t.turn_no)
           FROM turns t WHERE t.at_ms <= ?1 ORDER BY t.at_ms DESC LIMIT 2000",
        [now_ms],
        |r| Ok((r.get::<_, i64>(0)?, r.get::<_, bool>(1)?)),
    );
    let mut start = now_ms;
    let mut previous = now_ms;
    for (at, ended) in times {
        if previous - at >= SITTING_GAP_MS || (ended && at < now_ms) {
            break;
        }
        start = at;
        previous = at;
    }
    start
}

fn clock(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|t| t.with_timezone(&chrono::Local).format("%H:%M").to_string())
        .unwrap_or_default()
}

fn when(ms: i64, now_ms: i64) -> String {
    let day = crate::sittings::local_day(ms);
    let today = crate::sittings::local_day(now_ms);
    match (today - day).num_days() {
        0 => "today".into(),
        1 => "yesterday".into(),
        _ => day.to_string(),
    }
}

fn clip(text: &str, chars: usize) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() <= chars {
        return text;
    }
    format!("{}…", text.chars().take(chars).collect::<String>())
}

#[derive(Default)]
struct ItemRecord {
    answers: usize,
    passes: usize,
    practised: usize,
    last_ms: Option<i64>,
    tests: Vec<(String, String)>,
    note: Option<String>,
    choice: Option<(String, i64, Option<String>, bool)>,
}

fn item_record(conn: &Connection, item: &str) -> ItemRecord {
    let mut record = ItemRecord::default();
    let named = super::state::Moves::load(conn).from(item);
    let named = serde_json::to_string(&named).unwrap_or_default();
    let mut counted = None;
    for (answer, kind, test, mark, outcome, at) in rows(
        conn,
        "SELECT a.answer_no, a.kind, coalesce(a.test, ''), i.mark, i.outcome, a.at_ms
           FROM marks i JOIN answers a ON a.answer_no = i.answer_no
          WHERE i.item IN (SELECT value FROM json_each(?1))
          ORDER BY a.answer_no, i.outcome = 'pass', i.outcome = 'practised'",
        [&named],
        |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, i64>(5)?,
            ))
        },
    ) {
        if counted.replace(answer) == Some(answer) {
            continue;
        }
        if kind == "test" {
            record.tests.push((test, mark));
            continue;
        }
        record.answers += 1;
        match outcome.as_str() {
            "pass" => record.passes += 1,
            "practised" => record.practised += 1,
            _ => {}
        }
        record.last_ms = Some(record.last_ms.map_or(at, |last| last.max(at)));
    }
    record.note = conn
        .query_row(
            "SELECT n.text FROM notes n JOIN answers a ON a.answer_no = n.answer_no
              WHERE n.item IN (SELECT value FROM json_each(?1)) ORDER BY a.answer_no DESC LIMIT 1",
            [&named],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten();
    record.choice = conn
        .query_row(
            "SELECT choice, at_ms, holds, target IS NULL FROM choices
              WHERE item IN (SELECT value FROM json_each(?1)) ORDER BY choice_no DESC LIMIT 1",
            [&named],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()
        .ok()
        .flatten();
    record
}

pub(crate) fn phrase(conn: &Connection, item: &str, now_ms: i64) -> String {
    let record = item_record(conn, item);
    let mut parts = Vec::new();
    if record.answers == 0 {
        parts.push("never answered in practice".to_owned());
    } else {
        let answers = if record.answers == 1 {
            "1 answer".to_owned()
        } else {
            format!("{} answers", record.answers)
        };
        let passes = match record.passes {
            0 => "none from a blank page".to_owned(),
            n => format!("{n} from a blank page"),
        };
        parts.push(format!("{answers}, {passes}"));
        if record.practised > 0 {
            parts.push(format!("{} practised the same day", record.practised));
        }
        if let Some(last) = record.last_ms {
            parts.push(format!("last {}", when(last, now_ms)));
        }
    }
    for (test, mark) in &record.tests {
        parts.push(format!("on {test}: {mark}"));
    }
    match &record.choice {
        Some((choice, at, _, _)) if choice == "set_aside" => {
            parts.push(format!("set aside {}", when(*at, now_ms)))
        }
        Some((choice, _, holds, untargeted)) if choice == "cut" => {
            let cut = if *untargeted {
                "cut with no test named"
            } else {
                "cut from this test"
            };
            parts.push(match holds {
                Some(holds) => format!("{cut}, keeps: {}", clip(holds, 80)),
                None => cut.to_owned(),
            })
        }
        _ => {}
    }
    if let Some(note) = &record.note {
        parts.push(format!("last note: {}", clip(note, 120)))
    }
    parts.join("; ")
}

pub(crate) fn this_sitting(conn: &Connection, item: &str, since: i64) -> Option<String> {
    let turns = rows(
        conn,
        "SELECT t.at_ms, t.message FROM turn_kinds t
          WHERE t.at_ms >= ?2 AND (
                EXISTS(SELECT 1 FROM touches x WHERE x.turn_no = t.turn_no AND x.item = ?1)
             OR EXISTS(SELECT 1 FROM answers a JOIN answer_items i ON i.answer_no = a.answer_no
                        WHERE a.turn_no = t.turn_no AND i.item = ?1)
             OR EXISTS(SELECT 1 FROM tasks k JOIN task_items i ON i.task_no = k.task_no
                        WHERE k.turn_no = t.turn_no AND i.item = ?1))
          ORDER BY t.at_ms",
        params![item, since],
        |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
    );
    let (first, last) = (turns.first()?.0, turns.last()?.0);
    let explains = turns.iter().filter(|(_, m)| m == "explain").count();
    let minutes = (last - first) / 60_000;
    let mut text = format!(
        "this sitting: {} {} over {minutes} min",
        turns.len(),
        if turns.len() == 1 { "turn" } else { "turns" }
    );
    if explains > 0 {
        text.push_str(&format!(
            ", {explains} {} asked for",
            if explains == 1 {
                "explanation"
            } else {
                "explanations"
            }
        ));
    }
    Some(text)
}

pub(crate) fn open_task(conn: &Connection, thread: &str) -> Option<String> {
    open_task_with(conn, None, Some(thread))
}

fn known(view: Option<&RecordView>, item: &str, text: String) -> String {
    match view.and_then(|v| v.knowledge(item)) {
        Some(kind) => format!("{kind}; {text}"),
        None => text,
    }
}

fn open_task_with(
    conn: &Connection,
    view: Option<&RecordView>,
    thread: Option<&str>,
) -> Option<String> {
    let (task_no, reference, posed): (i64, String, String) = conn
        .query_row(
            "SELECT task_no, ref, posed FROM tasks k WHERE k.closed_turn IS NULL
                AND (?1 IS NULL OR k.thread = ?1 OR NOT EXISTS(SELECT 1 FROM tasks m WHERE m.thread = ?1))
              ORDER BY k.task_no DESC LIMIT 1",
            [thread],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
        .ok()
        .flatten()?;
    let items = rows(
        conn,
        "SELECT item FROM task_items WHERE task_no = ?1 ORDER BY item",
        [task_no],
        |r| r.get::<_, String>(0),
    );
    let posed = match posed.as_str() {
        "step_supplied" => "with a step supplied",
        "new_setting" => "in a new setting",
        _ => "as the source poses it",
    };
    let items = items
        .into_iter()
        .map(|item| match view.and_then(|v| v.knowledge(&item)) {
            Some(kind) => format!("{item} [{kind}]"),
            None => item,
        })
        .collect::<Vec<_>>();
    Some(format!("{reference} ({}), posed {posed}", items.join(", ")))
}

fn latest_misses(conn: &Connection, view: Option<&RecordView>, now_ms: i64) -> Vec<String> {
    const NOT_A_SLIP: &str = "m.mark <> 'right' AND coalesce(a.guess, 0) = 0 AND NOT (a.help = 'none' AND coalesce(m.error, '') = 'slip')";
    let notes = rows(
        conn,
        &format!(
            "SELECT n.item, n.text, a.at_ms,
                    (SELECT count(*) FROM marks m JOIN answers a ON a.answer_no = m.answer_no
                      WHERE m.item = n.item AND {NOT_A_SLIP})
               FROM notes n
               JOIN marks m ON m.answer_no = n.answer_no AND m.item = n.item
               JOIN answers a ON a.answer_no = n.answer_no
              WHERE {NOT_A_SLIP}
              ORDER BY a.at_ms DESC, a.answer_no DESC LIMIT ?1"
        ),
        [MISSES as i64],
        |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, i64>(3)?,
            ))
        },
    );
    if notes.is_empty() {
        return Vec::new();
    }
    let mut lines = vec![
        "Latest misses that were not slips, newest first, each with the note written then:"
            .to_owned(),
    ];
    for (item, note, at, times) in notes {
        let name = match view.and_then(|v| v.items.get(&item)) {
            Some(title) => format!("{item} ({title})"),
            None => item,
        };
        let times = if times > 1 {
            format!(", missed {times} times")
        } else {
            String::new()
        };
        lines.push(format!(
            "- {name}, {}{times}: {}",
            when(at, now_ms),
            clip(&note, 160)
        ));
    }
    lines
}

pub(crate) fn answers_only(conn: &Connection, since: i64) -> bool {
    conn.query_row(
        "SELECT state FROM wishes WHERE wish = 'answers_only' AND at_ms >= ?1 ORDER BY wish_no DESC LIMIT 1",
        [since],
        |r| r.get::<_, bool>(0),
    )
    .optional()
    .ok()
    .flatten()
    .unwrap_or(false)
}

fn kind_words(error: Option<super::turn::ErrorKind>) -> &'static str {
    match error {
        Some(super::turn::ErrorKind::Slip) => "",
        Some(super::turn::ErrorKind::Gap) => ", a gap: any pass the item had no longer counts",
        None => ", no kind said, so it counts as a gap: any pass the item had no longer counts",
    }
}

fn outcome_words(outcome: &str) -> &'static str {
    match outcome {
        "pass" => "a pass",
        "practised" => "practised, not a pass",
        "helped" => "helped, not a pass",
        "missed" => "not a pass",
        _ => "a real test's mark",
    }
}

fn target_line(view: Option<&RecordView>, target: Option<&str>, now_ms: i64) -> Option<String> {
    let slug = target?;
    let found = view.and_then(|v| v.targets.iter().find(|t| t.slug == slug));
    let Some(found) = found else {
        return Some(format!("Target: {slug}."));
    };
    let mut line = format!("Target: {} ({slug})", found.label);
    if let Some(at) = &found.at {
        let days = chrono::NaiveDate::parse_from_str(at.get(..10).unwrap_or(""), "%Y-%m-%d")
            .ok()
            .map(|day| (day - crate::sittings::local_day(now_ms)).num_days());
        match days {
            Some(days) if days >= 0 => line.push_str(&format!(", {at}, {days} days from today")),
            _ => line.push_str(&format!(", {at}")),
        }
    }
    line.push('.');
    if let Some((n, title)) = &found.next_block {
        line.push_str(&format!(" Next in the plan: block {n}, {title}."));
    }
    Some(line)
}

pub(crate) struct Written {
    pub(crate) reference: String,
    pub(crate) items: Vec<String>,
    pub(crate) text: String,
    pub(crate) key: String,
    pub(crate) at_ms: i64,
    pub(crate) posed: bool,
}

pub(crate) fn written_openings(conn: &Connection, since: i64) -> Vec<Written> {
    rows(
        conn,
        "SELECT o.ref, o.items_json, o.text, o.key, o.at_ms,
                EXISTS(SELECT 1 FROM tasks k WHERE k.ref = o.ref AND k.turn_no >= o.turn_no)
           FROM openings o
          WHERE o.at_ms >= ?1
            AND o.opening_no = (SELECT max(p.opening_no) FROM openings p
                                 WHERE p.ref = o.ref AND p.at_ms >= ?1)
          ORDER BY o.opening_no",
        [since],
        |r| {
            Ok(Written {
                reference: r.get(0)?,
                items: serde_json::from_str(&r.get::<_, String>(1)?).unwrap_or_default(),
                text: r.get(2)?,
                key: r.get(3)?,
                at_ms: r.get(4)?,
                posed: r.get(5)?,
            })
        },
    )
}

fn opening_lines(conn: &Connection, since: i64) -> Vec<String> {
    let waiting = written_openings(conn, since)
        .into_iter()
        .filter(|task| !task.posed)
        .collect::<Vec<_>>();
    if waiting.is_empty() {
        return Vec::new();
    }
    let mut lines = vec![
        "Opening tasks written this sitting and not posed yet, each with the key written before it: pose them in order, each whole, and mark against its key."
            .to_owned(),
    ];
    for (n, task) in waiting.iter().enumerate() {
        lines.push(format!(
            "{}. {} ({}): {} Key: {}",
            n + 1,
            task.reference,
            task.items.join(", "),
            task.text,
            task.key
        ));
    }
    lines
}

fn just_checks_asked(conn: &Connection, since: i64) -> bool {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM turns WHERE at_ms >= ?1
                        AND json_extract(record_json, '$.just_checks') = 1)",
        [since],
        |r| r.get(0),
    )
    .unwrap_or(false)
}

fn opening_fact(
    conn: &Connection,
    view: Option<&RecordView>,
    target: Option<&str>,
    since: i64,
    now_ms: i64,
) -> String {
    let written = written_openings(conn, since);
    let covered: BTreeSet<&String> = written.iter().flat_map(|task| task.items.iter()).collect();
    let mut text = format!(
        "{} opening {} kept with {}, before any is posed: {}.",
        written.len(),
        if written.len() == 1 { "task" } else { "tasks" },
        if written.len() == 1 {
            "its key"
        } else {
            "their keys"
        },
        written
            .iter()
            .map(|task| format!("{} ({})", task.reference, task.items.join(", ")))
            .collect::<Vec<_>>()
            .join("; ")
    );
    let bare = super::schedule::checks_alone(
        conn,
        view,
        target,
        since,
        now_ms,
        just_checks_asked(conn, since),
    )
    .into_iter()
    .filter(|item| !covered.contains(item))
    .collect::<Vec<_>>();
    if !bare.is_empty() {
        text.push_str(&format!(
            " Due to ask on {} with no task written: {}.",
            if bare.len() == 1 {
                "its own"
            } else {
                "their own"
            },
            bare.join(", ")
        ));
    }
    text
}

pub(crate) const OWN_IDS: &str = "No course map yet: name each item by a short id of your own for the idea, such as variance-definition, and use the same id every time. The record cannot tell two ids apart, so an id first named in a reply that explains, works or hints at another counts as practice that day, not a pass.";

pub(crate) fn turn_facts(
    conn: &Connection,
    view: Option<&RecordView>,
    thread: &str,
    now_ms: i64,
    checks_only: bool,
) -> Vec<(&'static str, String)> {
    let since = sitting_start(conn, now_ms);
    let mut facts = Vec::new();
    if let Some(task) = open_task(conn, thread) {
        let line = if task.chars().count() > OPEN_TASK_CHARS {
            format!(
                " Open task: {} (cut short; the turn's result gives it whole).",
                clip(&task, OPEN_TASK_CHARS)
            )
        } else {
            format!(" Open task: {task}.")
        };
        facts.push(("the open task", line));
    }
    let only = answers_only(conn, since);
    if only {
        facts.push(("answers only", " Answers only: on.".into()));
    }
    let target: Option<String> = conn
        .query_row(
            "SELECT target FROM turns ORDER BY (thread = ?1) DESC, turn_no DESC LIMIT 1",
            [thread],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten()
        .flatten();
    facts.extend(
        super::schedule::due_fact(conn, view, target.as_deref(), since, now_ms, checks_only)
            .map(|fact| ("the checks due", fact)),
    );
    if !only {
        let quiet = rows(
            conn,
            "SELECT EXISTS(SELECT 1 FROM tasks k WHERE k.turn_no = t.turn_no)
               FROM turns t WHERE t.thread = ?1 AND t.at_ms >= ?2 ORDER BY t.turn_no DESC",
            params![thread, since],
            |r| r.get::<_, bool>(0),
        )
        .into_iter()
        .take_while(|set| !set)
        .count();
        if quiet >= 3 {
            facts.push((
                "the replies that set no task",
                format!(" Your last {quiet} replies set no task."),
            ));
        }
    }
    let in_hand: Option<(i64, i64)> = conn
        .query_row(
            "WITH open AS (SELECT item FROM task_items WHERE task_no =
                 (SELECT k.task_no FROM tasks k WHERE k.closed_turn IS NULL
                     AND (k.thread = ?2 OR NOT EXISTS(SELECT 1 FROM tasks m WHERE m.thread = ?2))
                   ORDER BY k.task_no DESC LIMIT 1))
             SELECT min(t.at_ms), count(*) FROM turns t
              WHERE t.at_ms >= ?1 AND (
                    EXISTS(SELECT 1 FROM touches x WHERE x.turn_no = t.turn_no AND x.item IN open)
                 OR EXISTS(SELECT 1 FROM answers a JOIN answer_items i ON i.answer_no = a.answer_no
                            WHERE a.turn_no = t.turn_no AND i.item IN open)
                 OR EXISTS(SELECT 1 FROM tasks k JOIN task_items i ON i.task_no = k.task_no
                            WHERE k.turn_no = t.turn_no AND i.item IN open))",
            params![since, thread],
            |r| {
                Ok(r.get::<_, Option<i64>>(0)?
                    .map(|first| (first, r.get::<_, i64>(1).unwrap_or(0))))
            },
        )
        .optional()
        .ok()
        .flatten()
        .flatten();
    if let Some((first, turns)) = in_hand {
        facts.push((
            "the minutes on the open task",
            format!(
                " On the open task's items this sitting: {} min over {turns} {}.",
                (now_ms - first).max(0) / 60_000,
                if turns == 1 { "turn" } else { "turns" }
            ),
        ));
    }
    facts
}

pub(crate) fn state_lines(
    conn: &Connection,
    view: Option<&RecordView>,
    thread: Option<&str>,
    target: Option<&str>,
    now_ms: i64,
    schedule: Option<bool>,
) -> Vec<String> {
    let since = sitting_start(conn, now_ms);
    let mut lines = Vec::new();
    lines.extend(target_line(view, target, now_ms));
    if view.is_none_or(|v| v.items.is_empty()) {
        lines.push(OWN_IDS.into());
    }
    lines.extend(opening_lines(conn, since));
    if let Some(task) = open_task_with(conn, view, thread) {
        lines.push(format!("Open task: {task}."));
    }
    if answers_only(conn, since) {
        lines.push("Answers only: on, until this sitting ends.".into());
    }
    let turns: i64 = conn
        .query_row(
            "SELECT count(*) FROM turns WHERE at_ms >= ?1",
            [since],
            |r| r.get(0),
        )
        .unwrap_or(0);
    if turns > 0 {
        lines.push(format!(
            "This sitting: {turns} {} since {}.",
            if turns == 1 { "turn" } else { "turns" },
            clock(since)
        ));
        let worked = rows(
            conn,
            "SELECT item FROM (
               SELECT x.item AS item, t.at_ms AS at FROM touches x JOIN turns t ON t.turn_no = x.turn_no WHERE t.at_ms >= ?1
               UNION ALL SELECT i.item, t.at_ms FROM answer_items i JOIN answers a ON a.answer_no = i.answer_no JOIN turns t ON t.turn_no = a.turn_no WHERE t.at_ms >= ?1
               UNION ALL SELECT i.item, t.at_ms FROM task_items i JOIN tasks k ON k.task_no = i.task_no JOIN turns t ON t.turn_no = k.turn_no WHERE t.at_ms >= ?1)
             GROUP BY item ORDER BY max(at) DESC LIMIT ?2",
            params![since, LISTED as i64],
            |r| r.get::<_, String>(0),
        );
        for item in worked {
            let facts = known(view, &item, phrase(conn, &item, now_ms));
            lines.push(format!("- {item}: {facts}"));
        }
    }
    if let Some(checks_only) = schedule {
        lines.extend(super::schedule::sitting_lines(
            conn,
            view,
            target,
            since,
            now_ms,
            checks_only,
        ));
    }
    lines.extend(latest_misses(conn, view, now_ms));
    let aside = rows(
        conn,
        "SELECT c.item FROM choices c
          WHERE c.choice = 'set_aside'
            AND c.choice_no = (SELECT max(choice_no) FROM choices d WHERE d.item = c.item)
            AND NOT EXISTS(SELECT 1 FROM answer_items i JOIN answers a ON a.answer_no = i.answer_no
                            WHERE i.item = c.item AND a.at_ms > c.at_ms AND coalesce(a.guess, 0) = 0)
          ORDER BY c.choice_no DESC LIMIT ?1",
        [LISTED as i64],
        |r| r.get::<_, String>(0),
    );
    if !aside.is_empty() {
        lines.push(format!("Set aside, to come back to: {}.", aside.join(", ")));
    }
    lines.extend(cut_with_no_test_named(conn, view, target));
    lines
}

fn cut_with_no_test_named(
    conn: &Connection,
    view: Option<&RecordView>,
    target: Option<&str>,
) -> Vec<String> {
    let Some(found) = target.and_then(|slug| view?.targets.iter().find(|t| t.slug == slug)) else {
        return Vec::new();
    };
    let on_map = |item: &str| view.is_some_and(|v| v.items.contains_key(item));
    let cuts: Vec<String> = rows(
        conn,
        "SELECT c.item, c.holds FROM choices c
          WHERE c.choice = 'cut' AND c.target IS NULL
            AND c.choice_no = (SELECT max(choice_no) FROM choices d WHERE d.item = c.item)
          ORDER BY c.choice_no DESC",
        [],
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?)),
    )
    .into_iter()
    .filter(|(item, _)| !found.cut.contains(item))
    .filter(|(item, _)| found.scope.is_empty() || found.scope.contains(item) || !on_map(item))
    .take(LISTED)
    .map(|(item, holds)| {
        let name = match view.and_then(|v| v.items.get(&item)) {
            Some(title) => format!("{item} ({title})"),
            None => item,
        };
        match holds {
            Some(holds) => format!(
                "- {name}: cut with no test named, keeps: {}",
                clip(&holds, 80)
            ),
            None => format!("- {name}: cut with no test named"),
        }
    })
    .collect();
    if cuts.is_empty() {
        return cuts;
    }
    let mut lines = vec![format!(
        "Cut in a lesson that named no test, so still on the list for {}: ask the learner whether each cut holds for this test too, and if it does, send leave cut for it.",
        found.label
    )];
    lines.extend(cuts);
    lines
}

fn exam_wrapper(
    conn: &Connection,
    view: Option<&RecordView>,
    committed: &Committed,
    request: &super::turn::TurnRequest,
) -> Option<Value> {
    let test = request
        .answers
        .iter()
        .find(|answer| answer.kind == super::turn::AnswerKind::Test)
        .map(|answer| answer.test.clone().unwrap_or_default())?;
    let (first, lost, gaps, slips): (i64, i64, i64, i64) = conn
        .query_row(
            "SELECT coalesce(min(t.at_ms), 0),
                    coalesce(sum(m.mark <> 'right'), 0),
                    coalesce(sum(m.mark <> 'right' AND coalesce(m.error, 'gap') = 'gap'), 0),
                    coalesce(sum(m.mark <> 'right' AND m.error = 'slip'), 0)
               FROM marks m JOIN answers a ON a.answer_no = m.answer_no JOIN turns t ON t.turn_no = a.turn_no
              WHERE a.kind = 'test' AND coalesce(a.test, '') = ?1",
            [&test],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .ok()?;
    let ruled = committed
        .target
        .as_deref()
        .and_then(|slug| view.and_then(|v| v.targets.iter().find(|t| t.slug == slug)))
        .and_then(|target| target.rule_at)
        .is_some_and(|at| at >= first);
    if lost == 0 || ruled {
        return None;
    }
    Some(json!({
        "lost": format!("{lost} parts not right on this test so far: {gaps} recorded as gaps, {slips} as slips."),
        "steps": WRAPPER,
        "note": "Once every mark of this test is in, take about ten minutes over these three steps, one question at a time, before anything new is set. The learner may decline.",
    }))
}

pub(crate) fn result(
    conn: &Connection,
    view: Option<&RecordView>,
    committed: &Committed,
    request: &super::turn::TurnRequest,
    now_ms: i64,
) -> Value {
    let since = sitting_start(conn, now_ms);
    let mut out = json!({"turn": committed.turn_id});
    if committed.amended {
        out["amended"] = json!(super::turn::AMENDED);
    }
    let mut named = Vec::new();
    if !committed.answers.is_empty() {
        let several = committed.answers.len() > 1;
        let mut recorded = Vec::new();
        for answer in &committed.answers {
            let head = match answer.question.as_deref().filter(|_| several) {
                Some(question) => format!("{question}: "),
                None => String::new(),
            };
            let sure = answer
                .confidence
                .map(|c| format!(" ({})", wire(&c)))
                .unwrap_or_default();
            for (item, mark, outcome, error) in &answer.marks {
                let kind = if outcome.outcome == "missed" {
                    kind_words(*error)
                } else {
                    ""
                };
                recorded.push(format!(
                    "{head}{item} {}{sure}: {}, {}{kind}",
                    wire::<Mark>(mark),
                    outcome_words(outcome.outcome),
                    outcome.why
                ));
                named.push(item.clone());
            }
        }
        out["recorded"] = json!(recorded);
        if several {
            out["answers"] = json!(
                committed
                    .answers
                    .iter()
                    .map(|a| json!({"ref": a.question, "answer": a.id}))
                    .collect::<Vec<_>>()
            );
        } else {
            out["answer"] = json!(committed.answers[0].id);
        }
    }
    if let Some(reply) = &request.reply {
        for list in [
            reply.explained.as_deref().unwrap_or_default(),
            &reply.hinted,
            &reply.worked,
            &reply.read,
        ] {
            named.extend(list.iter().cloned());
        }
        if let Some(task) = &reply.task {
            named.extend(task.items.iter().cloned());
        }
    }
    if !committed.corrected.is_empty() {
        out["corrected"] = json!(
            committed
                .corrected
                .iter()
                .map(|c| {
                    let kind = if c.outcome.outcome == "missed" {
                        kind_words(c.error)
                    } else {
                        ""
                    };
                    format!(
                        "{} in {} now {}: {}, {}{kind}",
                        c.item,
                        c.answer,
                        wire::<Mark>(&c.mark),
                        outcome_words(c.outcome.outcome),
                        c.outcome.why
                    )
                })
                .collect::<Vec<_>>()
        );
        named.extend(committed.corrected.iter().map(|c| c.item.clone()));
    }
    if !committed.disputed.is_empty() {
        out["disputed"] = json!({
            "marks": committed
                .disputed
                .iter()
                .map(|d| match &d.note {
                    Some(note) => format!(
                        "{} in {}: marked {}, note: {}",
                        d.item,
                        d.answer,
                        d.mark,
                        clip(note, 200)
                    ),
                    None => format!("{} in {}: marked {}", d.item, d.answer, d.mark),
                })
                .collect::<Vec<_>>(),
            "note": DISPUTED,
        });
        named.extend(committed.disputed.iter().map(|d| d.item.clone()));
    }
    let sure_and_wrong: Vec<&str> = committed
        .answers
        .iter()
        .filter(|answer| answer.confidence == Some(super::turn::Sureness::Sure) && !answer.guess)
        .flat_map(|answer| answer.marks.iter())
        .filter(|(_, mark, _, error)| {
            *mark != Mark::Right && *error != Some(super::turn::ErrorKind::Slip)
        })
        .map(|(item, _, _, _)| item.as_str())
        .collect();
    if !sure_and_wrong.is_empty() {
        out["hypercorrection"] = json!(sure_and_wrong);
    }
    if let Some(wrapper) = exam_wrapper(conn, view, committed, request) {
        out["exam_wrapper"] = wrapper;
    }
    if let Some(task) = open_task_with(conn, view, Some(&committed.thread)) {
        out["open_task"] = json!(task);
    }
    let found = committed
        .target
        .as_deref()
        .and_then(|slug| view.and_then(|v| v.targets.iter().find(|t| t.slug == slug)));
    let schedule = super::schedule::compute_in(conn, view, found, since, now_ms);
    let set_now: Vec<&String> = request
        .reply
        .iter()
        .filter_map(|reply| reply.task.as_ref())
        .flat_map(|task| task.items.iter())
        .chain(
            request
                .opening
                .iter()
                .flat_map(|opening| opening.items.iter()),
        )
        .collect();
    let missed_now: Vec<&String> = committed
        .answers
        .iter()
        .flat_map(|answer| answer.marks.iter())
        .filter(|(_, _, outcome, error)| {
            outcome.outcome == "missed" && *error != Some(super::turn::ErrorKind::Slip)
        })
        .map(|(item, _, _, _)| item)
        .collect();
    let mut at_risk = BTreeSet::new();
    let risks: Vec<String> = set_now
        .into_iter()
        .chain(
            missed_now
                .into_iter()
                .flat_map(|item| view.and_then(|v| v.used_by.get(item)).into_iter().flatten()),
        )
        .filter(|item| at_risk.insert((*item).clone()))
        .filter_map(|item| {
            let plan = schedule.items.get(item);
            let missed = match plan {
                Some(plan) => plan.foundation_risk.clone(),
                None => super::schedule::missed_under_now(conn, view, item, now_ms),
            };
            (!missed.is_empty())
                .then(|| format!("{item} {}", super::schedule::rests_on_words(view, &missed)))
        })
        .take(LISTED)
        .collect();
    if !risks.is_empty() {
        out["foundation_risk"] = json!(risks);
    }
    let mut seen = BTreeSet::new();
    let mut items = serde_json::Map::new();
    for item in named.into_iter().filter(|i| seen.insert(i.clone())).take(4) {
        let mut text = phrase(conn, &item, now_ms);
        if let Some(status) = schedule
            .items
            .get(&item)
            .and_then(|plan| super::schedule::status(plan, schedule.today))
        {
            text = format!("{text}; {status}");
        }
        if let Some(sitting) = this_sitting(conn, &item, since) {
            text = format!("{text}; {sitting}");
        }
        let text = known(view, &item, text);
        items.insert(item, json!(text));
    }
    if !items.is_empty() {
        out["items"] = Value::Object(items);
    }
    if answers_only(conn, since) {
        out["answers_only"] = json!(true);
    }
    if request.end_sitting {
        let tomorrow = schedule.today + chrono::Duration::days(1);
        let due: Vec<String> = schedule
            .items
            .values()
            .filter(|p| p.on_list() && p.due.is_some_and(|d| d <= tomorrow))
            .map(|p| p.item.clone())
            .take(12)
            .collect();
        let mut text = "Sitting ended.".to_owned();
        if !due.is_empty() {
            text.push_str(&format!(
                " Due at the next sitting: {}. It lists them when it begins.",
                due.join(", ")
            ));
        }
        out["sitting_ended"] = json!(text);
    }
    if !request.opening.is_empty() {
        out["opening"] = json!(opening_fact(
            conn,
            view,
            committed.target.as_deref(),
            since,
            now_ms
        ));
    }
    if let Some(task) = request.reply.as_ref().and_then(|reply| reply.task.as_ref())
        && let Some(written) = written_openings(conn, since)
            .into_iter()
            .find(|written| written.reference == task.reference.trim())
    {
        out["written"] = json!({
            "ref": written.reference,
            "task": written.text,
            "key": written.key,
            "note": format!(
                "Written at {}, before it was posed. Pose it in these words and mark the answer against this key.",
                clock(written.at_ms)
            ),
        });
    }
    if committed.reported {
        out["learner"] = json!("no hook captured this message; it is kept as you reported it");
    }
    if !committed.warnings.is_empty() {
        out["warnings"] = json!(committed.warnings);
    }
    let in_sitting: i64 = conn
        .query_row(
            "SELECT count(*) FROM turns WHERE at_ms >= ?1",
            [since],
            |r| r.get(0),
        )
        .unwrap_or(0);
    let just_checks = request.just_checks;
    if just_checks {
        out["checks"] = json!(super::schedule::sitting_lines(
            conn,
            view,
            committed.target.as_deref(),
            since,
            now_ms,
            true,
        ));
    }
    if !committed.amended && (committed.first || in_sitting <= 1) {
        out["state"] = json!(state_lines(
            conn,
            view,
            Some(&committed.thread),
            committed.target.as_deref(),
            now_ms,
            (!just_checks).then_some(false),
        ));
    }
    out
}
