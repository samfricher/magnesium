use std::collections::{BTreeMap, BTreeSet};

use rusqlite::Connection;
use serde_json::{Value, json};

use super::turn::{Committed, PLANNER_BRIEF_BYTES, TurnRequest};
use crate::course_map::{Plan, PlanFacts};
use crate::workspace::Workspace;

const NAMED: usize = 8;
const CUTS_NAMED: usize = 5;
const CUT_CHARS: usize = 200;
const IDLE_GAP_MS: i64 = 90 * 60 * 1000;
const TIMES_OVER: i64 = 2;
const MINUTE_MS: i64 = 60_000;
const REPLAN_BY_WINDOW: &str = "The window runs this by itself, and no report comes to you. Once the plan is written, your next turn's result gives its order and any cut to ask the learner about.";
const REPLAN_BY_TUTOR: &str = "Start the magnesium:planner agent with this brief, then close. Say that the plan takes a few minutes with this window open. When its report comes, answer in one line and ask nothing: the next sitting opens with the new order and any cut to ask about.";

#[derive(Clone, Debug, Default)]
pub(crate) struct PlanEvidence {
    pub(crate) latest: BTreeMap<String, (bool, i64)>,
    pub(crate) marked: BTreeMap<String, i64>,
    pub(crate) answered: BTreeMap<String, i64>,
}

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

pub(crate) fn read(conn: &Connection, without_turn: Option<i64>) -> PlanEvidence {
    let mut evidence = PlanEvidence::default();
    let moves = super::state::Moves::load(conn);
    let skip = without_turn.unwrap_or(-1);
    for (item, mark, outcome, at, help, error) in rows(
        conn,
        "SELECT m.item, m.mark, m.outcome, a.at_ms, a.help, m.error
           FROM marks m JOIN answers a ON a.answer_no = m.answer_no
          WHERE a.turn_no <> ?1
          ORDER BY a.at_ms, a.answer_no",
        [skip],
        |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, Option<String>>(5)?,
            ))
        },
    ) {
        let item = moves.home(&item);
        evidence.marked.insert(item.clone(), at);
        let slip = mark != "right" && help == "none" && error.as_deref() == Some("slip");
        let pass = match outcome.as_str() {
            "pass" => Some(true),
            "missed" | "test" if slip => None,
            "helped" | "missed" => Some(false),
            "test" => Some(mark == "right"),
            _ => None,
        };
        if let Some(pass) = pass {
            evidence.latest.insert(item, (pass, at));
        }
    }
    for (reference, at) in rows(
        conn,
        "SELECT k.ref, max(a.at_ms) FROM answers a JOIN tasks k ON k.task_no = a.task_no
          WHERE a.turn_no <> ?1 GROUP BY k.ref
         UNION ALL
         SELECT a.ref, max(a.at_ms) FROM answers a
          WHERE a.ref IS NOT NULL AND a.turn_no <> ?1 GROUP BY a.ref",
        [skip],
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)),
    ) {
        let slot = evidence
            .answered
            .entry(moves.home(&reference))
            .or_insert(at);
        *slot = (*slot).max(at);
    }
    evidence
}

fn named(facts: &PlanFacts, ids: &[String]) -> String {
    let mut names = ids
        .iter()
        .take(NAMED)
        .map(|id| facts.named(id))
        .collect::<Vec<_>>();
    if ids.len() > NAMED {
        names.push(format!("and {} more", ids.len() - NAMED));
    }
    names.join(", ")
}

