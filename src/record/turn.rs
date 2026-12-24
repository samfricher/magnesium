use chrono::NaiveDate;
use rusqlite::ToSql;
use rusqlite::types::{FromSql, FromSqlError, FromSqlResult, ToSqlOutput, ValueRef};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::message::HostContext;

pub(crate) const PLANNER_BRIEF_BYTES: usize = 4000;
pub(super) const IF_FROM_MEMORY: &str = "Right. It counts as a pass if you did it from memory.";

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Message {
    Answer,
    Question,
    Explain,
    Talk,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Mark {
    Right,
    Partly,
    Wrong,
    Blank,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ErrorKind {
    Slip,
    Gap,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Help {
    None,
    Hint,
    Step,
    Solution,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Sureness {
    Sure,
    Unsure,
    Guess,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SourceState {
    Closed,
    Open,
    Peeked,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Posed {
    StepSupplied,
    AsSource,
    NewSetting,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum AnswerKind {
    #[default]
    Practice,
    Test,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Choice {
    SetAside,
    Cut,
    Back,
}

pub(crate) fn wire<T: Serialize>(value: &T) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

macro_rules! stored_as_its_name {
    ($($kind:ty),*) => {$(
        impl ToSql for $kind {
            fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
                Ok(wire(self).into())
            }
        }

        impl FromSql for $kind {
            fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
                serde_json::from_value(value.as_str()?.into())
                    .map_err(|error| FromSqlError::Other(error.into()))
            }
        }
    )*};
}

stored_as_its_name!(
    Message,
    Mark,
    ErrorKind,
    Help,
    Sureness,
    SourceState,
    Posed,
    AnswerKind,
    Choice,
    Saw
);

#[derive(Clone, Debug, Default, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TurnRequest {
    #[serde(default)]
    #[schemars(description = "Study/<target> slug; omit to keep current.")]
    pub(crate) target: Option<String>,
    #[serde(default)]
    #[schemars(
        description = "Learner message kind: answer (default when answers is non-empty), question, explain (asks for an explanation or worked solution), or talk (anything else)."
    )]
    pub(crate) message: Option<Message>,
    #[serde(default)]
    #[schemars(
        description = "Exact learner message; omit unless paired with ticket or uncaptured."
    )]
    pub(crate) learner_text: Option<String>,
    #[serde(default)]
    #[schemars(description = "Native capture ticket from notice on lesson start.")]
    pub(crate) ticket: Option<String>,
    #[serde(default)]
    #[schemars(
        description = "Task answers: one entry, or one per question (each with ref) for papers/tests."
    )]
    pub(crate) answers: Vec<AnswerRecord>,
    #[serde(default)]
    #[schemars(
        description = "What your upcoming reply explains, hints, works, reads, or sets as a task."
    )]
    pub(crate) reply: Option<ReplyRecord>,
    #[serde(default)]
    #[schemars(
        description = "true for answers-only mode (ends with sitting); false to resume practice."
    )]
    pub(crate) answers_only: Option<bool>,
    #[serde(default)]
    #[schemars(
        description = "Learner's choice: set_aside (skip this sitting; due each later sitting until answered), cut (drop from this target, else the only test to come; keep holds), or back (restore to active checks)."
    )]
    pub(crate) leave: Vec<Leave>,
    #[serde(default)]
    #[schemars(
        description = "Corrections to an earlier mark or to the source recorded with it; latest stands, history kept."
    )]
    pub(crate) correct: Vec<Correction>,
    #[serde(default)]
    #[schemars(
        description = "Learner disputes a mark; send regardless, then re-check and correct if wrong."
    )]
    pub(crate) dispute: Vec<Dispute>,
    #[serde(default)]
    #[schemars(description = "true when learner ends this sitting.")]
    pub(crate) end_sitting: bool,
    #[serde(default)]
    #[schemars(description = "true when learner asks for due checks only.")]
    pub(crate) just_checks: bool,
    #[serde(default)]
    #[schemars(
        description = "Sitting turn 1: pre-commit task and key for each due check before posing."
    )]
    pub(crate) opening: Vec<Opening>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(description = "Study window only: brief to launch magnesium:planner.")]
    pub(crate) plan: Option<PlanBrief>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(
        description = "What this message showed about items it does not mark, one entry an item: a question that shows what they lack, an idea applied or restated right unprompted, or a step on another item done right or slipped. Nothing for a bare ok."
    )]
    pub(crate) noticed: Vec<Noticed>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(
        description = "A lasting wish about how to teach them that this message states, or one it takes back."
    )]
    pub(crate) standing: Vec<StandingWish>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(
        description = "One line when Magnesium or the study folder failed you: a tool failed or returned nothing where it should, a file cannot be read. For whoever maintains Magnesium; the learner does not see it."
    )]
    pub(crate) problem: Option<String>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PlanBrief {
    #[schemars(description = "Target slug under Study/.")]
    pub(crate) target: String,
    #[schemars(
        description = "Target details, stated hours (or none), schedule, and prior agreements."
    )]
    pub(crate) brief: String,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Saw {
    Gap,
    Used,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Noticed {
    pub(crate) item: String,
    pub(crate) saw: Saw,
    #[schemars(description = "One line, in their words where you can.")]
    pub(crate) words: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(
        description = "Ref of the answer the step was done in (any word if one answer); omit for talk."
    )]
    pub(crate) in_answer: Option<String>,
}

