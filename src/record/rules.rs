use std::collections::BTreeMap;

use super::book::{Answer, Book, Rows};
use super::state::Moves;
use super::turn::{AnswerKind, ErrorKind, Help, Mark, Posed, SourceState, day_in, wire};
use crate::attempts::local_time;
use crate::study_day::{PassWait, Rollover, earliest_pass_ms, pass_wait};

pub(crate) const SOURCE_NOT_SAID: &str = "nobody said whether it was from memory";
pub(super) const FOREVER: i64 = 1 << 50;
pub(crate) const NO_ANSWER: &str = "taken out: it was no answer";
const GUESSED: &str = "a guess asked for before teaching: it earns no pass and clears none";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Verdict {
    pub(crate) outcome: &'static str,
    pub(crate) why: String,
    pub(crate) error: Option<ErrorKind>,
    pub(crate) if_from_memory: bool,
    pub(crate) first_met: bool,
}

impl Verdict {
    pub(crate) fn is_slip(&self) -> bool {
        self.error == Some(ErrorKind::Slip)
    }
}

#[derive(Clone, Debug)]
pub(super) struct Fix {
    pub(super) answer: i64,
    pub(super) item: String,
    pub(super) mark: Mark,
    pub(super) no_answer: bool,
    pub(super) error: Option<ErrorKind>,
    pub(super) source: Option<SourceState>,
    pub(super) at_ms: i64,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Met {
    Taught,
    Asked(i64),
    Answered,
    Tested,
}

struct Meeting {
    turn: i64,
    at_ms: i64,
    how: Met,
}

struct Marked {
    mark: Mark,
    error: Option<ErrorKind>,
    pass: bool,
    slip: bool,
}

impl Marked {
    fn of(
        kind: AnswerKind,
        help: Help,
        mark: Mark,
        outcome: &str,
        error: Option<ErrorKind>,
    ) -> Self {
        let right = mark == Mark::Right;
        Self {
            mark,
            error,
            pass: outcome == "pass" || (kind == AnswerKind::Test && right),
            slip: !right && help == Help::None && error == Some(ErrorKind::Slip),
        }
    }
}

#[derive(Default)]
struct Reply {
    at_ms: i64,
    taught: Vec<(String, String)>,
}

#[derive(Default)]
pub(super) struct Past {
    pub(super) own_ids: bool,
    moves: Moves,
    met: BTreeMap<String, Vec<Meeting>>,
    replies: BTreeMap<i64, Reply>,
    tasks: BTreeMap<i64, i64>,
    answers: BTreeMap<i64, Answer>,
    marks: BTreeMap<String, BTreeMap<(i64, i64, String), Marked>>,
}

pub(super) const ASKED: &str = "SELECT i.item, i.task_no, coalesce(
    (SELECT n.turn_no FROM turns n
      WHERE n.thread = k.thread AND n.turn_no BETWEEN k.turn_no AND coalesce(k.closed_turn, n.turn_no)
        AND (EXISTS(SELECT 1 FROM json_each(n.record_json, '$.reply.task.items') j WHERE j.value = i.item)
          OR EXISTS(SELECT 1 FROM amendments m, json_each(m.record_json, '$.reply.task.items') j
                     WHERE m.turn_no = n.turn_no AND j.value = i.item))
      ORDER BY n.turn_no LIMIT 1), k.turn_no), t.at_ms
  FROM task_items i JOIN tasks k ON k.task_no = i.task_no JOIN turns t ON t.turn_no = k.turn_no";

impl Past {
    pub(super) fn of(book: &Book) -> Self {
        let mut past = Self {
            own_ids: book.view.has_no_map(),
            ..Self::taught(book)
        };
        for (item, task, turn, at_ms) in &book.asked {
            past.meet(item, *turn, *at_ms, Met::Asked(*task));
        }
        for (answer, part) in book.marks() {
            past.meet(&part.item, answer.turn, answer.at, Met::by(answer.kind));
            let marked = Marked::of(
                answer.kind,
                answer.help,
                part.mark,
                &part.outcome,
                part.error,
            );
            past.keep(&part.item, (answer.at, answer.no), marked);
        }
        past.answers = book
            .answers
            .iter()
            .map(|answer| (answer.no, answer.clone()))
            .collect();
        past
    }

    pub(super) fn taught(rows: &Rows) -> Self {
        let mut past = Self {
            moves: rows.moves.clone(),
            ..Self::default()
        };
        for touch in &rows.touches {
            let at_ms = rows.turn(touch.turn).at;
            past.meet(&touch.item, touch.turn, at_ms, Met::Taught);
            let reply = past.replies.entry(touch.turn).or_default();
            reply.at_ms = at_ms;
            reply.taught.push((touch.home.clone(), touch.how.clone()));
        }
        past.tasks = rows.tasks.iter().map(|task| (task.no, task.turn)).collect();
        past
    }