fn lines_for(facts: &PlanFacts) -> Vec<String> {
    let mut lines = Vec::new();
    match facts.next {
        Some(n) if !facts.left.is_empty() => lines.push(format!(
            "Block {n}'s tasks left, in order: {}.",
            named(facts, &facts.left)
        )),
        Some(_) => {}
        None => lines
            .push("Every task the plan set has been answered or skipped on evidence.".to_owned()),
    }
    if !facts.skipped.is_empty() {
        let mut line = format!(
            "Skipped on evidence: {}. Every item each one asks has a blank-page pass since it was planned, so the plan does not set it.",
            named(facts, &facts.skipped)
        );
        if !facts.broke.is_empty() {
            line.push_str(&format!(
                " The minutes go to what broke since the plan was written: {}.",
                named(facts, &facts.broke)
            ));
        }
        lines.push(line);
    }
    lines.extend(cuts_line(&facts.not_agreed));
    lines
}

fn cuts_line(reasons: &[String]) -> Option<String> {
    let mut named = reasons
        .iter()
        .take(CUTS_NAMED)
        .map(|reason| {
            let reason = reason.trim().trim_end_matches('.');
            match reason.char_indices().nth(CUT_CHARS) {
                Some((end, _)) => format!("{}…", reason[..end].trim_end()),
                None => reason.to_owned(),
            }
        })
        .collect::<Vec<_>>();
    if reasons.len() > CUTS_NAMED {
        named.push(format!("and {} more", reasons.len() - CUTS_NAMED));
    }
    (!named.is_empty()).then(|| {
        format!(
            "Left out of the plan, and the learner has not agreed to it: {}. With no task open, ask them about it once, by topic. On a yes, send course_map the cut's ref with state \"confirm\"; on a no, send it with state \"in\".",
            named.join("; ")
        )
    })
}

fn written_since_last_turn(conn: &Connection, committed: &Committed, facts: &PlanFacts) -> bool {
    let before: Option<i64> = conn
        .query_row(
            "SELECT max(at_ms) FROM turns WHERE thread = ?1 AND turn_no < ?2",
            rusqlite::params![committed.thread, committed.turn_no],
            |r| r.get(0),
        )
        .ok()
        .flatten();
    before
        .zip(facts.written_ms)
        .is_some_and(|(before, written)| written > before)
}

pub(crate) fn sitting_lines(
    workspace: &Workspace,
    conn: &Connection,
    target: Option<&str>,
) -> Vec<String> {
    let Some(slug) = target else {
        return Vec::new();
    };
    let Some(plan) = Plan::load(workspace) else {
        return Vec::new();
    };
    plan.facts(slug, &read(conn, None))
        .map(|facts| lines_for(&facts))
        .unwrap_or_default()
}

struct Worked {
    answered: BTreeMap<i64, BTreeSet<String>>,
    set: BTreeMap<i64, BTreeSet<String>>,
    open: BTreeSet<String>,
}

fn worked(conn: &Connection, since_ms: i64) -> Worked {
    let mut found = Worked {
        answered: BTreeMap::new(),
        set: BTreeMap::new(),
        open: BTreeSet::new(),
    };
    found.open.extend(rows(
        conn,
        "WITH last AS (SELECT k.task_no, k.ref FROM tasks k JOIN turns t ON t.turn_no = k.turn_no
                        WHERE t.at_ms < ?1 ORDER BY t.at_ms DESC, k.task_no DESC LIMIT 1)
         SELECT ref FROM last
         UNION SELECT i.item FROM task_items i JOIN last ON last.task_no = i.task_no",
        [since_ms],
        |r| r.get::<_, String>(0),
    ));
    for (turn, item) in rows(
        conn,
        "SELECT a.turn_no, i.item FROM answers a JOIN answer_items i ON i.answer_no = a.answer_no
           JOIN turns t ON t.turn_no = a.turn_no
          WHERE t.at_ms >= ?1
         UNION SELECT a.turn_no, k.ref FROM answers a JOIN tasks k ON k.task_no = a.task_no
           JOIN turns t ON t.turn_no = a.turn_no
          WHERE t.at_ms >= ?1
         UNION SELECT x.turn_no, x.item FROM touches x JOIN turns t ON t.turn_no = x.turn_no
          WHERE t.at_ms >= ?1",
        [since_ms],
        |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
    ) {
        found.answered.entry(turn).or_default().insert(item);
    }
    for (turn, item) in rows(
        conn,
        "SELECT k.turn_no, k.ref FROM tasks k JOIN turns t ON t.turn_no = k.turn_no
          WHERE t.at_ms >= ?1
         UNION SELECT k.turn_no, i.item FROM tasks k JOIN task_items i ON i.task_no = k.task_no
           JOIN turns t ON t.turn_no = k.turn_no
          WHERE t.at_ms >= ?1",
        [since_ms],
        |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
    ) {
        found.set.entry(turn).or_default().insert(item);
    }
    found
}

