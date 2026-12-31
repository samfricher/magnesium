use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{Connection, params};
use serde_json::{Map, Value, json};

use super::book::{Answer, Book, Chosen, Part, Task};
use super::commit::Committed;
use super::rules::{NO_ANSWER, SOURCE_NOT_SAID};
use super::schedule::Schedule;
use super::standing;
use super::turn::{AnswerKind, Choice, IF_FROM_MEMORY, Mark, Outcome, Sureness, TurnRequest, wire};
use crate::course_map::{Json, many};
use crate::sql::{Sql, rows_of};

const LISTED: usize = 6;
const MISSES: usize = 20;
const WATCHED: usize = 3;
const OPEN_TASK_CHARS: usize = 200;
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
    let credited = |outcome: Outcome| {
        practice
            .iter()
            .filter(|(_, part)| part.outcome == outcome)
            .count()
    };
    if let Some(last) = practice.iter().map(|(answer, _)| answer.at).max() {
        let answers = many(practice.len(), "answer");
        parts.push(match credited(Outcome::Pass) {
            0 => format!("{answers}, no pass"),
            1 => format!("{answers}, 1 pass"),
            n => format!("{answers}, {n} passes"),
        });
        let practised = credited(Outcome::Practised);
        if practised > 0 {
            parts.push(format!("{practised} counted as practice"));
        }
        parts.push(format!("last {}", book.when(last)));
    } else {
        parts.push("never answered in practice".to_owned());
    }
    for (answer, part) in tests {
        let test = answer.test.as_deref().unwrap_or_default();
        parts.push(format!("on {test}: {}", wire(part.mark)));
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
    let item = |item: &String| match book.course.map.knowledge(item).filter(|_| with_knowledge) {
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
    match book.course.map.knowledge(item) {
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
    noted.sort_by_key(|(answer, _, _)| Reverse((answer.at, answer.no)));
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
        let name = book.course.map.named(&part.item);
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

fn decided(part: &Part) -> String {
    let why = part.why.as_str();
    match part.outcome {
        Outcome::Pass => format!("a pass, {why}"),
        Outcome::Practised => format!("practised, not a pass, {why}"),
        Outcome::Helped => format!("helped, not a pass, {why}"),
        Outcome::Missed | Outcome::Test => why.to_owned(),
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
        items: Json<Vec<String>>,
        text: String,
        key: String,
        posed: bool,
    }
}

pub(crate) fn written_openings(book: &Book) -> Vec<Written> {
    let found = book.conn.rows::<Written>(
        "SELECT max(o.opening_no), o.ref AS reference, o.items_json AS items, o.text, o.key,
                EXISTS(SELECT 1 FROM tasks k WHERE k.ref = o.ref AND k.turn_no >= o.turn_no)
                  OR EXISTS(SELECT 1 FROM task_openings l JOIN task_items i ON i.task_no = l.task_no
                              JOIN json_each(o.items_json) asked ON asked.value = i.item
                             WHERE l.opening_no = o.opening_no) AS posed
           FROM openings o WHERE o.at_ms >= ?1 GROUP BY o.ref ORDER BY 1",
        [book.since],
    );
    found.unwrap_or_default()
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
    let written = written_openings(book);
    let covered = |item: &String| written.iter().any(|task| task.items.contains(item));
    let mut bare = schedule.sitting().checks;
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
    others: &[String],
    room: usize,
) -> Option<String> {
    let taken: usize = others.iter().map(String::len).sum();
    let room = room.saturating_sub(taken + 1);
    standing::line(conn, room.min(standing::MESSAGE_BYTES)).map(|line| format!(" {line}"))
}

pub(crate) fn with_standing(conn: Option<&Connection>, brief: &str) -> String {
    match standing::line(conn, usize::MAX) {
        Some(line) => format!("{brief}\n\n{line}"),
        None => brief.to_owned(),
    }
}

pub(crate) fn turn_facts(schedule: &Schedule, thread: &str, room: usize) -> Vec<String> {
    let book = schedule.book;
    let task = book.open_task(thread);
    let open: Vec<&str> = task
        .iter()
        .flat_map(|task| task.items.iter().chain([&task.reference]))
        .map(String::as_str)
        .collect();
    let next = schedule.next_fact(&open);
    let mut facts = Vec::new();
    facts.extend(next);
    if let Some(task) = task {
        let words = task_words(book, task, false);
        let line = if words.chars().count() > OPEN_TASK_CHARS {
            let words = clip(&words, OPEN_TASK_CHARS);
            format!(" Open task: {words} (cut short; the turn's result gives it whole).")
        } else {
            format!(" Open task: {words}.")
        };
        facts.push(line);
        facts.extend(steps_to_watch(book, task));
    }
    facts.splice(0..0, requests_fact(Some(book.conn), &facts, room));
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

pub(crate) fn state_lines(schedule: &Schedule, thread: &str) -> Vec<String> {
    let book = schedule.book;
    let (requests, older_requests) = standing::opening(book.conn);
    let mut lines: Vec<String> = requests.into_iter().chain(target_line(schedule)).collect();
    if book.course.map.items.is_empty() {
        lines.push(OWN_IDS.into());
    }
    lines.extend(opening_lines(book));
    if let Some(task) = book.open_task(thread) {
        lines.push(format!("Open task: {}.", task_words(book, task, true)));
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
    lines.extend(schedule.sitting_lines());
    lines.extend(latest_misses(book));
    let choices = latest_choices(book);
    let answered_since = |chosen: &Chosen| {
        let mut marks = book.marks();
        marks.any(|(a, part)| part.home == chosen.home && a.at > chosen.at && !a.guess)
    };
    let aside = choices
        .iter()
        .filter(|chosen| chosen.choice == Choice::SetAside);
    let aside = aside.filter(|chosen| !answered_since(chosen));
    let aside: Vec<&str> = aside.map(|chosen| &*chosen.home).take(LISTED).collect();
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
    newest.filter(|chosen| seen.insert(&chosen.home)).collect()
}

fn cut_with_no_test_named(schedule: &Schedule, choices: &[&Chosen]) -> Vec<String> {
    let Some(target) = schedule.target else {
        return Vec::new();
    };
    let map = &schedule.book.course.map;
    let in_scope = |item: &String| {
        target.scope.is_empty() || target.scope.contains(item) || map.item(item).is_none()
    };
    let mut lines: Vec<String> = choices
        .iter()
        .filter(|chosen| chosen.choice == Choice::Cut && chosen.target.is_none())
        .filter(|chosen| !target.cut.contains(&chosen.home) && in_scope(&chosen.home))
        .take(LISTED)
        .map(|chosen| format!("- {}: {}", map.named(&chosen.home), cut_words(chosen)))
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

fn answered<'a>(book: &'a Book, committed: &Committed) -> Vec<&'a Answer> {
    let answers = committed.answers.iter();
    answers.filter_map(|no| book.answer(*no)).collect()
}

fn corrected<'a>(book: &'a Book, committed: &Committed) -> Vec<(&'a Answer, Vec<&'a Part>)> {
    let mut found: BTreeMap<i64, (&Answer, Vec<&Part>)> = BTreeMap::new();
    for fix in &committed.corrected {
        if let Some(answer) = book.answer(fix.answer) {
            let fixed = &mut found.entry(answer.no).or_insert((answer, Vec::new())).1;
            fixed.extend(answer.parts.iter().filter(|part| part.item == fix.item));
        }
    }
    found.into_values().collect()
}

fn tell_learner(book: &Book, committed: &Committed) -> Option<String> {
    let paper = committed.answers.len() > 1;
    let only_the_source = |answer: &Answer, parts: &[&Part]| {
        let passed = |part: &&Part| part.mark != Mark::Right || part.outcome == Outcome::Pass;
        let met = |part: &Part| {
            book.last_shown(&part.item, answer.turn, answer.task)
                .is_some()
        };
        let would = |part: &&Part| part.why == SOURCE_NOT_SAID && (paper || met(part));
        !parts.iter().any(passed) && parts.iter().any(would)
    };
    let answered = answered(book, committed).into_iter().map(|answer| {
        let parts: Vec<&Part> = answer.parts.iter().collect();
        (answer, answer.reference.clone(), parts)
    });
    let corrected = corrected(book, committed).into_iter();
    let corrected = corrected.map(|(answer, parts)| (answer, None, parts));
    let all: Vec<_> = answered.chain(corrected).collect();
    let names = all
        .iter()
        .filter(|(answer, _, parts)| only_the_source(answer, parts));
    let names = names.map(|(_, question, parts)| {
        let items = || parts.iter().map(|part| &*part.item).collect::<Vec<_>>();
        question.clone().unwrap_or_else(|| items().join(", "))
    });
    let names: Vec<String> = names.collect();
    match names.len() {
        0 => None,
        _ if all.len() == 1 => Some(IF_FROM_MEMORY.to_owned()),
        _ => Some(format!("{}: {IF_FROM_MEMORY}", names.join(", "))),
    }
}

fn recorded(answers: &[&Answer]) -> Vec<String> {
    let mut lines = Vec::new();
    for answer in answers {
        let question = answer.reference.as_ref().filter(|_| answers.len() > 1);
        let head = question
            .map(|question| format!("{question}: "))
            .unwrap_or_default();
        let sure = answer.sure.map(|sure| format!(" ({})", wire(sure)));
        let sure = sure.unwrap_or_default();
        lines.extend(answer.parts.iter().map(|part| {
            let (mark, decided) = (wire(part.mark), decided(part));
            format!("{head}{} {mark}{sure}: {decided}", part.item)
        }));
    }
    let mut unsaid = lines.iter_mut();
    if let Some(line) = unsaid.find(|line| line.ends_with(SOURCE_NOT_SAID)) {
        line.push_str("; if the learner says it was, send correct with source closed");
    }
    lines
}

fn named_items(answers: &[&Answer], committed: &Committed, request: &TurnRequest) -> Vec<String> {
    let marks = answers.iter().flat_map(|answer| &answer.parts);
    let mut named: Vec<String> = marks.map(|part| part.item.clone()).collect();
    if let Some(reply) = &request.reply {
        named.extend(reply.explained_items());
        let task = reply.task.as_ref().map(|task| &task.items);
        let shown = [&reply.hinted, &reply.worked, &reply.read]
            .into_iter()
            .chain(task);
        named.extend(shown.flatten().cloned());
    }
    named.extend(committed.corrected.iter().map(|fix| fix.item.clone()));
    named.extend(committed.disputed.iter().map(|one| one.item.clone()));
    let mut seen = BTreeSet::new();
    named.retain(|item| seen.insert(item.clone()));
    named.truncate(4);
    named
}

fn risks(schedule: &Schedule, answers: &[&Answer], request: &TurnRequest) -> Vec<String> {
    let book = schedule.book;
    let task = request.reply.iter().filter_map(|reply| reply.task.as_ref());
    let set = task.flat_map(|task| &task.items);
    let set = set.chain(request.opening.iter().flat_map(|opening| &opening.items));
    let marks = answers.iter().flat_map(|answer| &answer.parts);
    let missed = marks
        .filter(|part| part.outcome == Outcome::Missed && !part.is_slip())
        .flat_map(|part| book.course.map.used_by(&part.item));
    let mut seen = BTreeSet::new();
    set.map(String::as_str)
        .chain(missed)
        .filter(|item| seen.insert(*item))
        .filter_map(|item| {
            let unsure = book.unsure_under([item]);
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

pub(super) fn answer_ids<'a>(answers: impl Iterator<Item = &'a Answer>) -> Option<(String, Value)> {
    let answers: Vec<&Answer> = answers.collect();
    match &answers[..] {
        [] => None,
        [only] => Some(("answer".to_owned(), json!(only.id))),
        several => {
            let id = |answer: &&Answer| json!({"ref": answer.reference, "answer": answer.id});
            Some(("answers".to_owned(), several.iter().map(id).collect()))
        }
    }
}

pub(crate) fn result(schedule: &Schedule, committed: &Committed, request: &TurnRequest) -> Value {
    let book = schedule.book;
    let mut out = Map::new();
    let mut say = |key: &str, value: Option<Value>| {
        out.extend(value.map(|value| (key.to_owned(), value)));
    };
    let some = |list: Vec<String>| (!list.is_empty()).then(|| json!(list));
    say("turn", Some(json!(committed.turn_id)));
    let answers = answered(book, committed);
    say("recorded", some(recorded(&answers)));
    if let Some((name, ids)) = answer_ids(answers.iter().copied()) {
        say(&name, Some(ids));
    }
    let fixes = committed.corrected.iter().filter_map(|fix| {
        let answer = book.answer(fix.answer)?;
        let (item, id) = (&fix.item, &answer.id);
        if fix.no_answer {
            return Some(format!("{item} in {id} {NO_ANSWER}"));
        }
        let part = answer.parts.iter().find(|part| part.item == *item)?;
        let (mark, decided) = (wire(part.mark), decided(part));
        Some(format!("{item} in {id} now {mark}: {decided}"))
    });
    say("corrected", some(fixes.collect()));
    let disputed = committed.disputed.iter().map(|one| {
        let note = one
            .note
            .as_ref()
            .map(|note| format!(", note: {}", clip(note, 200)));
        let note = note.unwrap_or_default();
        format!(
            "{} in {}: marked {}{note}",
            one.item,
            one.answer,
            wire(one.mark)
        )
    });
    let disputed = some(disputed.collect());
    say(
        "disputed",
        disputed.map(|marks| json!({"marks": marks, "note": DISPUTED})),
    );
    say(
        "tell_learner",
        tell_learner(book, committed).map(Value::from),
    );
    let sure = |one: &&&Answer| one.sure == Some(Sureness::Sure) && !one.guess;
    let sure_and_wrong = answers
        .iter()
        .filter(sure)
        .flat_map(|answer| &answer.parts)
        .filter(|part| part.mark != Mark::Right && !part.is_slip())
        .map(|part| part.item.clone());
    say("hypercorrection", some(sure_and_wrong.collect()));
    say("exam_wrapper", exam_wrapper(schedule, request));
    let open = book.open_task(&committed.thread);
    say(
        "open_task",
        open.map(|task| json!(task_words(book, task, true))),
    );
    say("foundation_risk", some(risks(schedule, &answers, request)));
    let mut items = Map::new();
    for item in named_items(&answers, committed, request) {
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
    let in_sitting = book
        .turns
        .iter()
        .filter(|turn| turn.at >= book.since)
        .count();
    if !committed.amended && (committed.first || in_sitting <= 1) {
        say(
            "state",
            Some(json!(state_lines(schedule, &committed.thread))),
        );
    }
    Value::Object(out)
}