    pub(super) fn meet(&mut self, item: &str, turn: i64, at_ms: i64, how: Met) {
        let meeting = Meeting { turn, at_ms, how };
        let home = self.moves.home(item);
        self.met.entry(home).or_default().push(meeting);
    }

    fn keep(&mut self, item: &str, (at, answer): (i64, i64), marked: Marked) {
        self.marks
            .entry(self.moves.home(item))
            .or_default()
            .insert((at, answer, item.to_owned()), marked);
    }

    pub(super) fn give(&mut self, answer: Answer) {
        self.answers.insert(answer.no, answer);
    }

    fn marked(&self, answer: i64, item: &str) -> Option<&Marked> {
        let at = self.answers.get(&answer)?.at;
        let marks = self.marks.get(&self.moves.home(item))?;
        marks.get(&(at, answer, item.to_owned()))
    }

    fn meetings(&self, item: &str) -> &[Meeting] {
        let met = self.met.get(&self.moves.home(item));
        met.map_or(&[], Vec::as_slice)
    }

    pub(super) fn last_shown(&self, item: &str, before: i64, except: Option<i64>) -> Option<i64> {
        self.meetings(item)
            .iter()
            .filter(|met| met.turn < before && met.how != Met::Tested)
            .filter(|met| except.is_none_or(|task| met.how != Met::Asked(task)))
            .map(|met| met.at_ms)
            .max()
    }

    pub(super) fn named_beside(
        &self,
        item: &str,
        task: Option<i64>,
        now_ms: i64,
    ) -> Option<String> {
        let task = task.filter(|_| self.own_ids)?;
        let meetings = self.meetings(item);
        let posed = *self.tasks.get(&task)?;
        let reply = self.replies.get(&posed)?;
        let home = self.moves.home(item);
        let (other, how) = reply.taught.iter().find(|(other, _)| *other != home)?;
        let known = meetings.iter().any(|met| {
            let answered = matches!(met.how, Met::Answered | Met::Tested);
            met.turn < posed || (met.turn == posed && answered)
        });
        if known || pass_wait(Some(reply.at_ms), now_ms, Rollover::current()).is_open() {
            return None;
        }
        let how = match how.as_str() {
            "hinted" => "hinted at",
            "worked" => "worked",
            "read" => "set reading on",
            _ => "explained",
        };
        Some(format!(
            "first named in the reply at {} that {how} {other}: with no course map the record cannot tell the two apart",
            clock(reply.at_ms)
        ))
    }

    fn second_slip(&self, item: &str, (at, answer): (i64, i64)) -> bool {
        let before = (at, answer, String::new());
        let earlier = self.marks.get(&self.moves.home(item)).into_iter();
        earlier
            .flat_map(|marks| marks.range(..before.clone()))
            .fold(false, |open, (_, one)| !one.pass && (open || one.slip))
    }

    fn judge(
        &self,
        answer: i64,
        item: &str,
        mark: Mark,
        said: Option<ErrorKind>,
        now_ms: i64,
    ) -> Verdict {
        let given = &self.answers[&answer];
        let slipped = said == Some(ErrorKind::Slip) && given.help == Help::None;
        let error = match said {
            _ if given.guess || mark == Mark::Right => None,
            Some(_) if slipped && self.second_slip(item, (given.at, answer)) => {
                Some(ErrorKind::Gap)
            }
            said => said,
        };
        let verdict = |outcome, why: String| Verdict {
            outcome,
            why,
            error,
            if_from_memory: false,
            first_met: false,
        };
        if given.kind == AnswerKind::Test {
            let test = given.test.as_deref().unwrap_or("a real test");
            return verdict("test", format!("marked on {test}"));
        }
        if given.guess {
            return verdict("practised", GUESSED.into());
        }
        if given.help != Help::None {
            return verdict("helped", format!("help given: {}", wire(&given.help)));
        }
        if mark != Mark::Right {
            let kind = match error {
                Some(ErrorKind::Gap) if slipped => "a gap, the second slip with no pass in between",
                Some(ErrorKind::Slip) => "a slip",
                Some(ErrorKind::Gap) => "a gap",
                None => "no kind said, so it counts as a gap",
            };
            return verdict("missed", format!("{}, {kind}", wire(&mark)));
        }
        if given.posed == Posed::StepSupplied {
            return verdict("practised", "the task supplied a step it tests".into());
        }
        let shown = self.last_shown(item, given.turn, given.task);
        if let Some(why) = self.too_soon(given, item, shown, now_ms) {
            return verdict("practised", why);
        }
        match given.source {
            None => Verdict {
                if_from_memory: true,
                first_met: shown.is_none(),
                ..verdict("practised", SOURCE_NOT_SAID.into())
            },
            Some(SourceState::Open) => verdict("practised", "the source was open".into()),
            Some(SourceState::Peeked) => verdict("practised", "the source was peeked".into()),
            Some(SourceState::Closed) => verdict(
                "pass",
                match shown.map(crate::study_day::local_day) {
                    Some(day) => format!("from a blank page, last shown or asked {day}"),
                    None => "from a blank page, never shown or asked before".into(),
                },
            ),
        }
    }