pub(crate) fn block_minutes(
    conn: &Connection,
    facts: &PlanFacts,
    since_ms: i64,
) -> BTreeMap<i64, i64> {
    let found = worked(conn, since_ms);
    let turns = rows(
        conn,
        "SELECT t.turn_no, t.at_ms, EXISTS(SELECT 1 FROM sitting_ends e WHERE e.turn_no = t.turn_no)
           FROM turns t WHERE t.at_ms >= ?1 ORDER BY t.at_ms, t.turn_no",
        [since_ms],
        |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, bool>(2)?,
            ))
        },
    );
    let mut open: &BTreeSet<String> = &found.open;
    let mut before: Option<(i64, bool)> = None;
    let mut spent: BTreeMap<i64, i64> = BTreeMap::new();
    for (turn, at, ended) in turns {
        let on = found.answered.get(&turn).unwrap_or(open);
        if let Some((earlier, earlier_ended)) = before {
            let gap = at - earlier;
            if !earlier_ended && gap > 0 && gap <= IDLE_GAP_MS {
                for block in facts.blocks.iter().filter(|b| !b.items.is_disjoint(on)) {
                    *spent.entry(block.n).or_insert(0) += gap;
                }
            }
        }
        if let Some(set) = found.set.get(&turn) {
            open = set;
        }
        before = Some((at, ended));
    }
    spent
        .into_iter()
        .map(|(n, ms)| (n, ms / MINUTE_MS))
        .collect()
}

fn clipped(mut text: String) -> String {
    if text.len() > PLANNER_BRIEF_BYTES {
        let mut end = PLANNER_BRIEF_BYTES;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
    }
    text
}

fn overrun(
    conn: &Connection,
    slug: &str,
    facts: &PlanFacts,
    now_ms: i64,
) -> Option<(String, String)> {
    if facts.past {
        return None;
    }
    let written = facts.written_ms?;
    let sitting = super::facts::sitting_start(conn, now_ms);
    if facts.replan_asked_ms.is_some_and(|asked| asked >= sitting) {
        return None;
    }
    let spent = block_minutes(conn, facts, written);
    let (block, minutes, took) = facts
        .blocks
        .iter()
        .filter_map(|b| {
            let minutes = b.minutes.filter(|m| *m > 0)?;
            let took = spent.get(&b.n).copied().unwrap_or(0);
            (took >= TIMES_OVER * minutes).then_some((b, minutes, took))
        })
        .max_by(|a, b| (a.2 * b.1).cmp(&(b.2 * a.1)))?;
    let why = format!(
        "block {}, {}, was planned for {minutes} minutes and has taken about {took}",
        block.n, block.title
    );
    let mut brief = vec![
        format!(
            "Re-plan {slug}: {why} since the plan was last written, twice its minutes or more."
        ),
        "The runtime started this run by itself. Nobody asked for it, the learner has not said the block is done, and they have agreed to nothing new. Nobody reads your report as it comes: the tutor learns the new order and the cuts from the map, so whatever the learner has to decide goes in a cut's reason, in words they would know. Leave a cut they already agreed to as it stands.".to_owned(),
    ];
    let each = facts
        .blocks
        .iter()
        .take(12)
        .map(|b| {
            format!(
                "block {} {} of {}",
                b.n,
                spent.get(&b.n).copied().unwrap_or(0),
                b.minutes.map_or("no".to_owned(), |m| m.to_string())
            )
        })
        .collect::<Vec<_>>();
    brief.push("What changed since the plan was last written:".to_owned());
    brief.push(format!(
        "Minutes taken against minutes planned, for each block not done: {}.",
        each.join("; ")
    ));
    for (what, ids) in [
        ("Planned tasks answered", &facts.answered),
        ("Answered and not passed", &facts.broke),
        (
            "Skipped on evidence, so not to be set again",
            &facts.skipped,
        ),
        (
            "Never answered when their block closed, and moved on to an open one",
            &facts.moved_on,
        ),
        ("Forms and bridges not tried yet", &facts.untried),
    ] {
        if !ids.is_empty() {
            brief.push(format!("{what}: {}.", named(facts, ids)));
        }
    }
    brief.push(
        "Read the target, then write the blocks again for what is left, in a new order where one serves better, timed to the hours left. Keep a task for every form not tried yet; where time is short, repeat less. A cut is a topic: name it by its content, as a question for the learner, and write it as not yet agreed.".to_owned(),
    );
    Some((clipped(brief.join("\n")), why))
}

