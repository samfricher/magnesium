use std::collections::{BTreeMap, BTreeSet};

use rusqlite::Connection;

use super::store::fail;
use super::turn::{AnswerKind, ErrorKind, Help, Mark, Posed, SourceState, wire};
use crate::sql::Sql;
use crate::study_day::{PassWait, Rollover, earliest_pass_ms, pass_wait};

pub(crate) const SOURCE_NOT_SAID: &str = "nobody said whether it was from memory";
const GUESSED: &str = "a guess asked for before teaching: it earns no pass and clears none";

#[derive(Clone, Debug)]
pub(super) struct Given {
    pub(super) turn: i64,
    pub(super) task: Option<i64>,
    pub(super) posed: Posed,
    pub(super) at_ms: i64,
    pub(super) kind: AnswerKind,
    pub(super) test: Option<String>,
    pub(super) help: Help,
    pub(super) source: Option<SourceState>,
    pub(super) guess: bool,
}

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
    met: BTreeMap<String, Vec<Meeting>>,
    replies: BTreeMap<i64, Reply>,
    tasks: BTreeMap<i64, i64>,
    answers: BTreeMap<i64, Given>,
    marks: BTreeMap<String, BTreeMap<(i64, i64), Marked>>,
}

const ASKED: &str = "SELECT i.item, i.task_no, t.turn_no, t.at_ms
  FROM task_items i JOIN tasks k ON k.task_no = i.task_no
  JOIN turns t ON t.turn_no = coalesce(
    (SELECT n.turn_no FROM turns n
      WHERE n.thread = k.thread AND n.turn_no BETWEEN k.turn_no AND coalesce(k.closed_turn, n.turn_no)
        AND EXISTS(SELECT 1 FROM (SELECT n.record_json AS sent UNION ALL
                                  SELECT m.record_json FROM amendments m WHERE m.turn_no = n.turn_no),
                                 json_each(sent, '$.reply.task.items') j WHERE j.value = i.item)
      ORDER BY n.turn_no LIMIT 1), k.turn_no)
 WHERE i.item IN (SELECT value FROM json_each(?1))";

const MARKED: &str =
    "SELECT m.item, a.turn_no, a.at_ms, a.answer_no, a.kind, a.help, m.mark, m.outcome, m.error
  FROM marks m JOIN answers a ON a.answer_no = m.answer_no
 WHERE m.item IN (SELECT value FROM json_each(?1))";

const GIVEN: &str = "SELECT a.answer_no, a.turn_no, a.task_no, coalesce(a.posed, 'as_source'), a.at_ms, a.kind, a.test,
       a.help, (SELECT m.source FROM marks m WHERE m.answer_no = a.answer_no LIMIT 1), coalesce(a.guess, 0)
  FROM answers a WHERE a.answer_no IN (SELECT value FROM json_each(?1))";

impl Past {
    pub(super) fn of(
        conn: &Connection,
        own_ids: bool,
        items: &BTreeSet<String>,
        answers: &BTreeSet<i64>,
    ) -> Result<Self, String> {
        let items = serde_json::to_string(items).map_err(fail)?;
        let answers = serde_json::to_string(answers).map_err(fail)?;
        Self::read(conn, own_ids, &items, &answers).map_err(fail)
    }

    fn read(
        conn: &Connection,
        own_ids: bool,
        items: &str,
        answers: &str,
    ) -> rusqlite::Result<Self> {
        let mut past = Self {
            own_ids,
            ..Self::taught(conn)?
        };
        for (item, task, turn, at_ms) in conn.rows::<(String, _, _, _)>(ASKED, [items])? {
            past.meet(&item, turn, at_ms, Met::Asked(task));
        }
        for (item, turn, at_ms, answer, kind, help, mark, outcome, error) in
            conn.rows::<(String, _, _, _, _, _, _, String, _)>(MARKED, [items])?
        {
            past.meet(&item, turn, at_ms, Met::by(kind));
            let marked = Marked::of(kind, help, mark, &outcome, error);
            past.keep(&item, (at_ms, answer), marked);
        }
        for (no, turn, task, posed, at_ms, kind, test, help, source, guess) in
            conn.rows::<(i64, _, _, _, _, _, _, _, _, _)>(GIVEN, [answers])?
        {
            let given = Given {
                turn,
                task,
                posed,
                at_ms,
                kind,
                test,
                help,
                source,
                guess,
            };
            past.answers.insert(no, given);
        }
        Ok(past)
    }

