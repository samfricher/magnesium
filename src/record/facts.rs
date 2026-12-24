use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{Connection, params};
use serde_json::{Map, Value, json};

use super::book::{Answer, Book, Chosen, Part, Task};
use super::commit::{Answered, Committed};
use super::rules::{SOURCE_NOT_SAID, Verdict};
use super::schedule::Schedule;
use super::turn::{AnswerKind, Choice, IF_FROM_MEMORY, Mark, Sureness, TurnRequest, wire};
use super::{standing, strikes};
use crate::sql::{Sql, rows_of};

const LISTED: usize = 6;
const MISSES: usize = 20;
const WATCHED: usize = 3;
const OPEN_TASK_CHARS: usize = 200;
const FACTS_BYTES: usize = 1_150;
const WRAPPER: [&str; 3] = [
    "1. Ask how they prepared: what they did, for how long, and how much of it was answering from a blank page.",
    "2. Go through each lost mark with them and sort it: a gap (could not do it), recognised but not recalled (knew it on sight, could not produce it), or a slip (could do it, did it wrong).",
    "3. Have them state one rule for next time, aimed at the largest kind, as \"If <situation>, then I <action>\". Save their words with course_map write, facts.study_rule, on this target; the next plan is built on it.",
];
pub(crate) const DISPUTED: &str = "The learner disputes these marks. Look again at what they sent, attachments included, and at your key. Send correct for a mark that was wrong; where it stands, say why in a line or two.";
pub(crate) const OWN_IDS: &str = "No course map yet: name each item by a short id of your own for the idea, such as variance-definition, and use the same id every time. The record cannot tell two ids apart, so an id first named in a reply that explains, works or hints at another counts as practice that day, not a pass.";

pub(super) fn clip(text: &str, chars: usize) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match text.char_indices().nth(chars) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text,
    }
}

pub(super) fn named(
    items: &[String],
    most: usize,
    joined: &str,
    name: impl Fn(&str) -> String,
) -> String {
    let mut names: Vec<String> = items.iter().take(most).map(|item| name(item)).collect();
    if items.len() > most {
        names.push(format!("and {} more", items.len() - most));
    }
    names.join(joined)
}

pub(crate) fn phrase(book: &Book, item: &str) -> String {
    let mut parts = Vec::new();
    let (tests, practice): (Vec<_>, Vec<_>) = book
        .counted(item)
        .into_iter()
        .partition(|(answer, _)| answer.is_test());
    let credited = |outcome: &str| {
        practice
            .iter()
            .filter(|(_, part)| part.outcome == outcome)
            .count()
    };
    if let Some(last) = practice.iter().map(|(answer, _)| answer.at).max() {
        let answers = match practice.len() {
            1 => "1 answer".to_owned(),
            n => format!("{n} answers"),
        };
        parts.push(match credited("pass") {
            0 => format!("{answers}, no pass"),
            1 => format!("{answers}, 1 pass"),
            n => format!("{answers}, {n} passes"),
        });
        let practised = credited("practised");
        if practised > 0 {
            parts.push(format!("{practised} counted as practice"));
        }
        parts.push(format!("last {}", book.when(last)));
    } else {
        parts.push("never answered in practice".to_owned());
    }
    for (answer, part) in tests {
        let test = answer.test.as_deref().unwrap_or_default();
        parts.push(format!("on {test}: {}", wire(&part.mark)));
    }
    let mut choices = book.choices.iter();
    let chosen = choices.rfind(|chosen| chosen.home == item || chosen.item == item);
    parts.extend(chosen.and_then(|chosen| match chosen.choice {
        Choice::SetAside => Some(format!("set aside {}", book.when(chosen.at))),
        Choice::Cut => Some(cut_words(chosen)),
        Choice::Back => None,
    }));
    let noted =
        |(answer, part): (&Answer, &Part)| Some((answer.recalled(part), part.note.clone()?));
    if let Some((right, note)) = book.on(item).rev().find_map(noted) {
        let on = if right { ", on a right answer" } else { "" };
        parts.push(format!("last note{on}: {}", clip(&note, 120)));
    }
    parts.join("; ")
}

