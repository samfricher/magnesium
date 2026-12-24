use std::collections::{BTreeMap, BTreeSet};

use chrono::NaiveDate;
use rusqlite::types::{FromSql, FromSqlError, FromSqlResult, ToSqlOutput, ValueRef};
use rusqlite::{Connection, ToSql, Transaction, TransactionBehavior, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::facts;
use super::rules::{Fix, Given, Past, Verdict};
use super::store::fail;
use crate::ids::{ItemId, TurnId};
use crate::message::{self, HostContext, NewMessage, Origin, Speaker};
use crate::sql::Sql;
use crate::workspace::Workspace;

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

pub(crate) const PLANNER_BRIEF_BYTES: usize = 4000;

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

fn new_id(prefix: &str) -> Result<String, String> {
    crate::ids::new_id(prefix)
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Said {
    pub(crate) confidence: Option<Sureness>,
    pub(crate) source: Option<SourceState>,
    pub(crate) own_ids: bool,
    pub(crate) assent: bool,
    pub(crate) message: Option<String>,
    pub(crate) disputes: Vec<Dispute>,
    pub(crate) looked_again: LookedAgain,
    pub(crate) tests: Vec<MapTest>,
    pub(crate) only_test_to_come: Option<String>,
    pub(crate) sent_ms: Option<i64>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct LookedAgain {
    pub(crate) marks: Vec<Dispute>,
    pub(crate) nothing_else: bool,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct MapTest {
    pub(crate) slug: String,
    pub(crate) label: String,
    pub(crate) at: String,
}

pub(crate) const SAT_ON_TEST_ONLY: &str =
    "turn: sat_on is the day a real test was sat, so it goes only with kind test";
const SAT_ON_DAY: &str = "turn: sat_on is the day the test was sat, as YYYY-MM-DD";

fn day_in(text: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(text.trim().get(..10)?, "%Y-%m-%d").ok()
}

fn sat_when(
    answer: &AnswerRecord,
    tests: &[MapTest],
    at_ms: i64,
    day: &str,
) -> Result<(i64, String), String> {
    if answer.kind != AnswerKind::Test {
        return Ok((at_ms, day.to_owned()));
    }
    let test = answer.test.as_deref().unwrap_or_default().trim();
    let today = crate::sittings::local_day(at_ms);
    let latest = chrono::DateTime::from_timestamp_millis(at_ms)
        .map(|t| t.with_timezone(&chrono::Local).date_naive())
        .map_or(today, |calendar| calendar.max(today));
    let sat = match answer.sat_on.as_deref() {
        Some(text) => {
            let sat = day_in(text).ok_or(SAT_ON_DAY)?;
            if sat > latest {
                return Err(format!(
                    "turn: sat_on {sat} is after today: a test is marked once it has been sat"
                ));
            }
            sat
        }
        None => {
            let key = |text: &str| {
                text.chars()
                    .filter(char::is_ascii_alphanumeric)
                    .collect::<String>()
                    .to_ascii_lowercase()
            };
            let mapped = tests
                .iter()
                .find(|t| key(&t.slug) == key(test) || key(&t.label) == key(test))
                .and_then(|t| day_in(&t.at));
            match mapped {
                Some(sat) if sat <= latest => sat,
                Some(sat) => {
                    return Err(format!(
                        "turn: the course map dates {test} {sat}, after today, so say the day it was sat in sat_on, as YYYY-MM-DD"
                    ));
                }
                None => {
                    return Err(format!(
                        "turn: say the day {test} was sat in sat_on, as YYYY-MM-DD: the course map gives no date for it"
                    ));
                }
            }
        }
    };
    if sat >= today {
        return Ok((at_ms, day.to_owned()));
    }
    let noon = sat
        .and_hms_opt(12, 0, 0)
        .and_then(|t| t.and_local_timezone(chrono::Local).earliest())
        .map(|t| t.timestamp_millis())
        .ok_or(SAT_ON_DAY)?;
    Ok((noon.min(at_ms), sat.to_string()))
}

pub(crate) fn said_in(text: &str) -> Said {
    let mut said = Said::default();
    for line in text.lines().map(str::trim) {
        if let Some(rest) = line.strip_prefix("Confidence:") {
            said.confidence = match rest.trim().to_ascii_lowercase().as_str() {
                "sure" => Some(Sureness::Sure),
                "unsure" => Some(Sureness::Unsure),
                "guess" => Some(Sureness::Guess),
                _ => said.confidence,
            };
        } else if let Some(rest) = line
            .get(..7)
            .filter(|head| head.eq_ignore_ascii_case("Source:"))
            .map(|_| &line[7..])
        {
            let state = match rest.trim().to_ascii_lowercase().as_str() {
                "closed" => Some(SourceState::Closed),
                "open" => Some(SourceState::Open),
                "peeked" => Some(SourceState::Peeked),
                _ => None,
            };
            said.source = match said.source {
                Some(SourceState::Peeked) => said.source,
                _ => state.or(said.source),
            };
        } else if let Some(rest) = line.strip_prefix("Mark disputed:")
            && let Some((answer, item)) = rest.trim().split_once(':')
            && !answer.trim().is_empty()
            && !item.trim().is_empty()
        {
            said.disputes.push(Dispute {
                item: item.trim().to_owned(),
                answer: Some(answer.trim().to_owned()),
            });
        }
    }
    said
}

pub(crate) const GUESS_NOT_TEST: &str = "turn: a real test is sat, not guessed before teaching: send a test mark without guess, or a guess as practice";

fn as_said(answer: &AnswerRecord, said: &Said, single: bool) -> AnswerRecord {
    if answer.kind == AnswerKind::Test {
        return answer.clone();
    }
    AnswerRecord {
        confidence: if single {
            said.confidence.or(answer.confidence)
        } else {
            answer.confidence.or(said.confidence)
        },
        source: match said.source {
            Some(SourceState::Peeked) => said.source,
            seen => answer.source.or(seen),
        },
        ..answer.clone()
    }
}

pub(crate) const IF_FROM_MEMORY: &str = "Right. It counts as a pass if you did it from memory.";

pub(super) struct OpenTask {
    pub(super) task_no: i64,
    pub(super) turn_no: i64,
    pub(super) thread: String,
    pub(super) reference: String,
    pub(super) posed: Posed,
}

pub(super) const PART_MARKS: [char; 7] = ['.', ' ', ':', '/', '-', '_', '#'];

pub(crate) fn tasks_of(thread: &str, earlier: &str) -> String {
    if crate::mcp::catalog::window_surface() {
        format!("k.thread = {thread}")
    } else {
        format!(
            "(k.thread = {thread} OR NOT EXISTS(SELECT 1 FROM tasks m WHERE m.thread = {thread}{earlier}))"
        )
    }
}

impl OpenTask {
    pub(super) fn is(&self, thread: &str, reference: &str, posed: Posed) -> bool {
        self.thread == thread && self.reference == reference && self.posed == posed
    }

    pub(super) fn takes(&self, tx: &Connection, reference: Option<&str>) -> Result<bool, String> {
        let Some(reference) = reference else {
            return Ok(true);
        };
        let whole = self.reference.trim().to_lowercase();
        let named = reference.trim().to_lowercase();
        if named == whole
            || named
                .strip_prefix(&whole)
                .is_some_and(|rest| rest.starts_with(PART_MARKS))
        {
            return Ok(true);
        }
        let written = tx.value(
            "SELECT EXISTS(SELECT 1 FROM openings WHERE turn_no = ?1 AND lower(trim(ref)) = ?2)
                AND NOT EXISTS(SELECT 1 FROM openings WHERE turn_no = ?1 AND lower(trim(ref)) = ?3)",
            params![self.turn_no, named, whole],
        );
        if written.map_err(fail)? {
            return Ok(true);
        }
        let words = tx.row::<(String,)>(
            "SELECT text FROM task_words WHERE task_no = ?1",
            [self.task_no],
        );
        Ok(words
            .map_err(fail)?
            .is_some_and(|(words,)| names_a_part(&words.to_lowercase(), &named)))
    }
}

fn names_a_part(words: &str, named: &str) -> bool {
    !named.is_empty()
        && words.match_indices(named).any(|(at, _)| {
            let before = words[..at].chars().next_back();
            let after = words[at + named.len()..].chars().next();
            before.is_none_or(|c| !c.is_alphanumeric())
                && after.is_none_or(|c| !c.is_alphanumeric())
        })
}

fn open_task(tx: &Connection, thread: &str, turn_no: i64) -> Result<Option<OpenTask>, String> {
    let row = tx.row(
        &format!(
            "SELECT k.task_no, k.turn_no, k.thread, k.ref, k.posed FROM tasks k
              WHERE k.turn_no < ?1 AND (k.closed_turn IS NULL OR k.closed_turn = ?1)
                AND {}
              ORDER BY k.task_no DESC LIMIT 1",
            tasks_of("?2", " AND m.turn_no < ?1")
        ),
        params![turn_no, thread],
    );
    Ok(row
        .map_err(fail)?
        .map(|(task_no, turn_no, thread, reference, posed)| OpenTask {
            task_no,
            turn_no,
            thread,
            reference,
            posed,
        }))
}

pub(crate) struct Captured {
    event: Option<String>,
    others: Vec<String>,
    reported: bool,
}

fn capture(
    workspace: &Workspace,
    conn: &Connection,
    host: &HostContext,
    request: &TurnRequest,
    turn_id: &str,
    now_ms: i64,
) -> Result<Captured, String> {
    let learner_text = request.learner_text.as_deref();
    if let Some(ticket) = request.ticket.as_deref() {
        let text = learner_text.ok_or(
            "turn: a ticket comes with learner_text, the learner's message exactly as written",
        )?;
        let event = crate::adapter::start_with_ticket(workspace, conn, host, ticket, text, now_ms)?;
        let waiting = super::log::waiting(conn, host)?;
        if waiting.contains(&event) {
            return Ok(Captured {
                event: Some(event),
                others: vec![],
                reported: false,
            });
        }
    }
    let mut waiting = super::log::waiting(conn, host)?.into_iter();
    if let Some(event) = waiting.next() {
        return Ok(Captured {
            reported: super::log::reported(conn, &event)?,
            others: waiting.collect(),
            event: Some(event),
        });
    }
    let Some(text) = learner_text.filter(|t| !t.trim().is_empty()) else {
        return Err("turn: no learner message was captured for this turn. Record one turn per learner message, after they send it; when your host runs no hooks, pass learner_text with their words exactly as written.".into());
    };
    let words = crate::adapter::native_capture::learner_text(host, text);
    let words = if words.trim().is_empty() {
        text
    } else {
        words.as_ref()
    };
    let event = super::log::capture_opening(
        conn,
        host,
        &NewMessage {
            key: format!("turn:{turn_id}"),
            speaker: Speaker::Learner,
            kind: message::MESSAGE.into(),
            text: words.to_owned(),
            metadata: Default::default(),
        },
        Origin::ModelReported,
        now_ms,
    )?;
    Ok(Captured {
        event: Some(event),
        others: vec![],
        reported: true,
    })
}

pub(crate) struct Validation<'a> {
    pub(crate) items: Option<&'a std::collections::BTreeMap<String, String>>,
    pub(crate) targets: &'a [String],
    pub(crate) kept: Option<&'a Kept>,
}

#[derive(Default)]
pub(crate) struct Kept {
    pub(crate) answered: BTreeSet<String>,
    pub(crate) retired: BTreeSet<String>,
    pub(crate) moves: super::state::Moves,
}

impl Kept {
    pub(crate) fn read(conn: &Connection, view: Option<&crate::course_map::RecordView>) -> Self {
        let answered = conn.values("SELECT DISTINCT item FROM answer_items", []);
        Self {
            answered: answered.unwrap_or_default().into_iter().collect(),
            retired: view.map(|v| v.retired.clone()).unwrap_or_default(),
            moves: super::state::Moves::load(conn),
        }
    }

    fn removed(&self, id: &str) -> bool {
        self.moves.moved_to(id).is_none() && (self.retired.contains(id) || self.moves.gone(id))
    }

    fn answerable(&self, id: &str) -> bool {
        self.moves.moved_to(id).is_some() || (!self.removed(id) && self.answered.contains(id))
    }
}

pub(crate) fn moved_ids(
    mut request: TurnRequest,
    kept: &Kept,
    on_map: Option<&std::collections::BTreeMap<String, String>>,
) -> TurnRequest {
    let rename = |id: &mut String| {
        if on_map.is_some_and(|items| items.contains_key(id.as_str())) {
            return;
        }
        if let Some(to) = kept.moves.moved_to(id) {
            *id = to;
        }
    };
    for answer in &mut request.answers {
        answer.items.iter_mut().for_each(|i| rename(&mut i.item));
    }
    if let Some(reply) = &mut request.reply {
        reply
            .explained
            .iter_mut()
            .flatten()
            .for_each(|explained| rename(&mut explained.item));
        for list in [&mut reply.hinted, &mut reply.worked, &mut reply.read] {
            list.iter_mut().for_each(rename);
        }
        if let Some(task) = &mut reply.task {
            task.items.iter_mut().for_each(rename);
        }
    }
    request.leave.iter_mut().for_each(|l| rename(&mut l.item));
    request.noticed.iter_mut().for_each(|n| rename(&mut n.item));
    for opening in &mut request.opening {
        opening.items.iter_mut().for_each(rename);
    }
    request
}

const ANSWERS_AT_MOST: usize = 40;
const NOTICED_AT_MOST: usize = 12;
const LINE_BYTES: usize = 400;

fn kept_words(text: Option<&str>) -> Option<&str> {
    text.map(str::trim).filter(|text| !text.is_empty())
}

fn question_of(answer: &AnswerRecord) -> Option<&str> {
    kept_words(answer.reference.as_deref())
}

pub(crate) const EXPLAINED_FIRST: &str = "turn: the reply sets a task, so say what it explained first: list the items it explained or showed in reply.explained, or send an empty list when the task is asked cold.";

pub(super) const NAME_ITEMS: &str = "turn: an answer names each item it used, with its mark: a course map item id, or with no course map yet a short id of your own for the idea, such as variance-definition. Send this turn again with them.";

pub(super) fn check_items(request: &TurnRequest, valid: &Validation<'_>) -> Result<(), String> {
    let mut named = Vec::new();
    for answer in &request.answers {
        named.extend(answer.items.iter().map(|i| i.item.as_str()));
    }
    if let Some(reply) = &request.reply {
        named.extend(reply.explained.iter().flatten().map(|e| e.item.as_str()));
        for list in [&reply.hinted, &reply.worked, &reply.read] {
            named.extend(list.iter().map(String::as_str));
        }
        if let Some(task) = &reply.task {
            named.extend(task.items.iter().map(String::as_str));
        }
    }
    named.extend(request.leave.iter().map(|l| l.item.as_str()));
    let mut ids = BTreeSet::new();
    for name in named {
        ids.insert(ItemId::parse(name).map_err(|why| format!("turn: {why}"))?);
    }
    let Some(known) = valid.items.filter(|items| !items.is_empty()) else {
        return Ok(());
    };
    let (removed, unknown): (Vec<&str>, Vec<&str>) = ids
        .iter()
        .map(|id| &**id)
        .filter(|id| !known.contains_key(*id))
        .filter(|id| !valid.kept.is_some_and(|kept| kept.answerable(id)))
        .partition(|id| valid.kept.is_some_and(|kept| kept.removed(id)));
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
    if why.is_empty() {
        return Ok(());
    }
    Err(why.join(" "))
}

pub(crate) fn unplaced_noticed(request: &mut TurnRequest, valid: &Validation<'_>) -> Vec<String> {
    let known = valid.items.filter(|items| !items.is_empty());
    let mut told = Vec::new();
    request.noticed.retain(|one| {
        let why = match ItemId::parse(&one.item) {
            Err(_) => "not an item id",
            Ok(id) => match known {
                Some(items)
                    if !items.contains_key(&*id)
                        && !valid.kept.is_some_and(|kept| kept.answerable(&id)) =>
                {
                    if valid.kept.is_some_and(|kept| kept.removed(&id)) {
                        "removed from the course map"
                    } else {
                        "not on the course map"
                    }
                }
                _ => return true,
            },
        };
        let near = known
            .map(|items| crate::course_map::nearest_items(items, &one.item, 3))
            .unwrap_or_default();
        let next = if near.is_empty() {
            "find its id with course_map read".to_owned()
        } else {
            let named: Vec<String> = near
                .iter()
                .map(|id| match known.and_then(|items| items.get(id)) {
                    Some(title) => format!("{id} ({title})"),
                    None => id.clone(),
                })
                .collect();
            format!("nearest: {}", named.join("; "))
        };
        told.push(format!(
            "noticed on {:?} was not kept: {why}; send it again with the next turn on a map item, {next}",
            one.item.trim()
        ));
        false
    });
    told
}

pub(crate) struct Shaped<'a>(&'a TurnRequest);

pub(crate) struct Checked<'a>(&'a TurnRequest);

impl<'a> Shaped<'a> {
    pub(crate) fn of(request: &'a TurnRequest) -> Result<Self, String> {
        check_shape(request)?;
        Ok(Self(request))
    }

    pub(crate) fn on_the_map(self, valid: &Validation<'_>) -> Result<Checked<'a>, String> {
        check_items(self.0, valid)?;
        Ok(Checked(self.0))
    }
}

#[cfg(test)]
pub(crate) fn checked(request: &TurnRequest) -> Result<Checked<'_>, String> {
    Shaped::of(request)?.on_the_map(&Validation {
        items: None,
        targets: &[],
        kept: None,
    })
}

impl std::ops::Deref for Shaped<'_> {
    type Target = TurnRequest;

    fn deref(&self) -> &TurnRequest {
        self.0
    }
}

