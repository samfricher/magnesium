use std::collections::BTreeMap;

use super::book::{Answer, Part, Rows};
use super::turn::{
    AnswerKind, ErrorKind, Help, How, ItemMark, Mark, Outcome, Posed, SourceState, day_in, wire,
};
use crate::attempts::local_time;
use crate::study_day::{PassWait, earliest_pass_ms, pass_wait};

pub(crate) const SOURCE_NOT_SAID: &str = "nobody said whether it was from memory";
pub(super) const FOREVER: i64 = 1 << 50;
pub(crate) const NO_ANSWER: &str = "taken out: it was no answer";
const GUESSED: &str = "a guess asked for before teaching: it earns no pass and clears none";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Verdict {
    pub(super) outcome: Outcome,
    pub(super) why: String,
    pub(super) error: Option<ErrorKind>,
}

impl Verdict {
    fn no_answer() -> Self {
        Self {
            outcome: Outcome::Practised,
            why: NO_ANSWER.into(),
            error: None,
        }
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
}

pub(super) const ASKED: &str = "SELECT i.item, i.task_no AS task, coalesce(
    (SELECT n.turn_no FROM turns n
      WHERE n.thread = k.thread AND n.turn_no BETWEEN k.turn_no AND coalesce(k.closed_turn, n.turn_no)
        AND (EXISTS(SELECT 1 FROM json_each(n.record_json, '$.reply.task.items') j WHERE j.value = i.item)
          OR EXISTS(SELECT 1 FROM amendments m, json_each(m.record_json, '$.reply.task.items') j
                     WHERE m.turn_no = n.turn_no AND j.value = i.item))
      ORDER BY n.turn_no LIMIT 1), k.turn_no) AS turn, t.at_ms AS at
  FROM task_items i JOIN tasks k ON k.task_no = i.task_no JOIN turns t ON t.turn_no = k.turn_no";

impl Rows {
    pub(super) fn own_ids(&self, turn: i64) -> bool {
        self.mapped_from.is_none_or(|from| turn < from)
    }

    pub(super) fn last_shown(&self, item: &str, before: i64, except: Option<i64>) -> Option<i64> {
        let home = self.moves.home(item);
        let taught = self.touches.iter();
        let taught = taught.filter(|touch| touch.home == home && touch.turn < before);
        let asked = self.asked.iter().filter(|asked| {
            asked.home == home && asked.turn < before && Some(asked.task) != except
        });
        let answered = self.on(&home).filter(|(answer, part)| {
            part.home == home && answer.turn < before && !answer.is_test()
        });
        taught
            .map(|touch| self.turn(touch.turn).at)
            .chain(asked.map(|asked| asked.at))
            .chain(answered.map(|(answer, _)| answer.at))
            .max()
    }

    pub(super) fn named_beside(
        &self,
        item: &str,
        task: Option<i64>,
        now_ms: i64,
    ) -> Option<String> {
        let posed = self.task(task)?.turn;
        let home = self.moves.home(item);
        let mut taught = self.touches.iter().filter(|touch| touch.turn == posed);
        let other = taught.find(|touch| touch.home != home)?;
        let reply_ms = self.turn(posed).at;
        let answered = |(answer, _): (&Answer, &Part)| answer.turn <= posed;
        if self.last_shown(item, posed, None).is_some()
            || self.on(&home).any(answered)
            || pass_wait(Some(reply_ms), now_ms).is_open()
        {
            return None;
        }
        let how = match other.how {
            How::Hinted => "hinted at",
            How::Worked => "worked",
            How::Read => "set reading on",
            How::Explained => "explained",
        };
        Some(format!(
            "first named in the reply at {} that {how} {}: with no course map the record cannot tell the two apart",
            clock(reply_ms),
            other.home
        ))
    }

    fn second_slip(&self, item: &str, given: &Answer) -> bool {
        let home = self.moves.home(item);
        let when = |answer: &Answer| (answer.at, answer.no);
        let mut earlier: Vec<_> = self.on(&home).collect();
        earlier.retain(|(answer, _)| when(answer) < when(given));
        earlier.sort_by_key(|(answer, _)| when(answer));
        earlier.into_iter().fold(false, |open, (answer, part)| {
            !answer.passed(part) && (open || answer.slipped(part))
        })
    }