impl Noticed {
    pub(crate) fn named_answer(&self) -> Option<&str> {
        kept_words(self.in_answer.as_deref())
    }
}

#[derive(Clone, Debug, Default, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StandingWish {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(description = "Their sentence, copied.")]
    pub(crate) words: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[schemars(description = "true when it is about them or every course, false for this one.")]
    pub(crate) every_course: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[schemars(description = "true when it asks for no more review checks.")]
    pub(crate) no_checks: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(description = "Id of the one taken back or replaced, such as s3.")]
    pub(crate) ends: Option<String>,
}

#[derive(Clone, Debug, JsonSchema, PartialEq, Eq, Serialize)]
pub(crate) struct Explained {
    pub(crate) item: String,
    #[schemars(
        description = "The case or form it took, in a few words: three coins, order against count."
    )]
    pub(crate) form: String,
}

impl<'de> Deserialize<'de> for Explained {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Whole {
            item: String,
            #[serde(default)]
            form: Option<String>,
        }
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Sent {
            Item(String),
            Whole(Whole),
        }
        Ok(match Sent::deserialize(deserializer)? {
            Sent::Item(item) => Self {
                item,
                form: String::new(),
            },
            Sent::Whole(whole) => Self {
                item: whole.item,
                form: whole.form.unwrap_or_default(),
            },
        })
    }
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Opening {
    #[serde(rename = "ref")]
    #[schemars(description = "Task reference (exercise, drill id, or short name).")]
    pub(crate) reference: String,
    #[schemars(description = "Tested item ids.")]
    pub(crate) items: Vec<String>,
    #[schemars(description = "Exact task text to pose.")]
    pub(crate) text: String,
    #[schemars(description = "Full answer key to mark against.")]
    pub(crate) key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(description = "As reply.task.check_expr.")]
    pub(crate) check_expr: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(description = "As reply.task.check_script.")]
    pub(crate) check_script: Option<String>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Correction {
    #[schemars(description = "Answer id from turn result.")]
    pub(crate) answer: String,
    #[schemars(description = "Item id.")]
    pub(crate) item: String,
    pub(crate) mark: Mark,
    #[serde(default)]
    #[schemars(description = "One line on what broke (non-right marks).")]
    pub(crate) note: Option<String>,
    #[serde(default)]
    #[schemars(description = "Non-right miss kind: slip or gap, as in answers.items.error.")]
    pub(crate) error: Option<ErrorKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(
        description = "Send only to put right whether the notes were open, with the mark as it stands: closed when the learner says they did it from memory, open or peeked when they say they looked. It holds for the whole answer and replaces what was recorded."
    )]
    pub(crate) source: Option<SourceState>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Dispute {
    #[schemars(description = "Disputed item id.")]
    pub(crate) item: String,
    #[serde(default)]
    #[schemars(description = "Answer id; omit for latest on item.")]
    pub(crate) answer: Option<String>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct AnswerRecord {
    #[serde(rename = "ref", default)]
    #[schemars(
        description = "Question id/number (required with several answers); a part of the open task is <task ref>.<part>, e.g. mocka.q3."
    )]
    pub(crate) reference: Option<String>,
    #[schemars(description = "Per-item marks.")]
    pub(crate) items: Vec<ItemMark>,
    #[schemars(
        description = "Highest help given on this task before the answer: none, hint, step, or solution. A worked example of another problem is not help on this one."
    )]
    pub(crate) help: Help,
    #[serde(default)]
    #[schemars(description = "Pre-mark learner confidence, if stated.")]
    pub(crate) confidence: Option<Sureness>,
    #[serde(default)]
    #[schemars(
        description = "Whether the learner had their notes or solutions open while answering: closed (from memory), open, or peeked (looked partway). Send it only when the learner's own words or what you can see settles it; leave it out otherwise. Left out, a right answer is practice until the learner says."
    )]
    pub(crate) source: Option<SourceState>,
    #[serde(default)]
    #[schemars(description = "practice or real test mark.")]
    pub(crate) kind: AnswerKind,
    #[serde(default)]
    #[schemars(description = "Test name when kind is test.")]
    pub(crate) test: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(
        description = "Day the test was sat (YYYY-MM-DD), kind test only; omitted, the course map's date for test."
    )]
    pub(crate) sat_on: Option<String>,
    #[serde(default)]
    #[schemars(
        description = "Task framing if no task is open, the answer is not to the open task, or framing changed: step_supplied, as_source or new_setting, as in reply.task.posed."
    )]
    pub(crate) posed: Option<Posed>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[schemars(
        description = "true for a guess asked before teaching: practice, no pass, clears none, left out of forecast and calibration. Not with kind test."
    )]
    pub(crate) guess: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(
        description = "Learner's final answer as one expression, copied not corrected (2/4, x^2+2x+1), when the task has a check; omit for prose. You mark; if the check disagrees with your mark, the result says so in recheck."
    )]
    pub(crate) expr: Option<String>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ItemMark {
    #[schemars(description = "Map item id (a stable short id if no map yet).")]
    pub(crate) item: String,
    pub(crate) mark: Mark,
    #[serde(default)]
    #[schemars(description = "One line: what broke, or on a right answer what it showed.")]
    pub(crate) note: Option<String>,
    #[serde(default)]
    #[schemars(
        description = "Miss kind: slip (right method, an arithmetic, sign or copying error; earns no pass and clears none; a second slip on the item with no pass in between is recorded as a gap) or gap (missing/wrong method or concept; clears standing passes)."
    )]
    pub(crate) error: Option<ErrorKind>,
}