impl std::ops::Deref for Checked<'_> {
    type Target = TurnRequest;

    fn deref(&self) -> &TurnRequest {
        self.0
    }
}

pub(super) fn check_shape(request: &TurnRequest) -> Result<(), String> {
    if let Some(plan) = &request.plan {
        let slug = plan.target.trim();
        if slug.is_empty()
            || slug.len() > 64
            || !slug
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
        {
            return Err("turn: plan.target is the target's slug, such as midterm-1".into());
        }
        if plan.brief.trim().is_empty() || plan.brief.len() > PLANNER_BRIEF_BYTES {
            return Err(format!(
                "turn: plan.brief holds the brief, at most {PLANNER_BRIEF_BYTES} bytes"
            ));
        }
    }
    if request
        .correct
        .iter()
        .any(|c| c.answer.trim().is_empty() || c.item.trim().is_empty())
    {
        return Err("turn: a correction names the answer id and the item".into());
    }
    if request.noticed.len() > NOTICED_AT_MOST {
        return Err(format!(
            "turn: at most {NOTICED_AT_MOST} entries in noticed, one an item"
        ));
    }
    for noticed in &request.noticed {
        if noticed.words.trim().is_empty() || noticed.words.len() > LINE_BYTES {
            return Err(format!(
                "turn: noticed says what the message showed on {} in one line, at most {LINE_BYTES} bytes",
                noticed.item
            ));
        }
    }
    if request
        .reply
        .iter()
        .flat_map(|reply| reply.explained.iter().flatten())
        .any(|explained| explained.form.len() > LINE_BYTES)
    {
        return Err(format!(
            "turn: the form of an explanation is a few words, at most {LINE_BYTES} bytes"
        ));
    }
    if request.dispute.iter().any(|d| d.item.trim().is_empty()) {
        return Err("turn: a disputed mark names the item".into());
    }
    if request.dispute.len() > ANSWERS_AT_MOST {
        return Err(format!(
            "turn: at most {ANSWERS_AT_MOST} disputed marks in one turn"
        ));
    }
    if !request.opening.is_empty() && request.end_sitting {
        return Err(
            "turn: opening tasks are written when a sitting begins, before they are posed; end_sitting takes none"
                .into(),
        );
    }
    if request.opening.len() > 12 {
        return Err("turn: at most 12 opening tasks".into());
    }
    for opening in &request.opening {
        if opening.reference.trim().is_empty() || opening.items.is_empty() {
            return Err("turn: an opening task has a ref and the items it asks".into());
        }
        if opening.text.trim().is_empty() || opening.key.trim().is_empty() {
            return Err(format!(
                "turn: opening task {} needs its text and its key",
                opening.reference
            ));
        }
        if opening.text.len() > 2000 || opening.key.len() > 4000 {
            return Err(format!(
                "turn: opening task {} is longer than a task (2000 bytes) or its key longer than 4000",
                opening.reference
            ));
        }
    }
    if request.answers.len() > ANSWERS_AT_MOST {
        return Err(format!(
            "turn: at most {ANSWERS_AT_MOST} answers in one turn"
        ));
    }
    let several = request.answers.len() > 1;
    let mut questions = BTreeSet::new();
    for answer in &request.answers {
        let question = question_of(answer);
        if several && question.is_none() {
            return Err("turn: with several answers, each names its question in ref, such as q3 or the map's task.mocka.q3".into());
        }
        if let Some(question) = question {
            if question.len() > 200 {
                return Err("turn: a ref is a question's id, at most 200 bytes".into());
            }
            if !questions.insert(question) {
                return Err(format!(
                    "turn: {question} is answered twice in one turn; give each question one entry, with the lower mark where two parts asked the same item"
                ));
            }
        }
        let place = question.map(|q| format!(" in {q}")).unwrap_or_default();
        if answer.items.is_empty() {
            return Err(NAME_ITEMS.into());
        }
        if answer.kind == AnswerKind::Test
            && answer.test.as_deref().is_none_or(|t| t.trim().is_empty())
        {
            return Err("turn: marks from a real test name the test in test".into());
        }
        if answer.kind == AnswerKind::Test && answer.guess {
            return Err(GUESS_NOT_TEST.into());
        }
        if let Some(sat_on) = &answer.sat_on {
            if answer.kind != AnswerKind::Test {
                return Err(SAT_ON_TEST_ONLY.into());
            }
            if day_in(sat_on).is_none() {
                return Err(SAT_ON_DAY.into());
            }
        }
        let mut seen = BTreeSet::new();
        for item in &answer.items {
            if !seen.insert(item.item.as_str()) {
                return Err(format!(
                    "turn: {} is marked twice{place} in one answer",
                    item.item
                ));
            }
            if let Some(note) = &item.note
                && note.len() > 400
            {
                return Err(format!(
                    "turn: the note on {} is longer than one line (400 bytes)",
                    item.item
                ));
            }
        }
        if answer.items.len() > 40 {
            return Err("turn: an answer names at most 40 items".into());
        }
    }
    if let Some(reply) = &request.reply
        && reply.task.is_some()
        && reply.explained.is_none()
    {
        return Err(EXPLAINED_FIRST.into());
    }
    if let Some(task) = request.reply.as_ref().and_then(|r| r.task.as_ref()) {
        if task.items.is_empty() {
            return Err("turn: a task names the items it asks the learner to use".into());
        }
        if task.reference.trim().is_empty() {
            return Err("turn: a task has a ref".into());
        }
    }
    if let Some(text) = &request.learner_text
        && text.len() > message::TEXT_BYTES
    {
        return Err("turn: learner_text is too long for one message".into());
    }
    super::check::shape(request)
}