    pub(super) fn judge(
        &self,
        given: &Answer,
        item: &str,
        mark: Mark,
        said: Option<ErrorKind>,
        now_ms: i64,
    ) -> Verdict {
        let slipped = said == Some(ErrorKind::Slip) && given.help == Help::None;
        let error = match said {
            _ if given.guess || mark == Mark::Right => None,
            Some(_) if slipped && self.second_slip(item, given) => Some(ErrorKind::Gap),
            said => said,
        };
        let verdict = |outcome, why: String| Verdict {
            outcome,
            why,
            error,
        };
        if given.kind == AnswerKind::Test {
            let test = given.test.as_deref().unwrap_or("a real test");
            return verdict(Outcome::Test, format!("marked on {test}"));
        }
        if given.guess {
            return verdict(Outcome::Practised, GUESSED.into());
        }
        if given.help != Help::None {
            return verdict(Outcome::Helped, format!("help given: {}", wire(given.help)));
        }
        if mark != Mark::Right {
            let kind = match error {
                Some(ErrorKind::Gap) if slipped => "a gap, the second slip with no pass in between",
                Some(ErrorKind::Slip) => "a slip",
                Some(ErrorKind::Gap) => "a gap",
                None => "no kind said, so it counts as a gap",
            };
            return verdict(Outcome::Missed, kind.into());
        }
        if given.posed == Posed::StepSupplied {
            return verdict(
                Outcome::Practised,
                "the task supplied a step it tests".into(),
            );
        }
        let shown = self.last_shown(item, given.turn, given.task);
        if let Some(why) = self.too_soon(given, item, shown, now_ms) {
            return verdict(Outcome::Practised, why);
        }
        match given.source {
            None => verdict(Outcome::Practised, SOURCE_NOT_SAID.into()),
            Some(SourceState::Open) => verdict(Outcome::Practised, "the source was open".into()),
            Some(SourceState::Peeked) => {
                verdict(Outcome::Practised, "the source was peeked".into())
            }
            Some(SourceState::Closed) => verdict(
                Outcome::Pass,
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
        let why = match pass_wait(shown, given.at) {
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
            PassWait::Open if self.own_ids(given.turn) => {
                self.named_beside(item, given.task, given.at)?
            }
            PassWait::Open => return None,
        };
        let from = earliest_pass_ms(given.at);
        Some(if from > now_ms {
            format!("{why}, so it can count from {}", moment(from, now_ms))
        } else {
            why
        })
    }

    pub(super) fn judged(&self, given: &Answer, sent: &ItemMark, now_ms: i64) -> Part {
        let verdict = self.judge(given, &sent.item, sent.mark, sent.error, now_ms);
        Part {
            answer: given.no,
            item: sent.item.clone(),
            mark: sent.mark,
            outcome: verdict.outcome,
            why: verdict.why,
            error: verdict.error,
            note: None,
            fix_note: None,
            corrected: false,
            home: self.moves.home(&sent.item),
        }
    }

    pub(super) fn step_passes(&self, given: &Answer, item: &str) -> bool {
        let verdict = self.judge(given, item, Mark::Right, None, given.at);
        matches!(verdict.outcome, Outcome::Pass | Outcome::Test)
    }

    fn part_mut(&mut self, answer: i64, item: &str) -> Option<&mut Part> {
        let at = self.answer_at(answer)?;
        let mut parts = self.answers[at].parts.iter_mut();
        parts.find(|part| part.item == item)
    }

    pub(super) fn correct(&mut self, sent: &[Fix], now_ms: i64) -> Vec<(Fix, Verdict)> {
        let mut all = sent.to_vec();
        let sources: BTreeMap<i64, SourceState> = sent
            .iter()
            .filter_map(|fix| Some((fix.answer, fix.source?)))
            .collect();
        for (&answer, &source) in &sources {
            let Some(at) = self.answer_at(answer) else {
                continue;
            };
            let named = |item: &String| {
                let mut sent = sent.iter();
                sent.any(|fix| fix.answer == answer && fix.item == *item)
            };
            let parts = self.answers[at].parts.iter();
            let right = parts.filter(|part| part.mark == Mark::Right && !named(&part.item));
            let items: Vec<String> = right.map(|part| part.item.clone()).collect();
            let whys = |rows: &Self| -> Vec<String> {
                let given = &rows.answers[at];
                let why = |item: &String| rows.judge(given, item, Mark::Right, None, now_ms).why;
                items.iter().map(why).collect()
            };
            let was = whys(self);
            self.answers[at].source = Some(source);
            let now = whys(self);
            let changed = items.iter().zip(was.iter().zip(&now));
            let changed = changed.filter(|(_, (was, now))| was != now);
            all.extend(changed.map(|(item, _)| Fix {
                answer,
                item: item.clone(),
                mark: Mark::Right,
                no_answer: false,
                error: None,
                source: None,
            }));
        }
        let fixed = |mut fix: Fix| {
            let at = self.answer_at(fix.answer)?;
            if fix.no_answer {
                self.answers[at].parts.retain(|part| part.item != fix.item);
                return Some((fix, Verdict::no_answer()));
            }
            fix.source = sources.get(&fix.answer).copied();
            let before = self.part_mut(fix.answer, &fix.item);
            let before = before.filter(|part| part.mark == fix.mark);
            let said = fix.error.or(before.and_then(|part| part.error));
            let verdict = self.judge(&self.answers[at], &fix.item, fix.mark, said, now_ms);
            if let Some(part) = self.part_mut(fix.answer, &fix.item) {
                (part.mark, part.outcome, part.error) = (fix.mark, verdict.outcome, verdict.error);
            }
            Some((fix, verdict))
        };
        all.into_iter().filter_map(fixed).collect()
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