fn cut_words(chosen: &Chosen) -> String {
    let cut = match chosen.target {
        Some(_) => "cut from this test",
        None => "cut with no test named",
    };
    match &chosen.holds {
        Some(holds) => format!("{cut}, keeps: {}", clip(holds, 80)),
        None => cut.to_owned(),
    }
}

pub(crate) fn task_words(book: &Book, task: &Task, with_knowledge: bool) -> String {
    let item = |item: &String| match book.view.knowledge(item).filter(|_| with_knowledge) {
        Some(kind) => format!("{item} [{kind}]"),
        None => item.clone(),
    };
    let items: Vec<String> = task.items.iter().map(item).collect();
    format!(
        "{} ({}), posed {}",
        task.reference,
        items.join(", "),
        task.posed.words()
    )
}

fn steps_to_watch(book: &Book, task: &Task) -> Option<String> {
    let unsure = book.unsure_under(task.items.iter().map(String::as_str));
    let watched = unsure.iter().map(|one| one.item);
    let watched = watched
        .filter(|item| !task.items.contains(*item))
        .take(WATCHED);
    let watched = watched.collect::<Vec<_>>().join(", ");
    (!watched.is_empty()).then(|| {
        format!(
            " It rests on {watched}, still unsure: if the answer does that step, say in noticed, with in_answer, how it went, right or not."
        )
    })
}

fn known(book: &Book, item: &str) -> String {
    let phrase = phrase(book, item);
    match book.view.knowledge(item) {
        Some(kind) => format!("{kind}; {phrase}"),
        None => phrase,
    }
}

fn latest_misses(book: &Book) -> Vec<String> {
    let marks = book.marks_by_time().into_iter();
    let missed: Vec<(&Answer, &Part)> = marks
        .filter(|(answer, part)| part.mark != Mark::Right && !answer.guess && !answer.slipped(part))
        .collect();
    let mut noted: Vec<(&Answer, &Part, &String)> = missed
        .iter()
        .filter_map(|(answer, part)| Some((*answer, *part, part.note.as_ref()?)))
        .collect();
    noted.sort_by_key(|(answer, part, _)| (Reverse((answer.at, answer.no)), part.sent));
    if noted.is_empty() {
        return Vec::new();
    }
    let line = |(answer, part, note): &(&Answer, &Part, &String)| {
        let times = missed
            .iter()
            .filter(|(_, other)| other.item == part.item)
            .count();
        let times = match times {
            1 => String::new(),
            _ => format!(", missed {times} times"),
        };
        let name = book.view.named(&part.item);
        format!(
            "- {name}, {}{times}: {}",
            book.when(answer.at),
            clip(note, 160)
        )
    };
    let head = "Latest misses that were not slips, newest first, each with the note written then:";
    std::iter::once(head.to_owned())
        .chain(noted.iter().take(MISSES).map(line))
        .collect()
}

pub(crate) fn answers_only(book: &Book) -> bool {
    let latest = book.conn.row(
        "SELECT state FROM wishes WHERE wish = 'answers_only' AND at_ms >= ?1 ORDER BY wish_no DESC LIMIT 1",
        [book.since],
    );
    latest.ok().flatten().is_some_and(|(on,)| on)
}

