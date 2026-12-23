use std::collections::BTreeSet;

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

use super::turn::{Committed, Mark, wire};
use crate::course_map::RecordView;

pub(crate) const SITTING_GAP_MS: i64 = 3 * 60 * 60 * 1000;
const LISTED: usize = 6;
const MISSES: usize = 20;
const OPEN_TASK_CHARS: usize = 200;
const WRAPPER: [&str; 3] = [
    "1. Ask how they prepared: what they did, for how long, and how much of it was answering from a blank page.",
    "2. Go through each lost mark with them and sort it: a gap (could not do it), recognised but not recalled (knew it on sight, could not produce it), or a slip (could do it, did it wrong).",
    "3. Have them state one rule for next time, aimed at the largest kind, as \"If <situation>, then I <action>\". Save their words with course_map write, facts.study_rule, on this target; the next plan is built on it.",
];
pub(crate) const DISPUTED: &str = "The learner disputes these marks. Look again at what they sent, attachments included, and at your key. Send correct for a mark that was wrong; where it stands, say why in a line or two.";

pub(super) fn rows<T>(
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

pub(crate) fn when(ms: i64, now_ms: i64) -> String {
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
    note: Option<(String, bool)>,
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
            "SELECT n.text, coalesce(m.mark = 'right' AND a.help = 'none', 0)
               FROM notes n JOIN answers a ON a.answer_no = n.answer_no
               LEFT JOIN marks m ON m.answer_no = n.answer_no AND m.item = n.item
              WHERE n.item IN (SELECT value FROM json_each(?1)) ORDER BY a.answer_no DESC LIMIT 1",
            [&named],
            |r| Ok((r.get(0)?, r.get(1)?)),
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
            0 => "no pass".to_owned(),
            1 => "1 pass".to_owned(),
            n => format!("{n} passes"),
        };
        parts.push(format!("{answers}, {passes}"));
        if record.practised > 0 {
            parts.push(format!("{} counted as practice", record.practised));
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
    if let Some((note, right)) = &record.note {
        let head = if *right {
            "last note, on a right answer"
        } else {
            "last note"
        };
        parts.push(format!("{head}: {}", clip(note, 120)))
    }
    parts.join("; ")
}

pub(crate) fn open_task(conn: &Connection, thread: &str) -> Option<String> {
    open_task_with(conn, None, Some(thread))
}

const WATCHED: usize = 3;

fn steps_to_watch(
    conn: &Connection,
    view: Option<&RecordView>,
    thread: &str,
    now_ms: i64,
) -> Option<String> {
    let (task, _, _) = open_task_row(conn, Some(thread))?;
    let items = task_items(conn, task);
    let watched = super::schedule::unsure_under_now(conn, view, &items, now_ms)
        .into_iter()
        .map(|one| one.item)
        .filter(|item| !items.contains(item))
        .take(WATCHED)
        .collect::<Vec<_>>();
    (!watched.is_empty()).then(|| {
        format!(
            " It rests on {}, still unsure: if the answer does that step, say in noticed, with in_answer, how it went, right or not.",
            watched.join(", ")
        )
    })
}

fn known(view: Option<&RecordView>, item: &str, text: String) -> String {
    match view.and_then(|v| v.knowledge(item)) {
        Some(kind) => format!("{kind}; {text}"),
        None => text,
    }
}

pub(super) fn open_task_row(
    conn: &Connection,
    thread: Option<&str>,
) -> Option<(i64, String, String)> {
    conn.query_row(
        &format!(
            "SELECT task_no, ref, posed FROM tasks k WHERE k.closed_turn IS NULL
                AND (?1 IS NULL OR {})
              ORDER BY k.task_no DESC LIMIT 1",
            super::turn::tasks_of("?1", "")
        ),
        [thread],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )
    .optional()
    .ok()
    .flatten()
}

pub(super) fn task_items(conn: &Connection, task: i64) -> Vec<String> {
    rows(
        conn,
        "SELECT item FROM task_items WHERE task_no = ?1 ORDER BY item",
        [task],
        |r| r.get(0),
    )
}

fn open_task_with(
    conn: &Connection,
    view: Option<&RecordView>,
    thread: Option<&str>,
) -> Option<String> {
    let (task_no, reference, posed) = open_task_row(conn, thread)?;
    let items = task_items(conn, task_no);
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

fn decided(mark: Mark, outcome: &super::turn::Outcome) -> String {
    let why = outcome.why.as_str();
    match outcome.outcome {
        "pass" => format!("a pass, {why}"),
        "practised" => format!("practised, not a pass, {why}"),
        "helped" => format!("helped, not a pass, {why}"),
        "missed" => why
            .strip_prefix(&wire(&mark))
            .map_or(why, |kind| kind.trim_start_matches(", "))
            .to_owned(),
        _ => why.to_owned(),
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
    Some(line)
}

pub(crate) struct Written {
    pub(crate) reference: String,
    pub(crate) items: Vec<String>,
    pub(crate) text: String,
    pub(crate) key: String,
    pub(crate) posed: bool,
}

pub(crate) fn written_openings(conn: &Connection, since: i64) -> Vec<Written> {
    rows(
        conn,
        "SELECT o.ref, o.items_json, o.text, o.key,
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
                posed: r.get(4)?,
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

fn unwritten_checks(
    conn: &Connection,
    view: Option<&RecordView>,
    target: Option<&str>,
    since: i64,
    now_ms: i64,
) -> Option<String> {
    let covered: BTreeSet<String> = written_openings(conn, since)
        .into_iter()
        .flat_map(|task| task.items)
        .collect();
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
    (!bare.is_empty()).then(|| {
        format!(
            "Due to ask on {} with no task written: {}.",
            if bare.len() == 1 {
                "its own"
            } else {
                "their own"
            },
            bare.join(", ")
        )
    })
}

pub(crate) const OWN_IDS: &str = "No course map yet: name each item by a short id of your own for the idea, such as variance-definition, and use the same id every time. The record cannot tell two ids apart, so an id first named in a reply that explains, works or hints at another counts as practice that day, not a pass.";

pub(crate) fn standing_line(conn: Option<&Connection>) -> Option<String> {
    super::standing::line(conn, usize::MAX)
}

const FACTS_BYTES: usize = 1_150;

pub(crate) fn requests_fact(
    conn: Option<&Connection>,
    before: &[(&'static str, String)],
    after: &[(&'static str, String)],
) -> Option<(&'static str, String)> {
    let bytes = |facts: &[(_, String)]| facts.iter().map(|(_, fact)| fact.len()).sum::<usize>();
    let room = FACTS_BYTES.saturating_sub(bytes(before) + bytes(after) + 1);
    let most = super::standing::MESSAGE_BYTES.saturating_sub(bytes(before));
    super::standing::line(conn, room.min(most))
        .map(|line| ("standing requests", format!(" {line}")))
}

pub(crate) fn with_standing(conn: Option<&Connection>, brief: &str) -> String {
    match standing_line(conn) {
        Some(line) => format!("{brief}\n\n{line}"),
        None => brief.to_owned(),
    }
}

pub(crate) fn turn_facts(
    conn: &Connection,
    view: Option<&RecordView>,
    thread: &str,
    now_ms: i64,
    checks_only: bool,
) -> Vec<(&'static str, String)> {
    let since = sitting_start(conn, now_ms);
    let mut facts = Vec::new();
    let target = super::schedule::current_target(conn, view, Some(thread), now_ms);
    let (drawn, how) = super::lots::fact(conn, view, target.as_deref(), now_ms).unzip();
    let first: Vec<(&'static str, String)> = drawn
        .map(|fact| ("the question drawn by lot", fact))
        .into_iter()
        .chain(super::lots::mark_fact(conn, view, now_ms).map(|fact| ("the mark to ask for", fact)))
        .collect();
    facts.extend(how.map(|fact| ("how to set the drawn question", fact)));
    let open = open_task_row(conn, Some(thread)).map_or_else(Vec::new, |(task, reference, _)| {
        let mut open = task_items(conn, task);
        open.push(reference);
        open
    });
    facts.extend(
        super::schedule::next_fact(
            conn,
            view,
            target.as_deref(),
            since,
            now_ms,
            checks_only,
            &open,
        )
        .map(|fact| ("what is next in line", fact)),
    );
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
    facts.extend(
        steps_to_watch(conn, view, thread, now_ms).map(|line| ("the steps to watch", line)),
    );
    facts.extend(super::strikes::news(conn, thread).map(|line| ("the struck marks", line)));
    if answers_only(conn, since) {
        facts.push(("answers only", " Answers only: on.".into()));
    }
    let requests = requests_fact(Some(conn), &first, &facts);
    first.into_iter().chain(requests).chain(facts).collect()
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
    let (requests, older_requests) = super::standing::opening(conn);
    let mut lines = Vec::new();
    lines.extend(requests);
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
    if !worked.is_empty() {
        lines.push("Worked on this sitting, latest first:".into());
    }
    for item in worked {
        let facts = known(view, &item, phrase(conn, &item, now_ms));
        lines.push(format!("- {item}: {facts}"));
    }
    let said = |fact: String| fact.trim().to_owned();
    lines.extend(super::lots::mark_fact(conn, view, now_ms).map(said));
    if schedule.is_some() {
        lines.extend(
            super::lots::fact(conn, view, target, now_ms).map(|(drawn, how)| said(drawn + &how)),
        );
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
    lines.extend(older_requests);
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

fn tell_learner(committed: &Committed) -> Option<String> {
    let paper = committed.answers.len() > 1;
    let only_the_source =
        |mut marks: Box<dyn Iterator<Item = (Mark, &super::turn::Outcome)> + '_>| {
            let mut found = false;
            marks.all(|(mark, outcome)| {
                found |= outcome.if_from_memory && (paper || !outcome.first_met);
                mark == Mark::Right && outcome.outcome != "pass"
            }) && found
        };
    let corrected: BTreeSet<&str> = committed
        .corrected
        .iter()
        .map(|c| c.answer.as_str())
        .collect();
    let mut names = Vec::new();
    for answer in &committed.answers {
        if only_the_source(Box::new(answer.marks.iter().map(|(_, m, o, _)| (*m, o)))) {
            names.push(answer.question.clone().unwrap_or_else(|| {
                let items: Vec<&str> = answer
                    .marks
                    .iter()
                    .map(|(item, ..)| item.as_str())
                    .collect();
                items.join(", ")
            }));
        }
    }
    for id in &corrected {
        let items = || committed.corrected.iter().filter(|c| c.answer == *id);
        if only_the_source(Box::new(items().map(|c| (c.mark, &c.outcome)))) {
            names.push(
                items()
                    .map(|c| c.item.as_str())
                    .collect::<Vec<_>>()
                    .join(", "),
            );
        }
    }
    let sentence = super::turn::IF_FROM_MEMORY;
    match names.len() {
        0 => None,
        _ if committed.answers.len() + corrected.len() == 1 => Some(sentence.to_owned()),
        _ => Some(format!("{}: {sentence}", names.join(", "))),
    }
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
            for (item, mark, outcome, _) in &answer.marks {
                recorded.push(format!(
                    "{head}{item} {}{sure}: {}",
                    wire::<Mark>(mark),
                    decided(*mark, outcome)
                ));
                named.push(item.clone());
            }
        }
        if let Some(line) = recorded
            .iter_mut()
            .find(|line| line.ends_with(super::turn::SOURCE_NOT_SAID))
        {
            line.push_str("; if the learner says it was, send correct with source closed");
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
        named.extend(reply.explained_items());
        for list in [&reply.hinted, &reply.worked, &reply.read] {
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
                    format!(
                        "{} in {} now {}: {}",
                        c.item,
                        c.answer,
                        wire::<Mark>(&c.mark),
                        decided(c.mark, &c.outcome)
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
    if let Some(words) = tell_learner(committed) {
        out["tell_learner"] = json!(words);
    }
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
            let unsure = match plan {
                Some(plan) => plan.foundation_risk.clone(),
                None => super::schedule::unsure_under_now(
                    conn,
                    view,
                    std::slice::from_ref(item),
                    now_ms,
                ),
            };
            (!unsure.is_empty())
                .then(|| format!("{item} {}", super::schedule::rests_on_words(view, &unsure)))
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
            .and_then(|plan| schedule.status(plan))
        {
            text = format!("{text}; {status}");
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
    if !request.opening.is_empty()
        && let Some(words) =
            unwritten_checks(conn, view, committed.target.as_deref(), since, now_ms)
    {
        out["opening"] = json!(words);
    }
    if let Some(task) = request.reply.as_ref().and_then(|reply| reply.task.as_ref())
        && let Some((reference, text, key)) = committed.task.and_then(|task_no| {
            conn.query_row(
                "SELECT o.ref, o.text, o.key FROM task_openings l JOIN openings o ON o.opening_no = l.opening_no
                  WHERE l.task_no = ?1 AND lower(trim(o.ref)) = lower(?2)
                  ORDER BY o.opening_no DESC LIMIT 1",
                rusqlite::params![task_no, task.reference.trim()],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)),
            )
            .optional()
            .ok()
            .flatten()
        })
    {
        out["written"] = json!({
            "ref": reference,
            "task": text,
            "key": key,
            "note": "Pose it in these words and mark the answer against this key.",
        });
    }
    if !committed.standing.is_empty() {
        out["standing"] = json!(committed.standing);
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