#[derive(Clone, Debug, Default, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ReplyRecord {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(
        description = "Items this reply taught: explained, shown or worked, method included. Required with task, [] when it is asked cold. An item taught here is practice today."
    )]
    pub(crate) explained: Option<Vec<Explained>>,
    #[serde(default)]
    #[schemars(description = "Items hinted.")]
    pub(crate) hinted: Vec<String>,
    #[serde(default)]
    #[schemars(description = "Items worked in full.")]
    pub(crate) worked: Vec<String>,
    #[serde(default)]
    #[schemars(description = "Items given as worked solutions to read.")]
    pub(crate) read: Vec<String>,
    #[serde(default)]
    #[schemars(description = "Task posed by reply, if any.")]
    pub(crate) task: Option<TaskRecord>,
}

impl ReplyRecord {
    pub(crate) fn explained_items(&self) -> Vec<String> {
        self.explained
            .iter()
            .flatten()
            .map(|explained| explained.item.clone())
            .collect()
    }
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TaskRecord {
    #[serde(rename = "ref")]
    #[schemars(description = "Task ref (map item id or drill ref).")]
    pub(crate) reference: String,
    #[schemars(description = "Tested item ids.")]
    pub(crate) items: Vec<String>,
    #[schemars(
        description = "step_supplied (hints/gives a step; cannot earn a pass), as_source (same form as source), or new_setting (its structure differs from what they have answered: another quantity unknown, a condition added or broken, read instead of written, joined with another idea; new numbers, a new story or the first question on an idea are as_source; required to settle)."
    )]
    pub(crate) posed: Posed,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(description = "Exact task words as posed; kept with the task.")]
    pub(crate) text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(
        description = "Expected final answer as one unrounded SymPy expression, run now and compared with answers.expr later: (x+1)**2, Rational(1,2), stats.t.ppf(0.975, 14). A check that fails to run refuses the turn."
    )]
    pub(crate) check_expr: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(
        description = "Instead of check_expr, for sets, intervals or several parts: Python defining expected (a right answer as the learner would write it) and accept(answer) -> True/False for the answer text, raising on text it cannot read; parse(text, symbols='') and equiv(answer, key) are preloaded and raise on prose."
    )]
    pub(crate) check_script: Option<String>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Leave {
    #[schemars(description = "Item id.")]
    pub(crate) item: String,
    pub(crate) choice: Choice,
    #[serde(default)]
    #[schemars(description = "For cut: what the learner keeps, in their words.")]
    pub(crate) holds: Option<String>,
}

