use std::collections::BTreeSet;

use super::book::Book;
use super::turn::{
    AnswerKind, AnswerRecord, Opening, PLANNER_BRIEF_BYTES, TurnRequest, day_in, kept_words,
};
use crate::ids::ItemId;

const AT_MOST: usize = 40;
const NOTICED_AT_MOST: usize = 12;
const OPENINGS_AT_MOST: usize = 12;
const LINE_BYTES: usize = 400;
const REF_BYTES: usize = 200;
const TASK_BYTES: usize = 2000;
const KEY_BYTES: usize = 4000;

pub(crate) const EXPLAINED_FIRST: &str = "turn: the reply sets a task, so say what it explained first: list the items it explained or showed in reply.explained, or send an empty list when the task is asked cold.";
const NAME_ITEMS: &str = "turn: an answer names each item it used, with its mark: a course map item id, or with no course map yet a short id of your own for the idea, such as variance-definition. Send this turn again with them.";
pub(super) const SAT_ON_DAY: &str = "turn: sat_on is the day the test was sat, as YYYY-MM-DD";

fn ensure(holds: bool, or_say: impl Into<String>) -> Result<(), String> {
    if holds { Ok(()) } else { Err(or_say.into()) }
}

fn blank(text: &str) -> bool {
    text.trim().is_empty()
}

pub(super) fn check_shape(request: &TurnRequest) -> Result<(), String> {
    if let Some(plan) = &request.plan {
        let slug = plan.target.trim();
        let plain = |c: char| matches!(c, 'a'..='z' | '0'..='9' | '-' | '_');
        ensure(
            (1..=64).contains(&slug.len()) && slug.chars().all(plain),
            "turn: plan.target is the target's slug, such as midterm-1",
        )?;
        ensure(
            !blank(&plan.brief) && plan.brief.len() <= PLANNER_BRIEF_BYTES,
            format!("turn: plan.brief holds the brief, at most {PLANNER_BRIEF_BYTES} bytes"),
        )?;
    }
    let mut fixes = request.correct.iter();
    ensure(
        !fixes.any(|fix| blank(&fix.answer) || blank(&fix.item)),
        "turn: a correction names the answer id and the item",
    )?;
    ensure(
        request.noticed.len() <= NOTICED_AT_MOST,
        format!("turn: at most {NOTICED_AT_MOST} entries in noticed, one an item"),
    )?;
    for noticed in &request.noticed {
        ensure(
            !blank(&noticed.words) && noticed.words.len() <= LINE_BYTES,
            format!(
                "turn: noticed says what the message showed on {} in one line, at most {LINE_BYTES} bytes",
                noticed.item
            ),
        )?;
    }
    let explained = request
        .reply
        .iter()
        .filter_map(|reply| reply.explained.as_ref());
    ensure(
        !explained.flatten().any(|one| one.form.len() > LINE_BYTES),
        format!("turn: the form of an explanation is a few words, at most {LINE_BYTES} bytes"),
    )?;
    ensure(
        !request.dispute.iter().any(|dispute| blank(&dispute.item)),
        "turn: a disputed mark names the item",
    )?;
    ensure(
        request.dispute.len() <= AT_MOST,
        format!("turn: at most {AT_MOST} disputed marks in one turn"),
    )?;
    ensure(
        request.opening.is_empty() || !request.end_sitting,
        "turn: opening tasks are written when a sitting begins, before they are posed; end_sitting takes none",
    )?;
    ensure(
        request.opening.len() <= OPENINGS_AT_MOST,
        format!("turn: at most {OPENINGS_AT_MOST} opening tasks"),
    )?;
    request.opening.iter().try_for_each(check_opening)?;
    ensure(
        request.answers.len() <= AT_MOST,
        format!("turn: at most {AT_MOST} answers in one turn"),
    )?;
    let mut questions = BTreeSet::new();
    for answer in &request.answers {
        let question = answer.question();
        ensure(
            request.answers.len() == 1 || question.is_some(),
            "turn: with several answers, each names its question in ref, such as q3 or the map's task.mocka.q3",
        )?;
        if let Some(question) = question {
            ensure(
                question.len() <= REF_BYTES,
                format!("turn: a ref is a question's id, at most {REF_BYTES} bytes"),
            )?;
            ensure(
                questions.insert(question),
                format!(
                    "turn: {question} is answered twice in one turn; give each question one entry, with the lower mark where two parts asked the same item"
                ),
            )?;
        }
        check_answer(answer)?;
    }
    if let Some(reply) = &request.reply
        && let Some(task) = &reply.task
    {
        ensure(reply.explained.is_some(), EXPLAINED_FIRST)?;
        ensure(
            !task.items.is_empty(),
            "turn: a task names the items it asks the learner to use",
        )?;
        ensure(!blank(&task.reference), "turn: a task has a ref")?;
        ensure(
            task.text
                .as_ref()
                .is_none_or(|text| text.len() <= TASK_BYTES),
            format!(
                "turn: the text of task {} is longer than a task ({TASK_BYTES} bytes)",
                task.reference.trim()
            ),
        )?;
    }
    let text = request.learner_text.as_ref();
    ensure(
        text.is_none_or(|text| text.len() <= crate::message::TEXT_BYTES),
        "turn: learner_text is too long for one message",
    )
}