fn choose_target(
    request: &TurnRequest,
    valid: &Validation<'_>,
    current: Option<String>,
) -> Result<Option<String>, String> {
    if let Some(target) = request.target.as_deref().filter(|t| !t.trim().is_empty()) {
        if !valid.targets.is_empty() && !valid.targets.iter().any(|t| t == target) {
            return Err(format!(
                "turn: no target {target} on the course map; the map has {}",
                valid.targets.join(", ")
            ));
        }
        return Ok(Some(target.to_owned()));
    }
    Ok(current)
}

pub(crate) struct Marked {
    pub(crate) item: String,
    pub(crate) mark: Mark,
    pub(crate) verdict: Verdict,
}

pub(crate) struct Corrected {
    pub(crate) answer: String,
    pub(crate) item: String,
    pub(crate) mark: Mark,
    pub(crate) verdict: Verdict,
}

pub(crate) struct Answered {
    pub(crate) no: i64,
    pub(crate) id: String,
    pub(crate) named: Option<String>,
    pub(crate) question: Option<String>,
    pub(crate) confidence: Option<Sureness>,
    pub(crate) guess: bool,
    pub(crate) marks: Vec<Marked>,
}

pub(crate) struct Disputed {
    pub(crate) answer: String,
    pub(crate) item: String,
    pub(crate) mark: String,
    pub(crate) note: Option<String>,
}

