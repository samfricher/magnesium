use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use super::adapt::PlanEvidence;
use super::book::{Answer, Book, Part};
use super::schedule::{Schedule, current_target};
use super::turn::{Choice, ErrorKind, Help, Mark, Sureness, wire};
use super::{adapt, facts, noticed};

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
    pub(crate) noticed: Option<Value>,
    pub(crate) steps: usize,
    pub(crate) due: bool,
    pub(crate) facts: String,
}

#[derive(Debug, Default)]
pub(crate) struct Evidence {
    pub(crate) items: BTreeMap<String, ItemEvidence>,
    pub(crate) practice_at: Vec<i64>,
    pub(crate) marks: PlanEvidence,
}

fn earlier(was: Option<i64>, at: i64) -> Option<i64> {
    Some(was.map_or(at, |was| was.min(at)))
}

fn count(entry: &mut ItemEvidence, answer: &Answer, part: &Part) {
    entry.first_ms = earlier(entry.first_ms, answer.at);
    entry.last_ms = entry.last_ms.max(Some(answer.at));
    if answer.is_test() {
        let test = answer.test.clone().unwrap_or_default();
        entry.tests.push((test, wire(&part.mark), answer.at));
        return;
    }
    entry.answers += 1;
    match &*part.outcome {
        "pass" => entry.passes += 1,
        "practised" => entry.practised += 1,
        "helped" => entry.helped += 1,
        "missed" => entry.missed += 1,
        _ => {}
    }
}

pub(crate) fn read(book: &Book, viewed: Option<&str>) -> Evidence {
    let mut evidence = Evidence {
        marks: adapt::read(book, None),
        ..Evidence::default()
    };
    let marked: BTreeSet<&String> = book.marks().map(|(_, part)| &part.home).collect();
    for home in marked {
        let mut marks = book.counted(home);
        marks.sort_by_key(|(answer, _)| answer.at);
        let entry = evidence.items.entry(home.clone()).or_default();
        for (answer, part) in &marks {
            count(entry, answer, part);
        }
        let noted = book.on(home);
        let noted = noted.filter(|(answer, part)| part.note.is_some() && !answer.recalled(part));
        entry.note = noted.last().and_then(|(_, part)| part.note.clone());
    }
    let mut shown: BTreeMap<&str, (usize, i64)> = BTreeMap::new();
    for touch in &book.touches {
        let (count, last) = shown.entry(&touch.item).or_default();
        *count += 1;
        *last = book.turn(touch.turn).at.max(*last);
    }
    for (item, (count, last)) in shown {
        let entry = evidence.items.entry(book.moves.home(item)).or_default();
        entry.shown += count;
        entry.last_shown_ms = entry.last_shown_ms.max(Some(last));
        entry.first_ms = earlier(entry.first_ms, last);
    }
    for chosen in &book.choices {
        let entry = evidence.items.entry(chosen.home.clone()).or_default();
        entry.choice = (chosen.choice != Choice::Back).then(|| wire(&chosen.choice));
    }
    let practice = book.answers.iter().filter(|answer| !answer.is_test());
    evidence.practice_at = practice.map(|answer| answer.at).collect();
    evidence.practice_at.sort_unstable();
    let mut forms = noticed::forms(book);
    let seen = book
        .items()
        .iter()
        .filter(|(_, history)| !history.seen.is_empty());
    let told: BTreeSet<String> = seen
        .map(|(item, _)| item)
        .chain(forms.keys())
        .cloned()
        .collect();
    let nothing = Default::default();
    for item in told {
        let history = book.items().get(&item).unwrap_or(&nothing);
        let forms = forms.remove(&item).unwrap_or_default();
        let entry = evidence.items.entry(item).or_default();
        entry.steps = history.events.iter().filter(|event| event.step).count();
        entry.noticed = Some(noticed::to_json(book, history, &forms));
    }
    let slug = viewed
        .map(str::to_owned)
        .or_else(|| current_target(book, None));
    let plan = Schedule::of(book, slug.as_deref());
    for (item, entry) in &mut evidence.items {
        entry.due = plan
            .items
            .get(&**item)
            .is_some_and(|plan| plan.due_on(book.today));
        entry.facts = facts::phrase(book, item);
    }
    evidence
}