fn check_opening(opening: &Opening) -> Result<(), String> {
    let Opening {
        reference,
        items,
        text,
        key,
        ..
    } = opening;
    ensure(
        !blank(reference) && !items.is_empty(),
        "turn: an opening task has a ref and the items it asks",
    )?;
    ensure(
        !blank(text) && !blank(key),
        format!("turn: opening task {reference} needs its text and its key"),
    )?;
    ensure(
        text.len() <= TASK_BYTES && key.len() <= KEY_BYTES,
        format!(
            "turn: opening task {reference} is longer than a task ({TASK_BYTES} bytes) or its key longer than {KEY_BYTES}"
        ),
    )
}

fn check_answer(answer: &AnswerRecord) -> Result<(), String> {
    let test = answer.kind == AnswerKind::Test;
    ensure(!answer.items.is_empty(), NAME_ITEMS)?;
    ensure(
        !test || kept_words(answer.test.as_deref()).is_some(),
        "turn: marks from a real test name the test in test",
    )?;
    ensure(
        !test || !answer.guess,
        "turn: a real test is sat, not guessed before teaching: send a test mark without guess, or a guess as practice",
    )?;
    if let Some(sat_on) = &answer.sat_on {
        ensure(
            test,
            "turn: sat_on is the day a real test was sat, so it goes only with kind test",
        )?;
        ensure(day_in(sat_on).is_some(), SAT_ON_DAY)?;
    }
    let place = answer.question().map(|question| format!(" in {question}"));
    let place = place.unwrap_or_default();
    let mut seen = BTreeSet::new();
    for part in &answer.items {
        let item = &part.item;
        ensure(
            seen.insert(item),
            format!("turn: {item} is marked twice{place} in one answer"),
        )?;
        ensure(
            part.note
                .as_ref()
                .is_none_or(|note| note.len() <= LINE_BYTES),
            format!("turn: the note on {item} is longer than one line ({LINE_BYTES} bytes)"),
        )?;
    }
    ensure(
        answer.items.len() <= AT_MOST,
        format!("turn: an answer names at most {AT_MOST} items"),
    )
}

enum Place {
    Known,
    Removed,
    Unknown,
}

fn place(book: &Book, id: &str) -> Place {
    let answered = || book.marks().any(|(_, part)| part.item == id);
    if book.view.has_no_map()
        || book.view.items.contains_key(id)
        || book.moves.moved_to(id).is_some()
    {
        Place::Known
    } else if book.view.retired.contains(id) || book.moves.gone(id) {
        Place::Removed
    } else if answered() {
        Place::Known
    } else {
        Place::Unknown
    }
}

pub(super) fn place_items(book: &Book, request: &mut TurnRequest) -> Result<Vec<String>, String> {
    let on_map = |id: &str| book.view.items.contains_key(id);
    let follow = |id: &mut String| {
        if let Some(to) = book.moves.moved_to(id).filter(|_| !on_map(id)) {
            *id = to;
        }
    };
    request.each_item(follow);
    let openings = request
        .opening
        .iter_mut()
        .flat_map(|opening| &mut opening.items);
    let noticed = request.noticed.iter_mut().map(|noticed| &mut noticed.item);
    openings.chain(noticed).for_each(follow);
    let mut told = Vec::new();
    request.noticed.retain(|one| {
        let why = match ItemId::parse(&one.item).map(|id| place(book, &id)) {
            Ok(Place::Known) => return true,
            Err(_) => "not an item id",
            Ok(Place::Removed) => "removed from the course map",
            Ok(Place::Unknown) => "not on the course map",
        };
        let near = match book.view.has_no_map() {
            true => Vec::new(),
            false => crate::course_map::nearest_items(&book.view.items, &one.item, 3),
        };
        let near: Vec<String> = near.iter().map(|id| book.view.named(id)).collect();
        let next = if near.is_empty() {
            "find its id with course_map read".to_owned()
        } else {
            format!("nearest: {}", near.join("; "))
        };
        told.push(format!(
            "noticed on {:?} was not kept: {why}; send it again with the next turn on a map item, {next}",
            one.item.trim()
        ));
        false
    });
    check_shape(request)?;
    let mut ids = BTreeSet::new();
    let mut bad = None;
    request.each_item(|item| match ItemId::parse(item) {
        Ok(id) => drop(ids.insert(id)),
        Err(why) => bad = bad.take().or(Some(why)),
    });
    if let Some(why) = bad {
        return Err(format!("turn: {why}"));
    }
    let (mut removed, mut unknown): (Vec<&str>, Vec<&str>) = Default::default();
    for id in &ids {
        match place(book, id) {
            Place::Known => {}
            Place::Removed => removed.push(id),
            Place::Unknown => unknown.push(id),
        }
    }
    let mut why = Vec::new();
    if !removed.is_empty() {
        why.push(format!(
            "turn: removed from the course map: {}. Its answers stay in the record, but it is no longer asked; use the map's item ids (course_map read).",
            removed.join(", ")
        ));
    }
    if !unknown.is_empty() {
        why.push(format!(
            "turn: not on the course map: {}. Use the map's item ids (course_map read), or add the item with course_map write first.",
            unknown.join(", ")
        ));
    }
    ensure(why.is_empty(), why.join(" "))?;
    Ok(told)
}