pub(crate) struct Committed {
    pub(crate) thread: String,
    pub(crate) corrected: Vec<Corrected>,
    pub(crate) disputed: Vec<Disputed>,
    pub(crate) turn_no: i64,
    pub(crate) task: Option<i64>,
    pub(crate) turn_id: TurnId,
    pub(crate) first: bool,
    pub(crate) amended: bool,
    pub(crate) answers: Vec<Answered>,
    pub(crate) cuts: Vec<(String, Option<String>, Option<String>)>,
    pub(crate) target: Option<String>,
    pub(crate) standing: Vec<String>,
    pub(crate) warnings: Vec<String>,
}

pub(crate) enum Row<'a> {
    New {
        id: &'a TurnId,
        target: Option<String>,
        learner_event: Option<&'a str>,
        reported: bool,
    },
    Unsent(Turn),
}

pub(crate) struct Turn {
    learner_event: Option<String>,
    no: i64,
    id: TurnId,
    target: Option<String>,
    at_ms: i64,
    day: String,
}

pub(crate) fn unsent_turn(conn: &Connection, thread: &str) -> Result<Option<Turn>, String> {
    let row = conn.row::<(i64, String, _, _, _, _)>(
        "SELECT turn_no, turn_id, target, at_ms, day, learner_event FROM turns
          WHERE turn_no = (SELECT max(turn_no) FROM turns WHERE thread = ?1)
            AND reply_event IS NULL AND learner_reported = 0",
        [thread],
    );
    row.map_err(fail)?
        .map(|(no, id, target, at_ms, day, learner_event)| {
            Ok(Turn {
                learner_event,
                no,
                id: TurnId::parse(&id).map_err(fail)?,
                target,
                at_ms,
                day,
            })
        })
        .transpose()
}

fn write_call(
    tx: &Connection,
    thread: &str,
    request: &TurnRequest,
    row: Row<'_>,
    now_ms: i64,
) -> Result<Turn, String> {
    let sent = serde_json::to_string(request).map_err(fail)?;
    let turn = match row {
        Row::New {
            id,
            target,
            learner_event,
            reported,
        } => {
            let day = crate::sittings::local_day(now_ms).to_string();
            let message = if request.answers.is_empty() {
                request.message.unwrap_or(Message::Talk)
            } else {
                Message::Answer
            };
            tx.execute(
                "INSERT INTO turns(turn_id, thread, target, at_ms, day, message, learner_event, learner_reported, record_json)
                 VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![id, thread, target, now_ms, day, message, learner_event, reported, sent],
            )
            .map_err(fail)?;
            return Ok(Turn {
                learner_event: None,
                no: tx.last_insert_rowid(),
                id: id.to_owned(),
                target,
                at_ms: now_ms,
                day,
            });
        }
        Row::Unsent(turn) => turn,
    };
    if unsent_turn(tx, thread)?.is_none_or(|latest| latest.no != turn.no) {
        return Err("turn: the reply to the learner's latest message was sent while this call ran, so nothing more can be added to it".into());
    }
    let recorded: Vec<String> = tx
        .values(
            "SELECT answer_id FROM answers WHERE turn_no = ?1 ORDER BY answer_no",
            [turn.no],
        )
        .map_err(fail)?;
    if !request.answers.is_empty() && !recorded.is_empty() {
        return Err(format!(
            "turn: the marks for the learner's latest message are recorded already, in {}: a message's answers go in one call. Change a mark with correct.",
            recorded.join(", ")
        ));
    }
    tx.execute(
        "INSERT INTO amendments(turn_no, at_ms, record_json) VALUES(?1, ?2, ?3)",
        params![turn.no, now_ms, sent],
    )
    .map_err(fail)?;
    Ok(turn)
}

fn posed_how(
    answer: &AnswerRecord,
    open: Option<&OpenTask>,
    on: Option<&OpenTask>,
) -> Result<Posed, String> {
    let known = answer.posed.or(on.map(|task| task.posed));
    if let Some(posed) = known {
        return Ok(posed);
    }
    if answer.kind == AnswerKind::Test {
        return Ok(Posed::AsSource);
    }
    Err(match (open, question_of(answer)) {
        (Some(task), Some(q)) => {
            let whole = task.reference.trim();
            format!("turn: the open task is {whole}, and {q} is neither {whole} nor a part of it (a part is named {whole}.{q}), so say how {q} was posed: posed step_supplied, as_source or new_setting")
        }
        (None, Some(q)) => format!("turn: no task is open, so say how {q} was posed: posed step_supplied, as_source or new_setting"),
        (_, None) => "turn: no task is open, so say how this one was posed: posed step_supplied, as_source or new_setting".into(),
    })
}

fn write_answers(
    tx: &Connection,
    thread: &str,
    turn: &Turn,
    request: &TurnRequest,
    said: &Said,
    now_ms: i64,
) -> Result<Vec<Answered>, String> {
    if request.answers.is_empty() {
        return Ok(Vec::new());
    }
    let open = open_task(tx, thread, turn.no)?;
    let single = request.answers.len() == 1;
    let (sent_ms, sent_day) = said.sent_with(turn);
    let items = request.answers.iter().flat_map(|answer| &answer.items);
    let items = items.map(|part| part.item.clone()).collect();
    let mut past = Past::of(tx, said.own_ids, &items, &BTreeSet::new())?;
    let mut answers = Vec::new();
    let mut closes = None;
    for sent in &request.answers {
        let answer = as_said(sent, said, single);
        let named = question_of(&answer);
        let on = match &open {
            Some(task) if task.takes(tx, named)? => Some(task),
            _ => None,
        };
        let task = on.map(|task| task.task_no);
        if marked_before(tx, &said.looked_again.marks, &answer, task)? {
            return Err(LOOK_AGAIN.into());
        }
        closes = closes.or(task);
        let question = named.or(on.map(|task| task.reference.as_str()));
        let posed = posed_how(&answer, open.as_ref(), on)?;
        let (at_ms, day) = sat_when(&answer, &said.tests, sent_ms, &sent_day)?;
        let id = new_id("a")?;
        tx.execute(
            "INSERT INTO main.answers(answer_id, turn_no, task_no, kind, test, posed, help, confidence, source, at_ms, day, ref, guess)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                id,
                turn.no,
                task,
                answer.kind,
                answer.test,
                posed,
                answer.help,
                answer.confidence,
                answer.source,
                at_ms,
                day,
                question,
                answer.guess.then_some(1)
            ],
        )
        .map_err(fail)?;
        let no = tx.last_insert_rowid();
        past.give(
            no,
            Given {
                turn: turn.no,
                task,
                posed,
                at_ms,
                kind: answer.kind,
                test: answer.test.clone(),
                help: answer.help,
                source: answer.source,
                guess: answer.guess,
            },
        );
        let mut marks = Vec::new();
        for part in &answer.items {
            let verdict = past.mark(no, &part.item, part.mark, part.error, now_ms);
            tx.execute(
                "INSERT INTO main.answer_items(answer_no, item, mark, outcome, why, error) VALUES(?1, ?2, ?3, ?4, ?5, ?6)",
                params![no, part.item, part.mark, verdict.outcome, verdict.why, verdict.error],
            )
            .map_err(fail)?;
            let note = kept_words(part.note.as_deref())
                .or_else(|| request.noticed_beside(part, named.filter(|_| !single)));
            if let Some(note) = note {
                tx.execute(
                    "INSERT INTO main.notes(answer_no, item, text) VALUES(?1, ?2, ?3)",
                    params![no, part.item, note],
                )
                .map_err(fail)?;
            }
            marks.push(Marked {
                item: part.item.clone(),
                mark: part.mark,
                verdict,
            });
        }
        answers.push(Answered {
            no,
            id,
            named: named.map(str::to_owned),
            question: question.map(str::to_owned),
            confidence: answer.confidence,
            guess: answer.guess,
            marks,
        });
    }
    if let Some(task) = closes {
        tx.execute(
            "UPDATE main.tasks SET closed_turn = ?2 WHERE task_no = ?1 AND closed_turn IS NULL",
            params![task, turn.no],
        )
        .map_err(fail)?;
    }
    Ok(answers)
}