fn decided(mark: Mark, verdict: &Verdict) -> String {
    let why = verdict.why.as_str();
    match verdict.outcome {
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

fn target_line(schedule: &Schedule) -> Option<String> {
    let slug = schedule.slug.as_deref()?;
    let Some(target) = schedule.target else {
        return Some(format!("Target: {slug}."));
    };
    let at = target.at.as_ref().map(|at| {
        let days = super::turn::day_in(at).map(|day| (day - schedule.book.today).num_days());
        match days.filter(|days| *days >= 0) {
            Some(days) => format!(", {at}, {days} days from today"),
            None => format!(", {at}"),
        }
    });
    Some(format!(
        "Target: {} ({slug}){}.",
        target.label,
        at.unwrap_or_default()
    ))
}

rows_of! {
    struct Written {
        reference: String,
        items_json: String,
        text: String,
        key: String,
        posed: bool,
    } and {
        items: Vec<String>,
    }
}

pub(crate) fn written_openings(book: &Book) -> Vec<Written> {
    let found = book.conn.rows::<Written>(
        "SELECT max(o.opening_no), o.ref AS reference, o.items_json, o.text, o.key,
                EXISTS(SELECT 1 FROM tasks k WHERE k.ref = o.ref AND k.turn_no >= o.turn_no) AS posed
           FROM openings o WHERE o.at_ms >= ?1 GROUP BY o.ref ORDER BY 1",
        [book.since],
    );
    let mut found = found.unwrap_or_default();
    for one in &mut found {
        one.items = serde_json::from_str(&one.items_json).unwrap_or_default();
    }
    found
}

fn opening_lines(book: &Book) -> Vec<String> {
    let waiting = written_openings(book)
        .into_iter()
        .filter(|task| !task.posed);
    let mut lines: Vec<String> = waiting
        .enumerate()
        .map(|(n, task)| {
            let Written {
                reference,
                text,
                key,
                ..
            } = &task;
            format!(
                "{}. {reference} ({}): {text} Key: {key}",
                n + 1,
                task.items.join(", ")
            )
        })
        .collect();
    if !lines.is_empty() {
        lines.insert(0, "Opening tasks written this sitting and not posed yet, each with the key written before it: pose them in order, each whole, and mark against its key.".to_owned());
    }
    lines
}

fn unwritten_checks(schedule: &Schedule) -> Option<String> {
    let book = schedule.book;
    let just_checks = book.conn.value(
        "SELECT EXISTS(SELECT 1 FROM turns WHERE at_ms >= ?1
                        AND json_extract(record_json, '$.just_checks') = 1)",
        [book.since],
    );
    let written = written_openings(book);
    let covered = |item: &String| written.iter().any(|task| task.items.contains(item));
    let mut bare = schedule.sitting(just_checks.unwrap_or(false)).checks;
    bare.retain(|item| !covered(item));
    let whose = if bare.len() == 1 {
        "its own"
    } else {
        "their own"
    };
    (!bare.is_empty()).then(|| {
        format!(
            "Due to ask on {whose} with no task written: {}.",
            bare.join(", ")
        )
    })
}

pub(crate) fn requests_fact(
    conn: Option<&Connection>,
    others: &[(&'static str, String)],
) -> Option<(&'static str, String)> {
    let taken: usize = others.iter().map(|(_, fact)| fact.len()).sum();
    let room = FACTS_BYTES.saturating_sub(taken + 1);
    standing::line(conn, room.min(standing::MESSAGE_BYTES))
        .map(|line| ("standing requests", format!(" {line}")))
}

pub(crate) fn with_standing(conn: Option<&Connection>, brief: &str) -> String {
    match standing::line(conn, usize::MAX) {
        Some(line) => format!("{brief}\n\n{line}"),
        None => brief.to_owned(),
    }
}

pub(crate) fn turn_facts(
    schedule: &Schedule,
    thread: &str,
    checks_only: bool,
) -> Vec<(&'static str, String)> {
    let book = schedule.book;
    let task = book.open_task(thread);
    let mut open: Vec<&str> = Vec::new();
    if let Some(task) = task {
        open.extend(
            task.items
                .iter()
                .chain([&task.reference])
                .map(String::as_str),
        );
    }
    let next = schedule.next_fact(checks_only, &open);
    let mut facts = Vec::new();
    facts.extend(next.map(|fact| ("what is next in line", fact)));
    if let Some(task) = task {
        let words = task_words(book, task, false);
        let line = if words.chars().count() > OPEN_TASK_CHARS {
            let words = clip(&words, OPEN_TASK_CHARS);
            format!(" Open task: {words} (cut short; the turn's result gives it whole).")
        } else {
            format!(" Open task: {words}.")
        };
        facts.push(("the open task", line));
        facts.extend(steps_to_watch(book, task).map(|line| ("the steps to watch", line)));
    }
    facts.extend(strikes::news(book.conn, thread).map(|line| ("the struck marks", line)));
    if answers_only(book) {
        facts.push(("answers only", " Answers only: on.".into()));
    }
    facts.splice(0..0, requests_fact(Some(book.conn), &facts));
    facts
}

fn worked_on<'a>(book: &'a Book) -> Vec<&'a str> {
    let now = |turn: i64| Some(book.turn(turn).at).filter(|at| *at >= book.since);
    let shown = book.touches.iter().map(|touch| (&touch.item, touch.turn));
    let marked = book.marks().map(|(answer, part)| (&part.item, answer.turn));
    let set = book.tasks.iter();
    let set = set.flat_map(|task| task.items.iter().map(|item| (item, task.turn)));
    let mut latest: BTreeMap<&str, i64> = BTreeMap::new();
    for (item, turn) in shown.chain(marked).chain(set) {
        if let Some(at) = now(turn) {
            let last = latest.entry(item).or_insert(at);
            *last = at.max(*last);
        }
    }
    let mut items: Vec<&str> = latest.keys().copied().collect();
    items.sort_by_key(|item| Reverse((latest[item], *item)));
    items.truncate(LISTED);
    items
}

pub(crate) fn state_lines(
    schedule: &Schedule,
    thread: &str,
    checks_only: Option<bool>,
) -> Vec<String> {
    let book = schedule.book;
    let (requests, older_requests) = standing::opening(book.conn);
    let mut lines: Vec<String> = requests.into_iter().chain(target_line(schedule)).collect();
    if book.view.has_no_map() {
        lines.push(OWN_IDS.into());
    }
    lines.extend(opening_lines(book));
    if let Some(task) = book.open_task(thread) {
        lines.push(format!("Open task: {}.", task_words(book, task, true)));
    }
    if answers_only(book) {
        lines.push("Answers only: on, until this sitting ends.".into());
    }
    let worked = worked_on(book);
    if !worked.is_empty() {
        lines.push("Worked on this sitting, latest first:".into());
    }
    lines.extend(
        worked
            .into_iter()
            .map(|item| format!("- {item}: {}", known(book, item))),
    );
    if let Some(checks_only) = checks_only {
        lines.extend(schedule.sitting_lines(checks_only));
    }
    lines.extend(latest_misses(book));
    let choices = latest_choices(book);
    let answered_since = |chosen: &Chosen| {
        let mut marks = book.marks();
        marks.any(|(a, part)| part.item == chosen.item && a.at > chosen.at && !a.guess)
    };
    let aside = choices
        .iter()
        .filter(|chosen| chosen.choice == Choice::SetAside);
    let aside = aside.filter(|chosen| !answered_since(chosen));
    let aside: Vec<&str> = aside.map(|chosen| &*chosen.item).take(LISTED).collect();
    if !aside.is_empty() {
        lines.push(format!("Set aside, to come back to: {}.", aside.join(", ")));
    }
    lines.extend(cut_with_no_test_named(schedule, &choices));
    lines.extend(older_requests);
    lines
}

fn latest_choices<'a>(book: &'a Book) -> Vec<&'a Chosen> {
    let mut seen = BTreeSet::new();
    let newest = book.choices.iter().rev();
    newest.filter(|chosen| seen.insert(&chosen.item)).collect()
}