pub(crate) fn thread_key(host: &HostContext) -> String {
    format!("{}:{}", host.host_kind, host.host_thread_id)
}

pub(super) fn kept_words(text: Option<&str>) -> Option<&str> {
    text.map(str::trim).filter(|text| !text.is_empty())
}

pub(super) fn day_in(text: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(text.trim().get(..10)?, "%Y-%m-%d").ok()
}

pub(super) fn part_of(whole: &str, named: &str) -> bool {
    let marks = ['.', ' ', ':', '/', '-', '_', '#'];
    let rest = named.strip_prefix(whole);
    rest.is_some_and(|rest| rest.is_empty() || rest.starts_with(marks))
}

impl TurnRequest {
    pub(super) fn each_item(&mut self, mut visit: impl FnMut(&mut String)) {
        let answers = self.answers.iter_mut().flat_map(|answer| &mut answer.items);
        answers.for_each(|part| visit(&mut part.item));
        if let Some(reply) = &mut self.reply {
            let explained = reply.explained.iter_mut().flatten();
            explained.for_each(|one| visit(&mut one.item));
            let task = reply.task.as_mut().map(|task| &mut task.items);
            let lists = [&mut reply.hinted, &mut reply.worked, &mut reply.read];
            lists.into_iter().chain(task).flatten().for_each(&mut visit);
        }
        self.leave
            .iter_mut()
            .for_each(|leave| visit(&mut leave.item));
    }

    pub(super) fn noticed_beside(&self, part: &ItemMark, named: Option<&str>) -> Option<&str> {
        let wanted = match part.mark {
            Mark::Right => Saw::Used,
            _ => Saw::Gap,
        };
        let beside = |noticed: &&Noticed| {
            let its_answer = noticed.named_answer();
            noticed.saw == wanted
                && noticed.item.trim() == part.item.trim()
                && (named.is_none() || its_answer.is_none() || its_answer == named)
        };
        self.noticed
            .iter()
            .find(beside)
            .map(|noticed| noticed.words.trim())
    }
}

impl AnswerRecord {
    pub(super) fn question(&self) -> Option<&str> {
        kept_words(self.reference.as_deref())
    }
}

impl Posed {
    pub(super) fn words(self) -> &'static str {
        match self {
            Self::AsSource => "as the source poses it",
            Self::NewSetting => "in a new setting",
            Self::StepSupplied => "with a step supplied",
        }
    }
}