fn misplaced(noticed: &Noticed, answers: &[Answered]) -> Option<String> {
    let named = noticed.named_answer()?;
    let refs: Vec<&str> = answers.iter().filter_map(|a| a.named.as_deref()).collect();
    if answers.len() == 1 || refs.contains(&named) {
        return None;
    }
    let item = &noticed.item;
    Some(if answers.is_empty() {
        format!(
            "noticed on {item} named in_answer {named}, but this call has no answers; it is kept as said beside an answer"
        )
    } else {
        format!(
            "noticed on {item} named in_answer {named}, none of this call's answers ({}); it is kept as said beside them",
            refs.join(", ")
        )
    })
}

pub(crate) fn write(
    conn: &mut Connection,
    thread: &str,
    request: &Checked<'_>,
    row: Row<'_>,
    said: Said,
    now_ms: i64,
) -> Result<Committed, String> {
    let request: &TurnRequest = request;
    if said.looked_again.nothing_else && !request.answers.is_empty() {
        return Err(LOOK_AGAIN.into());
    }
    let tx = Transaction::new(conn, TransactionBehavior::Immediate).map_err(fail)?;
    let amended = matches!(row, Row::Unsent(_));
    let first = !amended
        && !tx
            .value::<bool>(
                "SELECT EXISTS(SELECT 1 FROM turns WHERE thread = ?1)",
                [thread],
            )
            .map_err(fail)?;
    let turn = write_call(&tx, thread, request, row, now_ms)?;
    let answers = write_answers(&tx, thread, &turn, request, &said, now_ms)?;
    let task = match &request.reply {
        Some(reply) => write_reply(&tx, thread, turn.no, reply)?,
        None => None,
    };
    if !said.own_ids {
        super::noticed::mark_mapped(&tx, turn.no).map_err(fail)?;
    }
    let noticed: Vec<&Noticed> = request
        .noticed
        .iter()
        .filter(|noticed| noticed.saw == Saw::Gap || !said.assent)
        .collect();
    let mut warnings: Vec<String> = noticed
        .iter()
        .filter_map(|noticed| misplaced(noticed, &answers))
        .collect();
    super::noticed::write(&tx, turn.no, said.sent_with(&turn).0, &noticed, &answers)
        .map_err(fail)?;
    let (mut standing, ended) = super::standing::from_turn(
        &tx,
        turn.no,
        &request.standing,
        said.message.as_deref(),
        now_ms,
        &mut warnings,
    );
    if let Some(on) = request.answers_only {
        tx.execute(
            "INSERT INTO wishes(turn_no, wish, state, at_ms) VALUES(?1, 'answers_only', ?2, ?3)",
            params![turn.no, on, now_ms],
        )
        .map_err(fail)?;
    }
    let mut cuts = Vec::new();
    for leave in &request.leave {
        let holds = kept_words(leave.holds.as_deref());
        let cut = leave.choice == Choice::Cut;
        let against = turn
            .target
            .as_ref()
            .or(said.only_test_to_come.as_ref().filter(|_| cut));
        tx.execute(
            "INSERT INTO choices(turn_no, item, target, choice, holds, at_ms) VALUES(?1, ?2, ?3, ?4, ?5, ?6)",
            params![turn.no, leave.item, against, leave.choice, holds, now_ms],
        )
        .map_err(fail)?;
        if cut {
            cuts.push((
                leave.item.clone(),
                against.cloned(),
                holds.map(str::to_owned),
            ));
        }
    }
    let mut disputed = Vec::new();
    let by_window = said.disputes.iter().filter(|dispute| {
        let named = |sent: &Dispute| sent.item.trim() == dispute.item.trim();
        !amended && !request.dispute.iter().any(named)
    });
    for dispute in request.dispute.iter().chain(by_window) {
        match record_dispute(&tx, dispute, turn.no, now_ms).map_err(fail)? {
            Some(found) => disputed.push(found),
            None => warnings.push(format!(
                "the disputed mark on {} was not recorded: no answer marked on it was found",
                dispute.item.trim()
            )),
        }
    }
    let corrected = correct(&tx, &request.correct, turn.no, said.own_ids, now_ms)?;
    if request.end_sitting {
        tx.execute(
            "INSERT INTO sitting_ends(turn_no, at_ms) VALUES(?1, ?2)",
            params![turn.no, now_ms],
        )
        .map_err(fail)?;
    }
    for opening in &request.opening {
        tx.execute(
            "INSERT INTO openings(turn_no, target, ref, items_json, text, key, at_ms) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                turn.no,
                turn.target,
                opening.reference.trim(),
                serde_json::to_string(&opening.items).map_err(fail)?,
                opening.text.trim(),
                opening.key.trim(),
                now_ms
            ],
        )
        .map_err(fail)?;
    }
    let asking: Vec<i64> = tx
        .values(
            "SELECT task_no FROM tasks WHERE turn_no = ?1 OR task_no = ?2 ORDER BY task_no = ?2, task_no",
            params![turn.no, task],
        )
        .map_err(fail)?;
    for task in asking {
        super::check::link(&tx, task, turn.no, now_ms)?;
    }
    tx.commit().map_err(fail)?;
    super::standing::finish(ended, now_ms, &mut standing, &mut warnings);
    Ok(Committed {
        thread: thread.to_owned(),
        corrected,
        disputed,
        turn_no: turn.no,
        task,
        turn_id: turn.id,
        first,
        amended,
        answers,
        cuts,
        target: turn.target,
        standing,
        warnings,
    })
}