pub(crate) fn after_turn(
    workspace: &Workspace,
    conn: &Connection,
    committed: &Committed,
    request: &TurnRequest,
    out: &mut Value,
    now_ms: i64,
) {
    let Some(slug) = committed.target.as_deref() else {
        return;
    };
    let Some(plan) = Plan::load(workspace) else {
        return;
    };
    let Some(facts) = plan.facts(slug, &read(conn, None)) else {
        return;
    };
    if let Some(lines) = out.get_mut("state").and_then(Value::as_array_mut) {
        lines.extend(lines_for(&facts).into_iter().map(Value::String));
    } else if !request.end_sitting && written_since_last_turn(conn, committed, &facts) {
        out["plan_written"] = json!(format!(
            "The plan was written since your last turn. Follow it from the next task you set; an open task is finished first. {}",
            lines_for(&facts).join(" ")
        ));
    }
    if !committed.answers.is_empty()
        && let Some(earlier) = plan.facts(slug, &read(conn, Some(committed.turn_no)))
    {
        let newly = facts
            .skipped
            .iter()
            .filter(|task| !earlier.skipped.contains(task))
            .cloned()
            .collect::<Vec<_>>();
        if !newly.is_empty() {
            let mut text = format!(
                "These passes make {} unnecessary: every item each one asks now has a blank-page pass since it was planned, so the plan skips it.",
                named(&facts, &newly)
            );
            match facts.next {
                Some(n) if !facts.left.is_empty() => text.push_str(&format!(
                    " Left in block {n}: {}.",
                    named(&facts, &facts.left)
                )),
                Some(n) => text.push_str(&format!(" Next is block {n}.")),
                None => text.push_str(" No planned task is left."),
            }
            out["skipped"] = json!(text);
        }
    }
    let window = crate::mcp::catalog::window_surface();
    if request.plan.is_none()
        && (request.end_sitting
            || window && super::facts::open_task(conn, &committed.thread).is_none())
        && let Some((brief, why)) = overrun(conn, slug, &facts, now_ms)
    {
        out["planning"] = json!({
            "target": slug,
            "brief": super::facts::with_standing(Some(conn), &brief),
            "by": "runtime",
            "note": if window { REPLAN_BY_WINDOW } else { REPLAN_BY_TUTOR },
            "started_by": format!("the runtime: {why}, so the plan for what is left is being written again, in a new order where one serves better. {}", if request.end_sitting { "Tell the learner in a line as you close." } else { "Go on teaching, and say nothing of it unless they ask." }),
        });
        plan.replan_asked(slug, now_ms);
    }
}

#[cfg(test)]
mod tests;
