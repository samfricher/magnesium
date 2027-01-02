use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use super::book::{Book, Rows, Turn};
use super::commit::Committed;
use super::facts::{clip, named};
use super::schedule::Schedule;
use super::turn::{Outcome, PLANNER_BRIEF_BYTES, TurnRequest};
use crate::course_map::{PlanFacts, replan_asked};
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
    pub(crate) solved: BTreeMap<String, i64>,
}

pub(crate) fn read(rows: &Rows, without_turn: Option<i64>) -> PlanEvidence {
    let mut evidence = PlanEvidence::default();
    for (answer, part) in rows.marks_by_time() {
        if Some(answer.turn) == without_turn {
            continue;
        }
        evidence.marked.insert(part.home.clone(), answer.at);
        if part.outcome != Outcome::Practised && !answer.slipped(part) {
            let latest = (part.passed(), answer.at);
            evidence.latest.insert(part.home.clone(), latest);
        }
    }
    for answer in &rows.answers {
        if Some(answer.turn) == without_turn || answer.parts.is_empty() {
            continue;
        }
        let task = rows.task(answer.task).map(|task| &task.reference);
        for reference in answer.reference.iter().chain(task) {
            let answered = evidence.answered.entry(rows.moves.home(reference));
            let last = answered.or_insert(answer.at);
            *last = answer.at.max(*last);
        }
    }
    for (touch, at) in rows.solutions() {
        if Some(touch.turn) != without_turn {
            evidence.solved.insert(touch.home.clone(), at);
        }
    }
    evidence
}

fn tasks(book: &Book, ids: &[String]) -> String {
    named(ids, NAMED, ", ", |id| book.course.map.named(id))
}

fn lines_for(book: &Book, facts: &PlanFacts) -> Vec<String> {
    let mut lines = Vec::new();
    if facts.next.is_none() {
        let solved = match facts.solved.is_empty() {
            true => "",
            false => ", or had its solution given",
        };
        lines.push(format!(
            "Every task the plan set has been answered or skipped on evidence{solved}."
        ));
    }
    if !facts.skipped.is_empty() {
        let mut line = format!(
            "Skipped on evidence: {}. Every item each one asks has a blank-page pass since it was planned, so the plan does not set it.",
            tasks(book, &facts.skipped)
        );
        if !facts.broke.is_empty() {
            line.push_str(&format!(
                " The minutes go to what broke since the plan was written: {}.",
                tasks(book, &facts.broke)
            ));
        }
        lines.push(line);
    }
    lines.extend(cuts_line(&facts.not_agreed));
    lines
}

fn cuts_line(reasons: &[String]) -> Option<String> {
    let clipped = |reason: &str| clip(reason.trim().trim_end_matches('.'), CUT_CHARS);
    let named = named(reasons, CUTS_NAMED, "; ", clipped);
    (!named.is_empty()).then(|| {
        format!(
            "Left out of the plan, and the learner has not agreed to it: {}. With no task open, ask them about it once, by topic. On a yes, send course_map the cut's ref with state \"confirm\"; on a no, send it with state \"in\".",
            named
        )
    })
}

fn written_since_last_turn(book: &Book, committed: &Committed, facts: &PlanFacts) -> bool {
    let own = book.on_thread(&committed.thread);
    let before = own.filter(|turn| turn.no < committed.turn_no);
    let before = before.map(|turn| turn.at).max();
    before.is_some_and(|before| facts.written_ms > Some(before))
}

pub(crate) fn sitting_lines(schedule: &Schedule) -> Vec<String> {
    let facts = || {
        let slug = schedule.slug.as_deref()?;
        let marks = read(schedule.book, None);
        schedule.book.course.plan_facts(slug, &marks)
    };
    facts()
        .map(|facts| lines_for(schedule.book, &facts))
        .unwrap_or_default()
}