fn write_reply(
    tx: &Connection,
    thread: &str,
    turn_no: i64,
    reply: &ReplyRecord,
) -> Result<Option<i64>, String> {
    for explained in reply.explained.iter().flatten() {
        if let Some(form) = kept_words(Some(&explained.form)) {
            tx.execute(
                "INSERT OR IGNORE INTO explained_as(turn_no, item, form) VALUES(?1, ?2, ?3)",
                params![turn_no, explained.item, form],
            )
            .map_err(fail)?;
        }
    }
    for (how, items) in [
        ("explained", &reply.explained_items()),
        ("hinted", &reply.hinted),
        ("worked", &reply.worked),
        ("read", &reply.read),
    ] {
        for item in items {
            tx.execute(
                "INSERT OR IGNORE INTO touches(turn_no, item, how) VALUES(?1, ?2, ?3)",
                params![turn_no, item, how],
            )
            .map_err(fail)?;
        }
    }
    let Some(task) = &reply.task else {
        return Ok(None);
    };
    let again = tx.row::<(i64,)>(
        "SELECT task_no FROM tasks WHERE closed_turn IS NULL AND thread = ?1 AND ref = ?2 AND posed = ?3
          ORDER BY task_no DESC LIMIT 1",
        params![thread, task.reference.trim(), task.posed],
    );
    let task_no = match again.map_err(fail)? {
        Some((task_no,)) => task_no,
        None => {
            tx.execute(
                "UPDATE main.tasks SET closed_turn = ?1 WHERE closed_turn IS NULL AND thread = ?2",
                params![turn_no, thread],
            )
            .map_err(fail)?;
            tx.execute(
                "INSERT INTO main.tasks(turn_no, thread, ref, posed) VALUES(?1, ?2, ?3, ?4)",
                params![turn_no, thread, task.reference.trim(), task.posed],
            )
            .map_err(fail)?;
            tx.last_insert_rowid()
        }
    };
    for item in &task.items {
        tx.execute(
            "INSERT OR IGNORE INTO main.task_items(task_no, item) VALUES(?1, ?2)",
            params![task_no, item],
        )
        .map_err(fail)?;
    }
    Ok(Some(task_no))
}

impl TurnRequest {
    fn noticed_beside(&self, part: &ItemMark, named: Option<&str>) -> Option<&str> {
        let wanted = if part.mark == Mark::Right {
            Saw::Used
        } else {
            Saw::Gap
        };
        self.noticed
            .iter()
            .filter(|noticed| noticed.saw == wanted && noticed.item.trim() == part.item.trim())
            .find(|noticed| {
                let its_answer = noticed.named_answer();
                named.is_none() || its_answer.is_none() || its_answer == named
            })
            .map(|noticed| noticed.words.trim())
    }
}

impl Said {
    fn sent_with(&self, turn: &Turn) -> (i64, String) {
        match self.sent_ms.filter(|sent| *sent < turn.at_ms) {
            Some(sent) => (sent, crate::sittings::local_day(sent).to_string()),
            None => (turn.at_ms, turn.day.clone()),
        }
    }
}

fn plan_only(request: &TurnRequest) -> bool {
    request.plan.is_some()
        && request.message.is_none()
        && request.learner_text.is_none()
        && request.reply.is_none()
        && request.answers.is_empty()
        && request.ticket.is_none()
        && request.answers_only.is_none()
        && request.leave.is_empty()
        && request.correct.is_empty()
        && request.dispute.is_empty()
        && !request.end_sitting
        && !request.just_checks
        && request.opening.is_empty()
        && request.noticed.is_empty()
        && request.standing.is_empty()
}

pub(crate) const PLANNER_BY_WINDOW: &str = "The window starts the planning run with this brief and brings its report back to you as a message from the planner. Teach meanwhile, as the guidance says.";
pub(crate) const PLANNER_BY_TUTOR: &str =
    "Start the magnesium:planner agent with this brief, then reply as usual.";

fn planning(conn: Option<&Connection>, request: &TurnRequest) -> Option<Value> {
    let plan = request.plan.as_ref()?;
    let note = if crate::mcp::catalog::window_surface() {
        PLANNER_BY_WINDOW
    } else {
        PLANNER_BY_TUTOR
    };
    let brief = facts::with_standing(conn, plan.brief.trim());
    Some(json!({"target": plan.target.trim(), "brief": brief, "note": note}))
}

fn adds_to_message(request: &TurnRequest) -> bool {
    (request.reply.is_some()
        || !request.answers.is_empty()
        || !request.opening.is_empty()
        || !request.noticed.is_empty()
        || !request.standing.is_empty()
        || !request.correct.is_empty())
        && request.ticket.is_none()
        && request.answers_only.is_none()
        && request.leave.is_empty()
        && request.dispute.is_empty()
        && !request.end_sitting
        && !request.just_checks
}

pub(crate) const REPLAYED: &str =
    "This turn was already recorded exactly as sent, and nothing was added. Do not send it again.";

fn replay(
    conn: &Connection,
    thread: &str,
    message_waits: bool,
    request: &TurnRequest,
) -> Result<Option<Value>, String> {
    if message_waits {
        return Ok(None);
    }
    let latest = conn.row::<(i64, String, String)>(
        "SELECT turn_no, turn_id, record_json FROM turns WHERE thread = ?1 ORDER BY turn_no DESC LIMIT 1",
        [thread],
    );
    let Some((turn_no, turn_id, kept)) = latest.map_err(fail)? else {
        return Ok(None);
    };
    let sent = serde_json::to_value(request).map_err(fail)?;
    if serde_json::from_str::<Value>(&kept).ok() != Some(sent) {
        return Ok(None);
    }
    let mut out = json!({"turn": turn_id, "replayed": REPLAYED});
    let (answer, ended) = conn
        .row::<(Option<String>, bool)>(
            "SELECT (SELECT answer_id FROM answers WHERE turn_no = ?1 ORDER BY answer_no LIMIT 1),
                    EXISTS(SELECT 1 FROM sitting_ends WHERE turn_no = ?1)",
            [turn_no],
        )
        .map_err(fail)?
        .unwrap_or_default();
    if let Some(answer) = answer {
        out["answer"] = json!(answer);
    }
    if ended {
        out["sitting_ended"] = json!("Sitting ended.");
    }
    if let Some(task) = facts::open_task(conn, thread) {
        out["open_task"] = json!(task);
    }
    if let Some(plan) = planning(Some(conn), request) {
        out["planning"] = plan;
    }
    Ok(Some(out))
}

fn correct(
    tx: &Connection,
    sent: &[Correction],
    turn_no: i64,
    own_ids: bool,
    now_ms: i64,
) -> Result<Vec<Corrected>, String> {
    if sent.is_empty() {
        return Ok(Vec::new());
    }
    let mut ids = BTreeMap::new();
    let mut fixes = Vec::new();
    for correction in sent {
        let (answer, item) = (correction.answer.trim(), correction.item.trim());
        let found = tx.row::<(i64, bool, bool)>(
            "SELECT m.answer_no, EXISTS(SELECT 1 FROM answers a WHERE a.answer_no = m.answer_no),
                    EXISTS(SELECT 1 FROM answer_items i WHERE i.answer_no = m.answer_no AND i.item = ?2)
               FROM main.answers m WHERE m.answer_id = ?1",
            [answer, item],
        );
        let no = match found.map_err(fail)? {
            Some((no, true, true)) => no,
            Some((_, true, false)) => {
                return Err(format!(
                    "turn: answer {} did not use {item}",
                    correction.answer
                ));
            }
            Some((_, false, _)) => {
                return Err(format!(
                    "turn: the learner said {} was no answer, so it has no mark to correct",
                    correction.answer
                ));
            }
            None => return Err(format!("turn: no answer {} to correct", correction.answer)),
        };
        ids.insert(no, answer.to_owned());
        fixes.push(Fix {
            answer: no,
            item: item.to_owned(),
            mark: correction.mark,
            error: correction.error,
            source: correction.source,
            at_ms: now_ms,
        });
    }
    let answers: BTreeSet<i64> = ids.keys().copied().collect();
    let mut items = BTreeSet::new();
    for answer in &answers {
        items.extend(items_of(tx, *answer)?);
    }
    let mut past = Past::of(tx, own_ids, &items, &answers)?;
    let mut corrected = Vec::new();
    for (nth, (fix, verdict)) in past.correct(&fixes).into_iter().enumerate() {
        let note = sent
            .get(nth)
            .and_then(|sent| kept_words(sent.note.as_deref()));
        tx.execute(
            "INSERT INTO main.corrections(answer_no, item, turn_no, mark, outcome, why, note, at_ms, error, source)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                fix.answer,
                fix.item,
                turn_no,
                fix.mark,
                verdict.outcome,
                verdict.why,
                note,
                now_ms,
                verdict.error,
                fix.source
            ],
        )
        .map_err(fail)?;
        corrected.push(Corrected {
            answer: ids[&fix.answer].clone(),
            item: fix.item,
            mark: fix.mark,
            verdict,
        });
    }
    Ok(corrected)
}