    pub(super) fn taught(conn: &Connection) -> rusqlite::Result<Self> {
        let mut past = Self::default();
        for (item, how, turn, at_ms) in conn.rows::<(String, String, i64, i64)>(
            "SELECT x.item, x.how, x.turn_no, t.at_ms FROM touches x JOIN turns t ON t.turn_no = x.turn_no
              ORDER BY x.turn_no, x.item, x.how",
            [],
        )? {
            past.meet(&item, turn, at_ms, Met::Taught);
            let reply = past.replies.entry(turn).or_default();
            reply.at_ms = at_ms;
            reply.taught.push((item, how));
        }
        past.tasks = conn
            .rows("SELECT task_no, turn_no FROM tasks", [])?
            .into_iter()
            .collect();
        Ok(past)
    }

    pub(super) fn meet(&mut self, item: &str, turn: i64, at_ms: i64, how: Met) {
        let meeting = Meeting { turn, at_ms, how };
        self.met.entry(item.to_owned()).or_default().push(meeting);
    }

    fn keep(&mut self, item: &str, at: (i64, i64), marked: Marked) {
        self.marks
            .entry(item.to_owned())
            .or_default()
            .insert(at, marked);
    }

    pub(super) fn give(&mut self, answer: i64, given: Given) {
        self.answers.insert(answer, given);
    }

    fn marked(&self, answer: i64, item: &str) -> Option<&Marked> {
        let at = self.answers.get(&answer)?.at_ms;
        self.marks.get(item)?.get(&(at, answer))
    }

    pub(super) fn has(&self, answer: i64, item: &str) -> bool {
        self.marked(answer, item).is_some()
    }

    fn meetings(&self, item: &str) -> &[Meeting] {
        self.met.get(item).map_or(&[], Vec::as_slice)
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
        let posed = meetings
            .iter()
            .filter(|met| met.how == Met::Asked(task))
            .map(|met| met.turn)
            .min()
            .or_else(|| self.tasks.get(&task).copied())?;
        let reply = self.replies.get(&posed)?;
        let (other, how) = reply.taught.iter().find(|(other, _)| other != item)?;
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

    fn second_slip(&self, item: &str, before: (i64, i64)) -> bool {
        let earlier = self.marks.get(item).into_iter();
        earlier
            .flat_map(|marks| marks.range(..before))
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
            Some(_) if slipped && self.second_slip(item, (given.at_ms, answer)) => {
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
                match shown.map(crate::sittings::local_day) {
                    Some(day) => format!("from a blank page, last shown or asked {day}"),
                    None => "from a blank page, never shown or asked before".into(),
                },
            ),
        }
    }

    fn too_soon(
        &self,
        given: &Given,
        item: &str,
        shown: Option<i64>,
        now_ms: i64,
    ) -> Option<String> {
        let rollover = Rollover::current();
        let why = match pass_wait(shown, given.at_ms, rollover) {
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
            PassWait::Open => self.named_beside(item, given.task, given.at_ms)?,
        };
        let from = earliest_pass_ms(given.at_ms, rollover);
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
        self.keep(item, (given.at_ms, answer), marked);
        verdict
    }

    pub(super) fn step_passes(&self, answer: i64, item: &str) -> bool {
        self.answers.get(&answer).is_some_and(|given| {
            let verdict = self.judge(answer, item, Mark::Right, None, given.at_ms);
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
                .keys()
                .filter(|item| {
                    let right = self.marked(answer, item).map(|marked| marked.mark);
                    let named = |fix: &Fix| fix.answer == answer && fix.item == **item;
                    right == Some(Mark::Right) && !sent.iter().any(named)
                })
                .cloned()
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
                        error: None,
                        source: None,
                        at_ms,
                    });
                }
            }
        }
        all.into_iter()
            .map(|mut fix| {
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
    chrono::DateTime::from_timestamp_millis(at_ms)
        .map(|t| t.with_timezone(&chrono::Local).format("%H:%M").to_string())
        .unwrap_or_default()
}

fn moment(at_ms: i64, now_ms: i64) -> String {
    let day = |ms: i64| {
        chrono::DateTime::from_timestamp_millis(ms)
            .map(|t| t.with_timezone(&chrono::Local).date_naive())
    };
    match (day(at_ms), day(now_ms)) {
        (Some(at), Some(now)) if at == now => clock(at_ms),
        (Some(at), Some(now)) if at.pred_opt() == Some(now) => format!("{} tomorrow", clock(at_ms)),
        (Some(at), _) => format!("{} on {at}", clock(at_ms)),
        _ => clock(at_ms),
    }
}