fn block_minutes(book: &Book, facts: &PlanFacts, since: i64) -> BTreeMap<i64, i64> {
    let mut turns: Vec<&Turn> = book.turns.iter().collect();
    turns.sort_by_key(|turn| (turn.at, turn.no));
    let set_in = |turn: &Turn| {
        let tasks = book.tasks.iter().filter(|task| task.turn == turn.no);
        let set: BTreeSet<&str> = tasks
            .flat_map(|task| task.items.iter().chain([&task.reference]))
            .map(String::as_str)
            .collect();
        (!set.is_empty()).then_some(set)
    };
    let worked_in = |turn: &Turn| {
        let mut on: BTreeSet<&str> = BTreeSet::new();
        for answer in book.answers.iter().filter(|answer| answer.turn == turn.no) {
            on.extend(answer.parts.iter().map(|part| &*part.item));
            on.extend(book.task(answer.task).map(|task| &*task.reference));
        }
        let shown = book.touches.iter().filter(|touch| touch.turn == turn.no);
        on.extend(shown.map(|touch| &*touch.item));
        (!on.is_empty()).then_some(on)
    };
    let mut open: BTreeSet<&str> = BTreeSet::new();
    let mut before: Option<&Turn> = None;
    let mut spent: BTreeMap<i64, i64> = BTreeMap::new();
    for turn in turns {
        if turn.at >= since {
            let gap = before
                .filter(|before| !before.ended)
                .map(|before| turn.at - before.at);
            if let Some(gap) = gap.filter(|gap| (1..=IDLE_GAP_MS).contains(gap)) {
                let on = worked_in(turn);
                let on = on.as_ref().unwrap_or(&open);
                let about = |item: &String| on.contains(&**item);
                for block in facts.blocks.iter().filter(|b| b.items.iter().any(about)) {
                    *spent.entry(block.n).or_insert(0) += gap;
                }
            }
            before = Some(turn);
        }
        if let Some(set) = set_in(turn) {
            open = set;
        }
    }
    let minutes = |(n, ms)| (n, ms / MINUTE_MS);
    spent.into_iter().map(minutes).collect()
}

fn overrun(book: &Book, slug: &str, facts: &PlanFacts) -> Option<(String, String)> {
    if facts.past {
        return None;
    }
    let written = facts.written_ms?;
    if facts
        .replan_asked_ms
        .is_some_and(|asked| asked >= book.since)
    {
        return None;
    }
    let spent = block_minutes(book, facts, written);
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
            "Solution given and never answered, so to be set again only if time is left over",
            &facts.solved,
        ),
        ("Forms and bridges not tried yet", &facts.untried),
    ] {
        if !ids.is_empty() {
            brief.push(format!("{what}: {}.", tasks(book, ids)));
        }
    }
    brief.push(
        "Read the target, then write the blocks again for what is left, in a new order where one serves better, timed to the hours left. Keep a task for every form not tried yet; where time is short, repeat less. A cut is a topic: name it by its content, as a question for the learner, and write it as not yet agreed.".to_owned(),
    );
    let mut brief = brief.join("\n");
    brief.truncate(brief.floor_char_boundary(PLANNER_BRIEF_BYTES));
    Some((brief, why))
}

pub(crate) fn after_turn(
    workspace: &Workspace,
    schedule: &Schedule,
    committed: &Committed,
    request: &TurnRequest,
    out: &mut Value,
) {
    let book = schedule.book;
    let Some(slug) = committed.target.as_deref() else {
        return;
    };
    let Some(facts) = book.course.plan_facts(slug, &read(book, None)) else {
        return;
    };
    if let Some(lines) = out.get_mut("state").and_then(Value::as_array_mut) {
        lines.extend(lines_for(book, &facts).into_iter().map(Value::String));
    } else if !request.end_sitting && written_since_last_turn(book, committed, &facts) {
        let mut said = vec![
            "The plan was written since your last turn. Follow it from the next task you set; an open task is finished first."
                .to_owned(),
        ];
        let next = schedule.next_fact(&[]);
        said.extend(next.map(|next| next.trim().to_owned()));
        said.extend(lines_for(book, &facts));
        out["plan_written"] = json!(said.join(" "));
    }
    if !committed.answers.is_empty()
        && let Some(earlier) = book
            .course
            .plan_facts(slug, &read(book, Some(committed.turn_no)))
    {
        let mut newly = facts.skipped.clone();
        newly.retain(|task| !earlier.skipped.contains(task));
        if !newly.is_empty() {
            out["skipped"] = json!(format!(
                "These passes make {} unnecessary: every item each one asks now has a blank-page pass since it was planned, so the plan skips it.",
                tasks(book, &newly)
            ));
        }
    }
    let window = crate::mcp::catalog::window_surface();
    let between_tasks =
        request.end_sitting || (window && book.open_task(&committed.thread).is_none());
    if request.plan.is_none()
        && between_tasks
        && let Some((brief, why)) = overrun(book, slug, &facts)
        && replan_asked(workspace, slug, book.now).is_ok()
    {
        let now = if request.end_sitting {
            "Tell the learner in a line as you close."
        } else {
            "Go on teaching, and say nothing of it unless they ask."
        };
        out["planning"] = json!({
            "target": slug,
            "brief": super::facts::with_standing(Some(book.conn), &brief),
            "by": "runtime",
            "note": if window { REPLAN_BY_WINDOW } else { REPLAN_BY_TUTOR },
            "started_by": format!("the runtime: {why}, so the plan for what is left is being written again, in a new order where one serves better. {now}"),
        });
    }
}