fn items_of(tx: &Connection, answer: i64) -> Result<Vec<String>, String> {
    tx.values(
        "SELECT item FROM answer_items WHERE answer_no = ?1",
        [answer],
    )
    .map_err(fail)
}

fn record_dispute(
    tx: &Connection,
    dispute: &Dispute,
    turn_no: i64,
    now_ms: i64,
) -> rusqlite::Result<Option<Disputed>> {
    let item = dispute.item.trim();
    let found = tx.row::<(i64, _, _, _)>(
        "SELECT a.answer_no, a.answer_id, m.mark, coalesce(
                  (SELECT c.note FROM corrections c WHERE c.answer_no = a.answer_no AND c.item = m.item
                    ORDER BY c.correction_no DESC LIMIT 1),
                  (SELECT n.text FROM notes n WHERE n.answer_no = a.answer_no AND n.item = m.item))
           FROM marks m JOIN answers a ON a.answer_no = m.answer_no
          WHERE m.item = ?1 AND (?2 IS NULL OR a.answer_id = ?2) ORDER BY a.answer_no DESC LIMIT 1",
        params![item, kept_words(dispute.answer.as_deref())],
    )?;
    let Some((answer_no, answer, mark, note)) = found else {
        return Ok(None);
    };
    tx.execute(
        "INSERT INTO main.disputes(turn_no, answer_no, item, at_ms) VALUES(?1, ?2, ?3, ?4)",
        params![turn_no, answer_no, item, now_ms],
    )?;
    Ok(Some(Disputed {
        answer,
        item: item.to_owned(),
        mark,
        note,
    }))
}

pub(crate) const LOOK_AGAIN: &str = "turn: the learner asked you to look at a mark again, which is no new answer: send correct if that mark was wrong, and no answer for the same work.";

fn marked_before(
    tx: &Connection,
    marks: &[Dispute],
    answer: &AnswerRecord,
    on_task: Option<i64>,
) -> Result<bool, String> {
    let question = question_of(answer).map(str::to_lowercase);
    for mark in marks {
        let found = tx.row::<(i64, Option<i64>, Option<String>)>(
            "SELECT answer_no, task_no, lower(ref) FROM answers WHERE answer_id = ?1",
            [mark.answer.as_deref()],
        );
        let Some((answer_no, task_no, reference)) = found.map_err(fail)? else {
            continue;
        };
        if on_task.is_some() && on_task != task_no {
            continue;
        }
        let used = items_of(tx, answer_no)?;
        if on_task.is_some()
            || (question.is_some() && question == reference)
            || answer.items.iter().any(|part| used.contains(&part.item))
        {
            return Ok(true);
        }
    }
    Ok(false)
}

fn looked_again(conn: &Connection, events: &[&str]) -> LookedAgain {
    if !crate::mcp::catalog::window_surface() {
        return LookedAgain::default();
    }
    let said = events
        .iter()
        .map(|event| {
            super::log::metadata(conn, event)
                .and_then(|kept| kept.said)
                .map(|said| said.disputes)
                .unwrap_or_default()
        })
        .collect::<Vec<_>>();
    LookedAgain {
        nothing_else: !said.is_empty() && said.iter().all(|disputes| !disputes.is_empty()),
        marks: said
            .into_iter()
            .flatten()
            .map(|dispute| Dispute {
                item: dispute.item,
                answer: Some(dispute.answer),
            })
            .collect(),
    }
}

fn answering_event<'a>(conn: &Connection, captured: &'a Captured) -> Option<(&'a str, i64)> {
    use message::MessageIntent::{Answer, Talk};
    let newest = captured.event.as_deref()?;
    let waiting = std::iter::once(newest)
        .chain(captured.others.iter().map(String::as_str))
        .map(|event| {
            let sent_as = super::log::metadata(conn, event).and_then(|m| m.intent);
            (event, sent_as)
        })
        .collect::<Vec<_>>();
    let sent = |wanted: &dyn Fn(Option<message::MessageIntent>) -> bool| {
        waiting
            .iter()
            .find(|(_, sent_as)| wanted(*sent_as))
            .map(|(event, _)| *event)
    };
    sent(&|sent_as| sent_as == Some(Answer))
        .or_else(|| sent(&|sent_as| sent_as != Some(Talk)))
        .filter(|event| *event != newest)
        .and_then(|event| Some((event, super::log::sent_at(conn, event)?)))
}

pub(crate) const NO_REPLY: &str = "This turn records no reply yet. If your reply explains, hints at or works an item, or sets a task other than the open one, send turn again with reply, and with answers for marks not sent yet, before you write it.";

const ASSENT: [&str; 39] = [
    "ok",
    "okay",
    "k",
    "kk",
    "yes",
    "yep",
    "yeah",
    "ya",
    "y",
    "sure",
    "right",
    "alright",
    "cool",
    "nice",
    "great",
    "good",
    "perfect",
    "thanks",
    "thank",
    "you",
    "thx",
    "ty",
    "got",
    "it",
    "i",
    "see",
    "gotcha",
    "understood",
    "makes",
    "sense",
    "that",
    "next",
    "continue",
    "go",
    "on",
    "ahead",
    "keep",
    "going",
    "done",
];

pub(super) fn own_words(text: &str) -> &str {
    text.strip_prefix("> ")
        .and_then(|quoted| quoted.split_once("\n\n"))
        .filter(|(quote, _)| !quote.contains('\n'))
        .map_or(text, |(_, own)| own)
}

fn pictograph(c: char) -> bool {
    matches!(c, '\u{2600}'..='\u{27bf}' | '\u{1f000}'..='\u{1faff}' | '\u{fe0f}' | '\u{200d}')
}

fn between_words(c: char) -> bool {
    c.is_whitespace()
        || pictograph(c)
        || ",.!;:()\"~-\u{2013}\u{2014}\u{2026}\u{201c}\u{201d}".contains(c)
}

pub(crate) fn only_assent(text: &str) -> bool {
    let text = own_words(text);
    let words: Vec<String> = text
        .split(between_words)
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect();
    if words.is_empty() {
        return text.contains(pictograph);
    }
    let spelled = words.len() == 1 || words.iter().any(|word| word.chars().count() > 1);
    words
        .iter()
        .enumerate()
        .all(|(at, word)| match word.as_str() {
            "i" => matches!(words.get(at + 1).map(String::as_str), Some("see" | "got")),
            "y" | "k" => spelled,
            word => ASSENT.contains(&word),
        })
}

fn window_disputes(chosen: Vec<message::WindowDispute>) -> impl Iterator<Item = Dispute> {
    chosen.into_iter().map(|dispute| Dispute {
        item: dispute.item,
        answer: Some(dispute.answer),
    })
}

fn said_of(
    conn: &Connection,
    event: Option<&str>,
    sent: &[&str],
    reported: Option<&str>,
    by_report: Option<&HostContext>,
) -> Said {
    let messages: Vec<String> = match (by_report, reported) {
        (Some(_), Some(text)) => vec![text.to_owned()],
        _ => sent
            .iter()
            .filter_map(|event| super::log::text(conn, event))
            .collect(),
    };
    let message = (!messages.is_empty()).then(|| messages.join("\n"));
    Said {
        assent: message.as_deref().is_some_and(only_assent),
        message,
        ..chosen_of(conn, event, reported, by_report)
    }
}