fn cut_with_no_test_named(schedule: &Schedule, choices: &[&Chosen]) -> Vec<String> {
    let Some(target) = schedule.target else {
        return Vec::new();
    };
    let view = schedule.book.view;
    let in_scope = |item: &String| {
        target.scope.is_empty() || target.scope.contains(item) || !view.items.contains_key(item)
    };
    let mut lines: Vec<String> = choices
        .iter()
        .filter(|chosen| chosen.choice == Choice::Cut && chosen.target.is_none())
        .filter(|chosen| !target.cut.contains(&chosen.item) && in_scope(&chosen.item))
        .take(LISTED)
        .map(|chosen| format!("- {}: {}", view.named(&chosen.item), cut_words(chosen)))
        .collect();
    if !lines.is_empty() {
        lines.insert(0, format!(
            "Cut in a lesson that named no test, so still on the list for {}: ask the learner whether each cut holds for this test too, and if it does, send leave cut for it.",
            target.label
        ));
    }
    lines
}

fn exam_wrapper(schedule: &Schedule, request: &TurnRequest) -> Option<Value> {
    let book = schedule.book;
    let mut sent = request.answers.iter();
    let test = sent
        .find(|answer| answer.kind == AnswerKind::Test)?
        .test
        .as_deref();
    let on_it = |(answer, _): &(&Answer, &Part)| {
        answer.is_test() && answer.test.as_deref().unwrap_or("") == test.unwrap_or("")
    };
    let marks: Vec<(&Answer, &Part)> = book.marks().filter(on_it).collect();
    let lost = marks
        .iter()
        .filter(|(_, part)| part.mark != Mark::Right)
        .count();
    let slips = marks.iter().filter(|(_, part)| part.is_slip()).count();
    let first = marks
        .iter()
        .map(|(answer, _)| book.turn(answer.turn).at)
        .min();
    let ruled = schedule.target.and_then(|target| target.rule_at) >= first;
    if lost == 0 || ruled {
        return None;
    }
    let gaps = lost - slips;
    Some(json!({
        "lost": format!("{lost} parts not right on this test so far: {gaps} recorded as gaps, {slips} as slips."),
        "steps": WRAPPER,
        "note": "Once every mark of this test is in, take about ten minutes over these three steps, one question at a time, before anything new is set. The learner may decline.",
    }))
}