    fn too_soon(
        &self,
        given: &Answer,
        item: &str,
        shown: Option<i64>,
        now_ms: i64,
    ) -> Option<String> {
        let rollover = Rollover::current();
        let why = match pass_wait(shown, given.at, rollover) {
            PassWait::SameDay { shown_ms } => {
                format!(
                    "shown or asked earlier the same day, at {}",
                    clock(shown_ms)
                )
            }
            PassWait::TooSoon { shown_ms } => format!(
                "shown or asked at {}, under 6 hours before: a pass needs a night's sleep and 6 hours between",
                clock(shown_ms)
            ),
            PassWait::Open => self.named_beside(item, given.task, given.at)?,
        };
        let from = earliest_pass_ms(given.at, rollover);
        Some(if from > now_ms {
            format!("{why}, so it can count from {}", moment(from, now_ms))
        } else {
            why
        })
    }

    pub(super) fn mark(
        &mut self,
        answer: i64,
        item: &str,
        mark: Mark,
        said: Option<ErrorKind>,
        now_ms: i64,
    ) -> Verdict {
        let verdict = self.judge(answer, item, mark, said, now_ms);
        let given = &self.answers[&answer];
        let marked = Marked::of(given.kind, given.help, mark, verdict.outcome, verdict.error);
        self.keep(item, (given.at, answer), marked);
        verdict
    }

    fn take_out(&mut self, answer: i64, item: &str) -> Verdict {
        let at = (self.answers[&answer].at, answer, item.to_owned());
        if let Some(marks) = self.marks.get_mut(&self.moves.home(item)) {
            marks.remove(&at);
        }
        Verdict {
            outcome: "practised",
            why: NO_ANSWER.into(),
            error: None,
            if_from_memory: false,
            first_met: false,
        }
    }

    pub(super) fn step_passes(&self, answer: i64, item: &str) -> bool {
        self.answers.get(&answer).is_some_and(|given| {
            let verdict = self.judge(answer, item, Mark::Right, None, given.at);
            matches!(verdict.outcome, "pass" | "test")
        })
    }

    pub(super) fn correct(&mut self, sent: &[Fix]) -> Vec<(Fix, Verdict)> {
        let sources: BTreeMap<i64, (SourceState, i64)> = sent
            .iter()
            .filter_map(|fix| Some((fix.answer, (fix.source?, fix.at_ms))))
            .collect();
        let mut all = sent.to_vec();
        for (&answer, &(source, at_ms)) in &sources {
            let items: Vec<String> = self
                .marks
                .values()
                .flatten()
                .filter(|((_, on, item), marked)| {
                    let named = |fix: &Fix| fix.answer == answer && fix.item == *item;
                    *on == answer && marked.mark == Mark::Right && !sent.iter().any(named)
                })
                .map(|((_, _, item), _)| item.clone())
                .collect();
            let whys = |past: &Self| -> Vec<String> {
                let why = |item: &String| past.judge(answer, item, Mark::Right, None, at_ms).why;
                items.iter().map(why).collect()
            };
            let was = whys(self);
            if let Some(given) = self.answers.get_mut(&answer) {
                given.source = Some(source);
            }
            let now = whys(self);
            for ((item, was), now) in items.into_iter().zip(was).zip(now) {
                if was != now {
                    all.push(Fix {
                        answer,
                        item,
                        mark: Mark::Right,
                        no_answer: false,
                        error: None,
                        source: None,
                        at_ms,
                    });
                }
            }
        }
        all.into_iter()
            .map(|mut fix| {
                if fix.no_answer {
                    let verdict = self.take_out(fix.answer, &fix.item);
                    return (fix, verdict);
                }
                fix.source = sources.get(&fix.answer).map(|(source, _)| *source);
                let before = self.marked(fix.answer, &fix.item);
                let kept = before
                    .filter(|marked| marked.mark == fix.mark)
                    .and_then(|marked| marked.error);
                let said = fix.error.or(kept);
                let verdict = self.mark(fix.answer, &fix.item, fix.mark, said, fix.at_ms);
                (fix, verdict)
            })
            .collect()
    }
}

impl Met {
    pub(super) fn by(kind: AnswerKind) -> Self {
        match kind {
            AnswerKind::Practice => Self::Answered,
            AnswerKind::Test => Self::Tested,
        }
    }
}

pub(super) fn clock(at_ms: i64) -> String {
    local_time(at_ms).get(11..).unwrap_or_default().to_owned()
}

fn moment(at_ms: i64, now_ms: i64) -> String {
    let day = |ms| day_in(&local_time(ms));
    let clock = clock(at_ms);
    match (day(at_ms), day(now_ms)) {
        (Some(at), Some(now)) if at == now => clock,
        (Some(at), Some(now)) if at.pred_opt() == Some(now) => format!("{clock} tomorrow"),
        (Some(at), _) => format!("{clock} on {at}"),
        _ => clock,
    }
}