fn chosen_of(
    conn: &Connection,
    event: Option<&str>,
    reported: Option<&str>,
    by_report: Option<&HostContext>,
) -> Said {
    let chosen = match (by_report, reported) {
        (Some(host), Some(text)) => crate::adapter::native_capture::said(host, text),
        _ => event.and_then(|event| super::log::metadata(conn, event)?.said),
    };
    if let Some(chosen) = chosen {
        return Said {
            confidence: chosen.confidence.map(|sure| match sure {
                message::Confidence::Sure => Sureness::Sure,
                message::Confidence::Unsure => Sureness::Unsure,
                message::Confidence::Guess => Sureness::Guess,
            }),
            source: chosen.source.map(|seen| match seen {
                message::SourceSeen::Closed => SourceState::Closed,
                message::SourceSeen::Open => SourceState::Open,
                message::SourceSeen::Peeked => SourceState::Peeked,
            }),
            disputes: window_disputes(chosen.disputes).collect(),
            ..Said::default()
        };
    }
    event
        .and_then(|event| super::log::text(conn, event))
        .or_else(|| reported.map(str::to_owned))
        .map(|text| said_in(&text))
        .unwrap_or_default()
}

pub(crate) fn commit(
    workspace: &Workspace,
    host: &HostContext,
    mut request: TurnRequest,
    now_ms: i64,
) -> Result<Value, String> {
    let problem = request.problem.take();
    let _ = crate::problems::note(
        workspace,
        crate::problems::Sender::Tutor,
        problem.as_deref(),
        now_ms,
    );
    commit_turn(workspace, host, request, now_ms)
}

fn commit_turn(
    workspace: &Workspace,
    host: &HostContext,
    request: TurnRequest,
    now_ms: i64,
) -> Result<Value, String> {
    Shaped::of(&request)?;
    if plan_only(&request) {
        let conn = super::store::open_read(workspace).ok().flatten();
        return Ok(json!({"planning": planning(conn.as_deref(), &request)}));
    }
    let thread = thread_key(host);
    let mut conn = super::store::open(workspace)?;
    let view = crate::course_map::record_view(workspace);
    let targets = view
        .as_ref()
        .map(|v| v.targets.iter().map(|t| t.slug.clone()).collect::<Vec<_>>())
        .unwrap_or_default();
    let kept = Kept::read(&conn, view.as_ref());
    let valid = Validation {
        items: view.as_ref().map(|v| &v.items),
        targets: &targets,
        kept: Some(&kept),
    };
    let mut request = moved_ids(request, &kept, valid.items);
    let unplaced = unplaced_noticed(&mut request, &valid);
    let checked = Shaped::of(&request)?.on_the_map(&valid)?;
    let own_ids = valid.items.is_none_or(|items| items.is_empty());
    let tests: Vec<MapTest> = view
        .as_ref()
        .map(|v| {
            v.targets
                .iter()
                .filter_map(|t| {
                    t.at.clone().map(|at| MapTest {
                        slug: t.slug.clone(),
                        label: t.label.clone(),
                        at,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let current = super::schedule::current_target(&conn, view.as_ref(), Some(&thread), now_ms);
    let target = choose_target(&request, &valid, current)?;
    let only_test_to_come = view
        .as_ref()
        .and_then(|v| super::schedule::only_test_to_come(&v.targets, now_ms));
    let message_waits = !super::log::waiting(&conn, host)?.is_empty();
    if let Some(out) = replay(&conn, &thread, message_waits, &request)? {
        return Ok(out);
    }
    let unsent = if adds_to_message(&request) && !message_waits {
        unsent_turn(&conn, &thread)?
    } else {
        None
    };
    let prepared = super::check::prepare(&conn, &thread, &request)?;
    let turn_id = TurnId::new()?;
    let captured = match &unsent {
        Some(unsent) => Captured {
            event: unsent.learner_event.clone(),
            others: match unsent.learner_event.as_deref() {
                Some(event) => super::log::waiting_before(&conn, host, event)?,
                None => Vec::new(),
            },
            reported: false,
        },
        None => capture(workspace, &conn, host, &request, &turn_id, now_ms)?,
    };
    let row = match unsent {
        Some(unsent) => Row::Unsent(unsent),
        None => Row::New {
            id: &turn_id,
            target,
            learner_event: captured.event.as_deref(),
            reported: captured.reported,
        },
    };
    let answering = captured
        .event
        .iter()
        .chain(&captured.others)
        .map(String::as_str)
        .collect::<Vec<_>>();
    let earlier = answering_event(&conn, &captured)
        .filter(|_| !request.answers.is_empty() && !captured.reported);
    let mut said = Said {
        own_ids,
        tests,
        only_test_to_come,
        sent_ms: earlier.map(|(_, sent_ms)| sent_ms),
        looked_again: looked_again(&conn, if captured.reported { &[] } else { &answering }),
        ..said_of(
            &conn,
            earlier
                .map(|(event, _)| event)
                .or(captured.event.as_deref()),
            if captured.reported { &[] } else { &answering },
            request.learner_text.as_deref(),
            captured.reported.then_some(host),
        )
    };
    if let Some(chosen) = earlier
        .and(captured.event.as_deref())
        .and_then(|event| super::log::metadata(&conn, event))
        .and_then(|kept| kept.said)
    {
        said.disputes.extend(window_disputes(chosen.disputes));
    }
    let mut committed = write(&mut conn, &thread, &checked, row, said, now_ms)?;
    let carried_on = crate::adapter::host::process_host_identity()
        .filter(|found| found.stored_session_id() == host.host_thread_id)
        .filter(|found| {
            crate::adapter::host::still_to_be(
                workspace,
                found,
                crate::adapter::host::Carried::Taught,
            )
            .unwrap_or(false)
        });
    committed.first |= carried_on.is_some();
    committed.warnings.extend(unplaced);
    for (item, target, holds) in &committed.cuts {
        let Some(target) = target else {
            committed.warnings.push(format!(
                "{item} was not cut from a test's plan: this lesson names no test and the map has no single test to come, so it leaves only the list kept with no test named"
            ));
            continue;
        };
        let reason = match holds {
            Some(holds) => format!("Cut by the learner in a lesson; they keep: {holds}"),
            None => "Cut by the learner in a lesson".to_owned(),
        };
        if let Err(error) = crate::course_map::cut_from_lesson(workspace, target, item, &reason) {
            committed
                .warnings
                .push(format!("{item} was not cut from the plan: {error}"));
        }
    }
    let mut closing = false;
    if request.end_sitting {
        closing =
            crate::closing::end_sitting(workspace, Some(host.host_thread_id.as_str()), now_ms)
                .is_ok_and(|(_, shown)| shown.is_some());
    }
    let mut out = facts::result(&conn, view.as_ref(), &committed, &request, now_ms);
    super::check::finish(&conn, &committed, &request, prepared, &mut out, now_ms);
    let told = carried_on.as_ref().is_some_and(|conversation| {
        crate::adapter::host::still_told(
            workspace,
            conversation,
            committed.target.as_deref(),
            now_ms,
        )
    });
    if told && let Some(out) = out.as_object_mut() {
        out.remove("state");
    }
    super::adapt::after_turn(workspace, &conn, &committed, &request, &mut out, now_ms);
    if let Some(lines) = out.get_mut("state").and_then(Value::as_array_mut)
        && committed.answers.is_empty()
        && carried_on.is_none()
        && let Some(words) = super::open_task_words(&conn, Some(&thread), now_ms)
    {
        lines.push(json!(words));
    }
    if committed.first && !crate::mcp::catalog::guided_by_the_window() {
        use crate::workspace::instructions::{InstructionStage, text};
        out["guidance"] = json!(text(if crate::mcp::catalog::window_surface() {
            InstructionStage::Window
        } else {
            InstructionStage::Lesson
        }));
    }
    if let Some(conversation) = &carried_on {
        let _ = crate::adapter::host::mark_carried(
            workspace,
            conversation,
            crate::adapter::host::Carried::Taught,
        );
    }
    if request.reply.is_none() && !request.end_sitting {
        out["reply"] = json!(NO_REPLY);
    }
    if let Some(plan) = planning(Some(&conn), &request) {
        out["planning"] = plan;
    }
    if closing {
        out["closing"] = json!(
            "Under your reply, Magnesium shows the learner what the record says they earned today and when each item can count next. Do not say it yourself. Set no task and ask no question: close in a line."
        );
    }
    Ok(out)
}