fn tell_learner(committed: &Committed) -> Option<String> {
    let paper = committed.answers.len() > 1;
    let only_the_source = |marks: &[(Mark, &Verdict)]| {
        let passed =
            |(mark, verdict): &(Mark, &Verdict)| *mark != Mark::Right || verdict.outcome == "pass";
        let would = |(_, verdict): &(Mark, &Verdict)| {
            verdict.if_from_memory && (paper || !verdict.first_met)
        };
        !marks.iter().any(passed) && marks.iter().any(would)
    };
    let mut names = Vec::new();
    for answer in &committed.answers {
        let marks: Vec<_> = answer.marks.iter().map(|m| (m.mark, &m.verdict)).collect();
        if only_the_source(&marks) {
            let items: Vec<&str> = answer.marks.iter().map(|m| m.item.as_str()).collect();
            let question = answer.answer.reference.clone();
            names.push(question.unwrap_or_else(|| items.join(", ")));
        }
    }
    let mut corrected: BTreeMap<&str, Vec<_>> = BTreeMap::new();
    for (answer, fix) in &committed.corrected {
        corrected.entry(answer).or_default().push(fix);
    }
    for fixes in corrected.values() {
        let marks: Vec<_> = fixes.iter().map(|fix| (fix.mark, &fix.verdict)).collect();
        if only_the_source(&marks) {
            let items: Vec<&str> = fixes.iter().map(|fix| &*fix.item).collect();
            names.push(items.join(", "));
        }
    }
    match names.len() {
        0 => None,
        _ if committed.answers.len() + corrected.len() == 1 => Some(IF_FROM_MEMORY.to_owned()),
        _ => Some(format!("{}: {IF_FROM_MEMORY}", names.join(", "))),
    }
}