struct Errors<'a> {
    slips: Vec<(&'a Answer, &'a Part)>,
    gaps: usize,
    unsaid: usize,
}

fn errors_in<'a>(book: &'a Book) -> Errors<'a> {
    let mut missed = book.marks_by_time();
    missed.retain(|(answer, part)| {
        part.mark != Mark::Right && answer.help == Help::None && !answer.guess
    });
    missed.sort_by_key(|(answer, part)| (Reverse((answer.at, answer.no)), part.sent));
    let count = |kind| missed.iter().filter(|(_, part)| part.error == kind).count();
    Errors {
        gaps: count(Some(ErrorKind::Gap)),
        unsaid: count(None),
        slips: missed
            .into_iter()
            .filter(|(_, part)| part.is_slip())
            .collect(),
    }
}

pub(crate) fn errors(book: &Book) -> Value {
    let Errors {
        slips,
        gaps,
        unsaid,
    } = errors_in(book);
    let latest = slips.iter().take(5).map(|(answer, part)| {
        json!({
            "item": part.item,
            "title": book.view.items.get(&part.item),
            "note": part.note,
            "day": answer.day.to_string(),
        })
    });
    let latest: Vec<Value> = latest.collect();
    json!({"slips": slips.len(), "gaps": gaps, "unsaid": unsaid, "latest_slips": latest})
}

pub(crate) fn errors_line(book: &Book) -> Option<String> {
    let Errors {
        slips,
        gaps,
        unsaid,
    } = errors_in(book);
    let latest = slips.iter().take(3).map(|(_, part)| {
        let name = book.view.items.get(&part.item).unwrap_or(&part.item);
        match &part.note {
            Some(note) => format!("{name} ({note})"),
            None => name.clone(),
        }
    });
    let latest = latest.collect::<Vec<_>>().join("; ");
    (!slips.is_empty()).then(|| {
        format!(
            "Answers not right, with no help, so far: {} from a slip (the right method, with an arithmetic, sign or copying error), {gaps} from a gap, {unsaid} with no kind said. Latest slips: {latest}.",
            slips.len()
        )
    })
}

pub(crate) const LATER_CHECKS_FOR_A_SENTENCE: u64 = 7;

pub(crate) fn sure_later(sureness: &Value) -> Option<Value> {
    let mut levels = sureness.as_array()?.iter();
    let sure = levels.find(|row| row["said"] == "sure")?;
    let asked = sure["asked_later"].as_u64()?;
    (asked >= LATER_CHECKS_FOR_A_SENTENCE).then(|| json!({"asked": asked, "held": sure["held"]}))
}

pub(crate) fn sureness(book: &Book) -> Value {
    let mut marked = book.marks_by_time();
    marked.retain(|(answer, _)| !answer.is_test() && !answer.guess);
    let mut out = Vec::new();
    for level in [Sureness::Sure, Sureness::Unsure, Sureness::Guess] {
        let (mut parts, mut right, mut asked_later, mut held) = (0, 0, 0, 0);
        for (at, (answer, part)) in marked.iter().enumerate() {
            if answer.sure != Some(level) {
                continue;
            }
            parts += 1;
            right += i32::from(part.mark == Mark::Right);
            let mut later = marked[at + 1..].iter();
            let again = later.find(|(a, other)| other.item == part.item && a.day > answer.day);
            if let Some((answer, part)) = again {
                asked_later += 1;
                held += i32::from(answer.recalled(part));
            }
        }
        if parts > 0 {
            out.push(json!({"said": level, "parts": parts, "right": right, "asked_later": asked_later, "held": held}));
        }
    }
    Value::Array(out)
}