fn recorded(committed: &Committed) -> Vec<String> {
    let several = committed.answers.len() > 1;
    let mut lines = Vec::new();
    for answer in &committed.answers {
        let question = answer.answer.reference.as_ref().filter(|_| several);
        let head = question
            .map(|question| format!("{question}: "))
            .unwrap_or_default();
        let sure = answer.answer.sure.map(|sure| format!(" ({})", wire(&sure)));
        let sure = sure.unwrap_or_default();
        lines.extend(answer.marks.iter().map(|part| {
            let decided = decided(part.mark, &part.verdict);
            format!("{head}{} {}{sure}: {decided}", part.item, wire(&part.mark))
        }));
    }
    let mut unsaid = lines.iter_mut();
    if let Some(line) = unsaid.find(|line| line.ends_with(SOURCE_NOT_SAID)) {
        line.push_str("; if the learner says it was, send correct with source closed");
    }
    lines
}

fn named_items(committed: &Committed, request: &TurnRequest) -> Vec<String> {
    let marks = committed.answers.iter().flat_map(|answer| &answer.marks);
    let mut named: Vec<String> = marks.map(|part| part.item.clone()).collect();
    if let Some(reply) = &request.reply {
        named.extend(reply.explained_items());
        let task = reply.task.as_ref().map(|task| &task.items);
        let shown = [&reply.hinted, &reply.worked, &reply.read]
            .into_iter()
            .chain(task);
        named.extend(shown.flatten().cloned());
    }
    named.extend(committed.corrected.iter().map(|(_, fix)| fix.item.clone()));
    named.extend(committed.disputed.iter().map(|one| one.item.clone()));
    let mut seen = BTreeSet::new();
    named.retain(|item| seen.insert(item.clone()));
    named.truncate(4);
    named
}

fn risks(schedule: &Schedule, committed: &Committed, request: &TurnRequest) -> Vec<String> {
    let book = schedule.book;
    let task = request.reply.iter().filter_map(|reply| reply.task.as_ref());
    let set = task.flat_map(|task| &task.items);
    let set = set.chain(request.opening.iter().flat_map(|opening| &opening.items));
    let marks = committed.answers.iter().flat_map(|answer| &answer.marks);
    let missed = marks
        .filter(|part| part.verdict.outcome == "missed" && !part.verdict.is_slip())
        .filter_map(|part| book.view.used_by.get(&part.item));
    let mut seen = BTreeSet::new();
    set.chain(missed.flatten())
        .filter(|item| seen.insert(*item))
        .filter_map(|item| {
            let unsure = book.unsure_under([&**item]);
            (!unsure.is_empty()).then(|| {
                let rests_on = schedule.rests_on(&unsure);
                format!("{item} {rests_on}: check that first, or open this with a worked example")
            })
        })
        .take(LISTED)
        .collect()
}

fn sitting_ended(schedule: &Schedule) -> String {
    let tomorrow = schedule.book.today + chrono::Duration::days(1);
    let due = schedule.on_list().filter(|plan| plan.due <= tomorrow);
    let due: Vec<&str> = due.map(|plan| plan.item).take(12).collect();
    if due.is_empty() {
        return "Sitting ended.".to_owned();
    }
    format!(
        "Sitting ended. Due at the next sitting: {}. It lists them when it begins.",
        due.join(", ")
    )
}

fn written_for(book: &Book, committed: &Committed, request: &TurnRequest) -> Option<Value> {
    let task = request.reply.as_ref()?.task.as_ref()?;
    let written = book.conn.row::<(String, String, String)>(
        "SELECT o.ref, o.text, o.key FROM task_openings l JOIN openings o ON o.opening_no = l.opening_no
          WHERE l.task_no = ?1 AND lower(trim(o.ref)) = lower(?2)
          ORDER BY o.opening_no DESC LIMIT 1",
        params![committed.task?, task.reference.trim()],
    );
    let (reference, text, key) = written.ok().flatten()?;
    Some(json!({
        "ref": reference,
        "task": text,
        "key": key,
        "note": "Pose it in these words and mark the answer against this key.",
    }))
}

pub(crate) fn result(schedule: &Schedule, committed: &Committed, request: &TurnRequest) -> Value {
    let book = schedule.book;
    let mut out = Map::new();
    let mut say = |key: &str, value: Option<Value>| {
        out.extend(value.map(|value| (key.to_owned(), value)));
    };
    let some = |list: Vec<String>| (!list.is_empty()).then(|| json!(list));
    say("turn", Some(json!(committed.turn_id)));
    say("recorded", some(recorded(committed)));
    match &committed.answers[..] {
        [] => {}
        [only] => say("answer", Some(json!(only.answer.id))),
        several => {
            let id = |a: &Answered| json!({"ref": a.answer.reference, "answer": a.answer.id});
            say("answers", Some(several.iter().map(id).collect()));
        }
    }
    let fixes = committed.corrected.iter().map(|(answer, fix)| {
        let decided = decided(fix.mark, &fix.verdict);
        let mark = wire(&fix.mark);
        format!("{} in {answer} now {mark}: {decided}", fix.item)
    });
    say("corrected", some(fixes.collect()));
    let disputed = committed.disputed.iter().map(|one| {
        let note = one
            .note
            .as_ref()
            .map(|note| format!(", note: {}", clip(note, 200)));
        let note = note.unwrap_or_default();
        format!("{} in {}: marked {}{note}", one.item, one.answer, one.mark)
    });
    let disputed = some(disputed.collect());
    say(
        "disputed",
        disputed.map(|marks| json!({"marks": marks, "note": DISPUTED})),
    );
    say("tell_learner", tell_learner(committed).map(Value::from));
    let sure = |one: &&Answered| one.answer.sure == Some(Sureness::Sure) && !one.answer.guess;
    let answers = committed.answers.iter();
    let sure_and_wrong = answers
        .filter(sure)
        .flat_map(|answer| &answer.marks)
        .filter(|part| part.mark != Mark::Right && !part.verdict.is_slip())
        .map(|part| part.item.clone());
    say("hypercorrection", some(sure_and_wrong.collect()));
    say("exam_wrapper", exam_wrapper(schedule, request));
    let open = book.open_task(&committed.thread);
    say(
        "open_task",
        open.map(|task| json!(task_words(book, task, true))),
    );
    say("foundation_risk", some(risks(schedule, committed, request)));
    let mut items = Map::new();
    for item in named_items(committed, request) {
        let plan = schedule.items.get(&*item);
        let status = plan.and_then(|plan| schedule.status(plan));
        let status = status
            .map(|status| format!("; {status}"))
            .unwrap_or_default();
        items.insert(
            item.clone(),
            json!(format!("{}{status}", known(book, &item))),
        );
    }
    say("items", (!items.is_empty()).then_some(Value::Object(items)));
    say("answers_only", answers_only(book).then_some(json!(true)));
    say(
        "sitting_ended",
        request.end_sitting.then(|| json!(sitting_ended(schedule))),
    );
    let opened = !request.opening.is_empty();
    say(
        "opening",
        opened
            .then(|| unwritten_checks(schedule))
            .flatten()
            .map(Value::from),
    );
    say("written", written_for(book, committed, request));
    say("standing", some(committed.standing.clone()));
    say("warnings", some(committed.warnings.clone()));
    let just_checks = request.just_checks;
    say(
        "checks",
        just_checks.then(|| json!(schedule.sitting_lines(true))),
    );
    let in_sitting = book
        .turns
        .iter()
        .filter(|turn| turn.at >= book.since)
        .count();
    if !committed.amended && (committed.first || in_sitting <= 1) {
        let checks_only = (!just_checks).then_some(false);
        say(
            "state",
            Some(json!(state_lines(schedule, &committed.thread, checks_only))),
        );
    }
    Value::Object(out)
}
