use std::collections::BTreeSet;

use chrono::NaiveDate;
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::facts;
use super::store::fail;
use crate::ids::{ComputeReceipt, ItemId, TurnId};
use crate::learner::{HostContext, LearnerStore};
use crate::study_day::{PassWait, Rollover, pass_wait};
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

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum KeyHow {
    Computed,
    Written,
}

pub(crate) fn wire<T: Serialize>(value: &T) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

#[derive(Clone, Debug, Default, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TurnRequest {
    #[serde(default)]
    #[schemars(description = "Study/<target> slug; omit to keep current.")]
    pub(crate) target: Option<String>,
    #[serde(default)]
    #[schemars(
        description = "Learner message kind: answer (submitted an answer; default when answers is non-empty), question (asks a question), explain (asks for an explanation or worked solution), or talk (anything else)."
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
    #[schemars(description = "Corrections to earlier wrong marks; latest stands, history kept.")]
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
        description = "Second marker's verdicts for a second_marker packet; alone or with correct."
    )]
    pub(crate) second: Vec<super::check::SecondMark>,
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
    #[schemars(
        description = "Non-right miss kind: slip (only stands with a standing pass and no prior slip since it; otherwise recorded as gap) or gap."
    )]
    pub(crate) error: Option<ErrorKind>,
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
        description = "Question id/number (required when answers has multiple entries); a part of the open task is <task ref>.<part>, e.g. mocka.q3."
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
        description = "Source state while answering: closed (no notes/solutions open), open (notes/solutions visible), or peeked (checked mid-task). Unsaid, a right answer is practice."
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
        description = "Task framing if no task is open, the answer is not to the open task, or framing changed: step_supplied (hints/gives a step; cannot earn a pass), as_source (same form as source), or new_setting (different context/representation; needed to settle)."
    )]
    pub(crate) posed: Option<Posed>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[schemars(
        description = "true for a guess asked before teaching: practice, no pass, clears none, left out of forecast and calibration. Not with kind test."
    )]
    pub(crate) guess: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(
        description = "Learner's final answer as one expression, copied not corrected (2/4, x^2+2x+1, 2.145), when the task has a check; omit for prose. The result's symbolic_verdict is advice: you mark."
    )]
    pub(crate) expr: Option<String>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ItemMark {
    #[schemars(description = "Map item id (or stable short id if unmapped).")]
    pub(crate) item: String,
    pub(crate) mark: Mark,
    #[serde(default)]
    #[schemars(description = "One-line note on what broke (non-right or assisted).")]
    pub(crate) note: Option<String>,
    #[serde(default)]
    #[schemars(
        description = "Non-right miss kind: slip (right method with an arithmetic, sign, or copying slip; only stands when the item has a standing pass and no prior slip since it, otherwise recorded as gap) or gap (missing/wrong method or concept; clears standing passes)."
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
    pub(crate) explained: Option<Vec<String>>,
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

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TaskRecord {
    #[serde(rename = "ref")]
    #[schemars(description = "Task ref (map item id or drill ref).")]
    pub(crate) reference: String,
    #[schemars(description = "Tested item ids.")]
    pub(crate) items: Vec<String>,
    #[schemars(
        description = "step_supplied (hints/gives a step; cannot earn a pass), as_source (same form as source), or new_setting (different context/representation; required to settle)."
    )]
    pub(crate) posed: Posed,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(
        description = "How numeric/symbolic key was verified before posing: computed (requires a compute tool receipt on receipt; otherwise recorded as written) or written."
    )]
    pub(crate) key: Option<KeyHow>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(
        description = "Receipt returned by the compute tool (cmp_...) proving key: computed."
    )]
    pub(crate) receipt: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(description = "Exact task words as posed; kept for a second marker.")]
    pub(crate) text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(
        description = "Expected final answer as one unrounded SymPy expression, run sandboxed now and compared with answers.expr later: (x+1)**2, Rational(1,2), stats.t.ppf(0.975, 14). A check that fails to run refuses the turn."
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
    crate::learner::store::new_id(prefix).map_err(|e| e.to_string())
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Said {
    pub(crate) confidence: Option<Sureness>,
    pub(crate) source: Option<SourceState>,
    pub(crate) sees_source: bool,
    pub(crate) own_ids: bool,
    pub(crate) disputes: Vec<Dispute>,
    pub(crate) talk: bool,
    pub(crate) tests: Vec<MapTest>,
    pub(crate) only_test_to_come: Option<String>,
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

fn openness(state: SourceState) -> u8 {
    match state {
        SourceState::Closed => 0,
        SourceState::Open => 1,
        SourceState::Peeked => 2,
    }
}

fn most_open(one: Option<SourceState>, other: Option<SourceState>) -> Option<SourceState> {
    match (one, other) {
        (Some(a), Some(b)) => Some(if openness(a) >= openness(b) { a } else { b }),
        (found, None) | (None, found) => found,
    }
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
            said.source = most_open(said.source, state);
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

const SOURCE_UNSAID: &str = "the window did not say the source was closed";
const GUESSED: &str = "a guess asked for before teaching: it earns no pass and clears none";
pub(crate) const GUESS_NOT_TEST: &str = "turn: a real test is sat, not guessed before teaching: send a test mark without guess, or a guess as practice";
const SOURCE_NOT_SAID: &str =
    "the source's state was not said: a pass needs the notes and solutions closed";
const SEND_SOURCE: &str = "an answer came without its source: send source (closed, open or peeked) with each answer, as only a closed-book answer can earn a pass";
const SEVERAL_UNSAID: &str = "the window did not say the source was closed: a paper counts as closed when it is handed in from the window's timed sitting";

fn as_said(answer: &AnswerRecord, said: &Said, single: bool) -> (AnswerRecord, bool) {
    if answer.kind == AnswerKind::Test {
        return (answer.clone(), false);
    }
    let unsent = said.sees_source && said.source.is_none();
    let told = if unsent {
        answer.source.filter(|state| *state != SourceState::Closed)
    } else {
        most_open(said.source, answer.source)
    };
    let unsaid = told.is_none() && said.sees_source;
    let kept = AnswerRecord {
        confidence: if single {
            said.confidence.or(answer.confidence)
        } else {
            answer.confidence.or(said.confidence)
        },
        source: if unsaid {
            Some(SourceState::Open)
        } else {
            told
        },
        ..answer.clone()
    };
    (kept, unsaid)
}

pub(crate) struct Outcome {
    pub(crate) outcome: &'static str,
    pub(crate) why: String,
}

pub(crate) fn last_shown(
    tx: &Connection,
    item: &str,
    before_turn: i64,
    except_task: Option<i64>,
) -> Result<Option<i64>, String> {
    tx.query_row(
        "SELECT max(at) FROM (
           SELECT t.at_ms AS at FROM touches x JOIN turns t ON t.turn_no = x.turn_no
            WHERE x.item = ?1 AND x.turn_no < ?2
           UNION ALL
           SELECT t.at_ms FROM task_items i JOIN tasks k ON k.task_no = i.task_no JOIN turns t ON t.turn_no = k.turn_no
            WHERE i.item = ?1 AND k.task_no IS NOT ?3 AND k.turn_no < ?2
           UNION ALL
           SELECT a.at_ms FROM answer_items i JOIN answers a ON a.answer_no = i.answer_no
            WHERE i.item = ?1 AND a.turn_no < ?2 AND a.kind = 'practice')",
        params![item, before_turn, except_task],
        |r| r.get(0),
    )
    .map_err(fail)
}

const SLIP: &str = ", a slip: it clears no pass and earns none";

fn clock(at_ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(at_ms)
        .map(|t| t.with_timezone(&chrono::Local).format("%H:%M").to_string())
        .unwrap_or_default()
}

pub(crate) fn named_beside(
    tx: &Connection,
    item: &str,
    task_no: Option<i64>,
    now_ms: i64,
) -> Result<Option<String>, String> {
    let Some(task_no) = task_no else {
        return Ok(None);
    };
    let found: Option<(i64, String, String)> = tx
        .query_row(
            "SELECT t.at_ms, x.how, x.item
               FROM tasks k JOIN turns t ON t.turn_no = k.turn_no
               JOIN touches x ON x.turn_no = k.turn_no AND x.item <> ?1
              WHERE k.task_no = ?2
                AND NOT EXISTS (SELECT 1 FROM touches y WHERE y.item = ?1 AND y.turn_no < k.turn_no)
                AND NOT EXISTS (SELECT 1 FROM task_items i JOIN tasks j ON j.task_no = i.task_no
                                 WHERE i.item = ?1 AND j.turn_no < k.turn_no)
                AND NOT EXISTS (SELECT 1 FROM answer_items i JOIN answers a ON a.answer_no = i.answer_no
                                 WHERE i.item = ?1 AND a.turn_no <= k.turn_no)
              ORDER BY x.item, x.how LIMIT 1",
            params![item, task_no],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
        .map_err(fail)?;
    Ok(found
        .filter(|(at, _, _)| !pass_wait(Some(*at), now_ms, Rollover::current()).is_open())
        .map(|(at, how, other)| {
            let how = match how.as_str() {
                "hinted" => "hinted at",
                "worked" => "worked",
                "read" => "set reading on",
                _ => "explained",
            };
            format!(
                "first named in the reply at {} that {how} {other}: with no course map the record cannot tell the two apart",
                clock(at)
            )
        }))
}

fn own_id_rule(
    tx: &Connection,
    own_ids: bool,
    item: &str,
    task_no: Option<i64>,
    now_ms: i64,
    outcome: &mut Outcome,
) -> Result<(), String> {
    if own_ids
        && outcome.outcome == "pass"
        && let Some(why) = named_beside(tx, item, task_no, now_ms)?
    {
        *outcome = Outcome {
            outcome: "practised",
            why,
        };
    }
    Ok(())
}

pub(crate) fn decide(
    mark: Mark,
    answer: &AnswerRecord,
    posed: Posed,
    shown: Option<i64>,
    now_ms: i64,
) -> Outcome {
    let day = |ms: i64| crate::sittings::local_day(ms);
    if answer.kind == AnswerKind::Test {
        let test = answer.test.as_deref().unwrap_or("a real test");
        return Outcome {
            outcome: "test",
            why: format!("marked on {test}"),
        };
    }
    if answer.guess {
        return Outcome {
            outcome: "practised",
            why: GUESSED.into(),
        };
    }
    if answer.help != Help::None {
        return Outcome {
            outcome: "helped",
            why: format!("help given: {}", wire(&answer.help)),
        };
    }
    if mark != Mark::Right {
        return Outcome {
            outcome: "missed",
            why: wire(&mark),
        };
    }
    if posed == Posed::StepSupplied {
        return Outcome {
            outcome: "practised",
            why: "the task supplied a step it tests".into(),
        };
    }
    if let Some(source) = answer
        .source
        .filter(|s| matches!(s, SourceState::Open | SourceState::Peeked))
    {
        return Outcome {
            outcome: "practised",
            why: format!("the source was {}", wire(&source)),
        };
    }
    match pass_wait(shown, now_ms, Rollover::current()) {
        PassWait::SameDay { shown_ms, from_ms } => Outcome {
            outcome: "practised",
            why: format!(
                "shown or asked earlier today, at {}: it can count from {}",
                clock(shown_ms),
                moment(from_ms, now_ms)
            ),
        },
        PassWait::TooSoon { shown_ms, from_ms } => Outcome {
            outcome: "practised",
            why: format!(
                "shown or asked at {}, under 6 hours before: a pass needs a night's sleep and 6 hours between, so it can count from {}",
                clock(shown_ms),
                moment(from_ms, now_ms)
            ),
        },
        PassWait::Open if answer.source.is_none() => Outcome {
            outcome: "practised",
            why: SOURCE_NOT_SAID.into(),
        },
        PassWait::Open => match shown {
            Some(at) => Outcome {
                outcome: "pass",
                why: format!("from a blank page, last shown or asked {}", day(at)),
            },
            None => Outcome {
                outcome: "pass",
                why: "from a blank page, never shown or asked before".into(),
            },
        },
    }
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

struct OpenTask {
    task_no: i64,
    turn_no: i64,
    reference: String,
    posed: Posed,
}

const PART_MARKS: [char; 7] = ['.', ' ', ':', '/', '-', '_', '#'];

impl OpenTask {
    fn takes(&self, tx: &Connection, reference: Option<&str>) -> Result<bool, String> {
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
        let written: bool = tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM openings WHERE turn_no = ?1 AND lower(trim(ref)) = ?2)
                    AND NOT EXISTS(SELECT 1 FROM openings WHERE turn_no = ?1 AND lower(trim(ref)) = ?3)",
                params![self.turn_no, named, whole],
                |r| r.get(0),
            )
            .map_err(fail)?;
        if written {
            return Ok(true);
        }
        let words: Option<String> = tx
            .query_row(
                "SELECT text FROM task_words WHERE task_no = ?1",
                [self.task_no],
                |r| r.get(0),
            )
            .optional()
            .map_err(fail)?;
        Ok(words.is_some_and(|words| names_a_part(&words.to_lowercase(), &named)))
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

fn posed_from(text: &str) -> Posed {
    match text {
        "step_supplied" => Posed::StepSupplied,
        "new_setting" => Posed::NewSetting,
        _ => Posed::AsSource,
    }
}

fn open_task(tx: &Connection, thread: &str, turn_no: i64) -> Result<Option<OpenTask>, String> {
    tx.query_row(
        "SELECT task_no, turn_no, ref, posed FROM tasks k
          WHERE k.turn_no < ?1 AND (k.closed_turn IS NULL OR k.closed_turn = ?1)
            AND (k.thread = ?2 OR NOT EXISTS(SELECT 1 FROM tasks m WHERE m.thread = ?2 AND m.turn_no < ?1))
          ORDER BY k.task_no DESC LIMIT 1",
        params![turn_no, thread],
        |r| {
            Ok(OpenTask {
                task_no: r.get(0)?,
                turn_no: r.get(1)?,
                reference: r.get(2)?,
                posed: posed_from(&r.get::<_, String>(3)?),
            })
        },
    )
    .optional()
    .map_err(fail)
}

pub(crate) struct Captured {
    event: Option<String>,
    others: Vec<String>,
    reported: bool,
}

fn learner_store(workspace: &Workspace) -> Result<LearnerStore, String> {
    LearnerStore::open(
        &workspace.store_path(),
        &workspace.id().map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())
}

fn used_events(conn: &Connection, thread: &str) -> Result<BTreeSet<String>, String> {
    let mut statement = conn
        .prepare("SELECT learner_event FROM turns WHERE thread = ?1 AND learner_event IS NOT NULL")
        .map_err(fail)?;
    let rows = statement
        .query_map([thread], |r| r.get::<_, String>(0))
        .map_err(fail)?;
    rows.collect::<Result<_, _>>().map_err(fail)
}

fn pending_events(learner: &LearnerStore, host: &HostContext) -> Result<Vec<String>, String> {
    let mut statement = learner
        .conn
        .prepare(
            "SELECT event_id FROM learning_events
             WHERE host_kind = ?1 AND host_thread_id = ?2 AND speaker = 'learner'
               AND kind = 'message' AND processing = 'pending'
             ORDER BY event_no DESC LIMIT 16",
        )
        .map_err(fail)?;
    let rows = statement
        .query_map(params![host.host_kind, host.host_thread_id], |r| {
            r.get::<_, String>(0)
        })
        .map_err(fail)?;
    rows.collect::<Result<_, _>>().map_err(fail)
}

pub(crate) fn bind(
    learner: &LearnerStore,
    host: &HostContext,
    request_id: &str,
) -> Result<(), String> {
    let (_, active) = learner.binding(host).map_err(|e| e.to_string())?;
    if active {
        return Ok(());
    }
    learner
        .update_with_native_capture(
            host,
            json!({"schema": crate::learner::SCHEMA, "action": "update", "request_id": request_id,
                   "session": {"operation": "start", "client_ref": "lesson", "goal": "Lesson"}}),
            None,
        )
        .map(|_| ())
        .map_err(|e| e.to_string())
}

fn capture(
    workspace: &Workspace,
    learner: &LearnerStore,
    host: &HostContext,
    used: &BTreeSet<String>,
    request: &TurnRequest,
    turn_id: &str,
) -> Result<Captured, String> {
    let learner_text = request.learner_text.as_deref();
    if let Some(ticket) = request.ticket.as_deref() {
        let text = learner_text.ok_or(
            "turn: a ticket comes with learner_text, the learner's message exactly as written",
        )?;
        let ids = crate::adapter::start_with_ticket(
            workspace,
            host,
            learner,
            &format!("open-{turn_id}"),
            ticket,
            text,
        )?;
        if let Some(event) = ids.into_iter().find(|e| !used.contains(e)) {
            return Ok(Captured {
                event: Some(event),
                others: vec![],
                reported: false,
            });
        }
    }
    let pending = pending_events(learner, host)?
        .into_iter()
        .filter(|e| !used.contains(e))
        .collect::<Vec<_>>();
    if let Some((first, rest)) = pending.split_first() {
        return Ok(Captured {
            event: Some(first.clone()),
            others: rest.to_vec(),
            reported: false,
        });
    }
    let Some(text) = learner_text.filter(|t| !t.trim().is_empty()) else {
        return Err("turn: no learner message was captured for this turn. Record one turn per learner message, after they send it; when your host runs no hooks, pass learner_text with their words exactly as written.".into());
    };
    bind(learner, host, &format!("bind-{turn_id}"))?;
    let words = crate::adapter::native_capture::learner_text(host, text);
    let words = if words.trim().is_empty() {
        text
    } else {
        words.as_ref()
    };
    let result = learner
        .update_with_native_capture(
            host,
            json!({"schema": crate::learner::SCHEMA, "action": "update", "request_id": format!("said-{turn_id}"),
                   "reported_events": [{"external_event_key": format!("turn:{turn_id}"), "speaker": "learner",
                                        "kind": "message", "text": words}]}),
            None,
        )
        .map_err(|e| e.to_string())?;
    Ok(Captured {
        event: result.captured_event_ids.first().cloned(),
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
        let answered = conn
            .prepare("SELECT DISTINCT item FROM answer_items")
            .and_then(|mut statement| {
                statement
                    .query_map([], |r| r.get::<_, String>(0))?
                    .collect::<Result<BTreeSet<_>, _>>()
            })
            .unwrap_or_default();
        Self {
            answered,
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
) -> (TurnRequest, Vec<(String, String)>) {
    let mut moved = Vec::new();
    let mut rename = |id: &mut String| {
        if on_map.is_some_and(|items| items.contains_key(id.as_str())) {
            return;
        }
        if let Some(to) = kept.moves.moved_to(id) {
            if !moved.iter().any(|(from, _)| from == id) {
                moved.push((id.clone(), to.clone()));
            }
            *id = to;
        }
    };
    for answer in &mut request.answers {
        answer.items.iter_mut().for_each(|i| rename(&mut i.item));
    }
    if let Some(reply) = &mut request.reply {
        reply.explained.iter_mut().flatten().for_each(&mut rename);
        for list in [&mut reply.hinted, &mut reply.worked, &mut reply.read] {
            list.iter_mut().for_each(&mut rename);
        }
        if let Some(task) = &mut reply.task {
            task.items.iter_mut().for_each(&mut rename);
        }
    }
    request.leave.iter_mut().for_each(|l| rename(&mut l.item));
    for opening in &mut request.opening {
        opening.items.iter_mut().for_each(&mut rename);
    }
    (request, moved)
}

const ANSWERS_AT_MOST: usize = 40;

fn question_of(answer: &AnswerRecord) -> Option<&str> {
    answer
        .reference
        .as_deref()
        .map(str::trim)
        .filter(|r| !r.is_empty())
}

pub(crate) const EXPLAINED_FIRST: &str = "turn: the reply sets a task, so say what it explained first: list the items it explained or showed in reply.explained, or send an empty list when the task is asked cold.";

pub(super) const NAME_ITEMS: &str = "turn: an answer names each item it used, with its mark: a course map item id, or with no course map yet a short id of your own for the idea, such as variance-definition. Send this turn again with them: an answer sent as talk is not recorded.";

pub(super) fn check_items(request: &TurnRequest, valid: &Validation<'_>) -> Result<(), String> {
    let mut named = Vec::new();
    for answer in &request.answers {
        named.extend(answer.items.iter().map(|i| i.item.as_str()));
    }
    if let Some(reply) = &request.reply {
        for list in [
            reply.explained.as_deref().unwrap_or_default(),
            &reply.hinted,
            &reply.worked,
            &reply.read,
        ] {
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
        && text.len() > crate::learner::limits::EVENT_BYTES
    {
        return Err("turn: learner_text is too long for one message".into());
    }
    super::check::shape(request)
}

fn choose_target(
    conn: &Connection,
    thread: &str,
    request: &TurnRequest,
    valid: &Validation<'_>,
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
    let last: Option<String> = conn
        .query_row(
            "SELECT target FROM turns WHERE target IS NOT NULL ORDER BY (thread = ?1) DESC, turn_no DESC LIMIT 1",
            [thread],
            |r| r.get(0),
        )
        .optional()
        .map_err(fail)?;
    Ok(last.or_else(|| match valid.targets {
        [only] => Some(only.clone()),
        _ => None,
    }))
}

pub(crate) type Marked = (String, Mark, Outcome, Option<ErrorKind>);

pub(crate) struct Corrected {
    pub(crate) answer: String,
    pub(crate) item: String,
    pub(crate) mark: Mark,
    pub(crate) outcome: Outcome,
    pub(crate) error: Option<ErrorKind>,
}

pub(crate) struct Answered {
    pub(crate) id: String,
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
    pub(crate) turn_id: TurnId,
    pub(crate) first: bool,
    pub(crate) amended: bool,
    pub(crate) reported: bool,
    pub(crate) answers: Vec<Answered>,
    pub(crate) cuts: Vec<(String, Option<String>, Option<String>)>,
    pub(crate) target: Option<String>,
    pub(crate) warnings: Vec<String>,
}

pub(crate) enum Row<'a> {
    New {
        id: &'a TurnId,
        target: Option<String>,
        learner_event: Option<&'a str>,
        reported: bool,
    },
    Unsent(Unsent),
}

pub(crate) struct Unsent {
    learner_event: Option<String>,
    turn_no: i64,
    turn_id: TurnId,
    target: Option<String>,
    at_ms: i64,
    day: String,
}

const UNSENT: &str = "SELECT turn_no, turn_id, target, at_ms, day, learner_event FROM turns
  WHERE turn_no = (SELECT max(turn_no) FROM turns WHERE thread = ?1)
    AND reply_event IS NULL AND learner_reported = 0";

pub(crate) fn unsent_turn(conn: &Connection, thread: &str) -> Result<Option<Unsent>, String> {
    conn.query_row(UNSENT, [thread], |r| {
        Ok(Unsent {
            turn_no: r.get(0)?,
            turn_id: TurnId::parse(&r.get::<_, String>(1)?).map_err(|why| {
                rusqlite::Error::FromSqlConversionFailure(
                    1,
                    rusqlite::types::Type::Text,
                    why.into(),
                )
            })?,
            target: r.get(2)?,
            at_ms: r.get(3)?,
            day: r.get(4)?,
            learner_event: r.get(5)?,
        })
    })
    .optional()
    .map_err(fail)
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
    if said.talk && !request.answers.is_empty() {
        return Err(SENT_AS_TALK.into());
    }
    let tx = Transaction::new(conn, TransactionBehavior::Immediate).map_err(fail)?;
    let projected = super::state::projections_current(&tx);
    let amended = matches!(row, Row::Unsent(_));
    let (turn_no, turn_id, target, first, reported, at_ms, day) = match row {
        Row::New {
            id,
            target,
            learner_event,
            reported,
        } => {
            let day = crate::sittings::local_day(now_ms).to_string();
            let first: bool = !tx
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM turns WHERE thread = ?1)",
                    [thread],
                    |r| r.get(0),
                )
                .map_err(fail)?;
            let message = if !request.answers.is_empty() {
                Message::Answer
            } else {
                request.message.unwrap_or(Message::Talk)
            };
            tx.execute(
                "INSERT INTO turns(turn_id, thread, target, at_ms, day, message, learner_event, learner_reported, record_json)
                 VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![
                    id,
                    thread,
                    target,
                    now_ms,
                    day,
                    wire(&message),
                    learner_event,
                    reported,
                    serde_json::to_string(request).map_err(fail)?
                ],
            )
            .map_err(fail)?;
            let turn_no = tx.last_insert_rowid();
            (turn_no, id.to_owned(), target, first, reported, now_ms, day)
        }
        Row::Unsent(unsent) => {
            let still = unsent_turn(&tx, thread)?.is_some_and(|t| t.turn_no == unsent.turn_no);
            if !still {
                return Err("turn: the reply to the learner's latest message was sent while this call ran, so nothing more can be added to it".into());
            }
            if !request.answers.is_empty() {
                let recorded: Vec<String> = tx
                    .prepare("SELECT answer_id FROM answers WHERE turn_no = ?1 ORDER BY answer_no")
                    .and_then(|mut statement| {
                        statement
                            .query_map([unsent.turn_no], |r| r.get(0))?
                            .collect::<Result<_, _>>()
                    })
                    .map_err(fail)?;
                if !recorded.is_empty() {
                    return Err(format!(
                        "turn: the marks for the learner's latest message are recorded already, in {}: a message's answers go in one call. Change a mark with correct.",
                        recorded.join(", ")
                    ));
                }
            }
            tx.execute(
                "INSERT INTO amendments(turn_no, at_ms, record_json) VALUES(?1, ?2, ?3)",
                params![
                    unsent.turn_no,
                    now_ms,
                    serde_json::to_string(request).map_err(fail)?
                ],
            )
            .map_err(fail)?;
            (
                unsent.turn_no,
                unsent.turn_id,
                unsent.target,
                false,
                false,
                unsent.at_ms,
                unsent.day,
            )
        }
    };
    let mut warnings = Vec::new();
    let mut answered = Vec::new();
    let open = open_task(&tx, thread, turn_no)?;
    let mut answered_open = false;
    let single = request.answers.len() == 1;
    for sent in &request.answers {
        let (answer, source_unsaid) = as_said(sent, &said, single);
        let answer = &answer;
        if answer.kind == AnswerKind::Practice
            && answer.source.is_none()
            && !warnings.iter().any(|w| w == SEND_SOURCE)
        {
            warnings.push(SEND_SOURCE.into());
        }
        let on_task = match &open {
            Some(task) if task.takes(&tx, question_of(answer))? => Some(task),
            _ => None,
        };
        let task_no = on_task.map(|t| t.task_no);
        answered_open |= on_task.is_some();
        let question = question_of(answer)
            .map(str::to_owned)
            .or_else(|| on_task.map(|t| t.reference.clone()));
        let posed = match (on_task, answer.posed) {
            (_, Some(posed)) => posed,
            (Some(task), None) => task.posed,
            (None, None) if answer.kind == AnswerKind::Test => Posed::AsSource,
            (None, None) => {
                return Err(match (&open, question_of(answer)) {
                    (Some(task), Some(q)) => {
                        let whole = task.reference.trim();
                        format!("turn: the open task is {whole}, and {q} is neither {whole} nor a part of it (a part is named {whole}.{q}), so say how {q} was posed: posed step_supplied, as_source or new_setting")
                    }
                    (None, Some(q)) => format!("turn: no task is open, so say how {q} was posed: posed step_supplied, as_source or new_setting"),
                    (_, None) => "turn: no task is open, so say how this one was posed: posed step_supplied, as_source or new_setting".into(),
                });
            }
        };
        let (answer_at, answer_day) = sat_when(answer, &said.tests, at_ms, &day)?;
        let answer_id = new_id("a")?;
        tx.execute(
            "INSERT INTO answers(answer_id, turn_no, task_no, kind, test, posed, help, confidence, source, at_ms, day, ref, guess)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                answer_id,
                turn_no,
                task_no,
                wire(&answer.kind),
                answer.test,
                wire(&posed),
                wire(&answer.help),
                answer.confidence.as_ref().map(wire),
                answer.source.as_ref().map(wire),
                answer_at,
                answer_day,
                question,
                answer.guess.then_some(1)
            ],
        )
        .map_err(fail)?;
        let answer_no = tx.last_insert_rowid();
        let mut marks = Vec::new();
        for item in &answer.items {
            let shown = last_shown(&tx, &item.item, turn_no, task_no)?;
            let mut outcome = decide(item.mark, answer, posed, shown, at_ms);
            own_id_rule(&tx, said.own_ids, &item.item, task_no, at_ms, &mut outcome)?;
            if source_unsaid && outcome.why == "the source was open" {
                outcome.why = if single {
                    SOURCE_UNSAID
                } else {
                    SEVERAL_UNSAID
                }
                .into();
            }
            let error = if answer.guess {
                unkept_error(&item.item, item.error, &mut warnings);
                None
            } else {
                resolve_slip(
                    &tx,
                    &item.item,
                    answer_no,
                    answer_at,
                    item.mark,
                    answer.help,
                    item.error,
                    &mut warnings,
                )?
            };
            if error == Some(ErrorKind::Slip) && outcome.outcome == "missed" {
                outcome.why.push_str(SLIP);
            }
            tx.execute(
                "INSERT INTO answer_items(answer_no, item, mark, outcome, why, error) VALUES(?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    answer_no,
                    item.item,
                    wire(&item.mark),
                    outcome.outcome,
                    outcome.why,
                    error.as_ref().map(wire)
                ],
            )
            .map_err(fail)?;
            if let Some(note) = item
                .note
                .as_deref()
                .map(str::trim)
                .filter(|n| !n.is_empty())
            {
                if matches!(outcome.outcome, "missed" | "helped" | "test") {
                    tx.execute(
                        "INSERT INTO notes(answer_no, item, text) VALUES(?1, ?2, ?3)",
                        params![answer_no, item.item, note],
                    )
                    .map_err(fail)?;
                } else {
                    warnings.push(format!(
                        "the note on {} was not kept: a note is for a part missed or helped",
                        item.item
                    ));
                }
            }
            marks.push((item.item.clone(), item.mark, outcome, error));
        }
        answered.push(Answered {
            id: answer_id,
            question,
            confidence: answer.confidence,
            guess: answer.guess,
            marks,
        });
    }
    if let Some(task) = open.as_ref().map(|t| t.task_no).filter(|_| answered_open) {
        tx.execute(
            "UPDATE tasks SET closed_turn = ?2 WHERE task_no = ?1 AND closed_turn IS NULL",
            params![task, turn_no],
        )
        .map_err(fail)?;
    }
    if let Some(reply) = &request.reply {
        write_reply(&tx, thread, turn_no, reply, now_ms, &mut warnings)?;
    }
    if let Some(on) = request.answers_only {
        tx.execute(
            "INSERT INTO wishes(turn_no, wish, state, at_ms) VALUES(?1, 'answers_only', ?2, ?3)",
            params![turn_no, on, now_ms],
        )
        .map_err(fail)?;
    }
    let mut cuts = Vec::new();
    for leave in &request.leave {
        let holds = leave
            .holds
            .as_deref()
            .map(str::trim)
            .filter(|h| !h.is_empty());
        let against = match leave.choice {
            Choice::Cut => target.clone().or_else(|| said.only_test_to_come.clone()),
            _ => target.clone(),
        };
        tx.execute(
            "INSERT INTO choices(turn_no, item, target, choice, holds, at_ms) VALUES(?1, ?2, ?3, ?4, ?5, ?6)",
            params![turn_no, leave.item, against, wire(&leave.choice), holds, now_ms],
        )
        .map_err(fail)?;
        if leave.choice == Choice::Cut {
            cuts.push((leave.item.clone(), against, holds.map(str::to_owned)));
        }
    }
    let mut disputed = Vec::new();
    for dispute in request.dispute.iter().chain(
        said.disputes
            .iter()
            .filter(|d| !amended && !names(&request.dispute, d)),
    ) {
        match record_dispute(&tx, dispute, turn_no, now_ms)? {
            Ok(found) => disputed.push(found),
            Err(why) => warnings.push(why),
        }
    }
    let corrected = request
        .correct
        .iter()
        .map(|correction| {
            apply_correction(
                &tx,
                correction,
                turn_no,
                said.own_ids,
                now_ms,
                &mut warnings,
            )
        })
        .collect::<Result<Vec<_>, _>>()?;
    if request.end_sitting {
        tx.execute(
            "INSERT INTO sitting_ends(turn_no, at_ms) VALUES(?1, ?2)",
            params![turn_no, now_ms],
        )
        .map_err(fail)?;
    }
    for opening in &request.opening {
        tx.execute(
            "INSERT INTO openings(turn_no, target, ref, items_json, text, key, at_ms) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                turn_no,
                target,
                opening.reference.trim(),
                serde_json::to_string(&opening.items).map_err(fail)?,
                opening.text.trim(),
                opening.key.trim(),
                now_ms
            ],
        )
        .map_err(fail)?;
    }
    let mut touched: BTreeSet<String> = answered
        .iter()
        .flat_map(|answer| answer.marks.iter().map(|(item, _, _, _)| item.clone()))
        .collect();
    touched.extend(corrected.iter().map(|correction| correction.item.clone()));
    super::state::refresh(&tx, &touched, projected)?;
    tx.commit().map_err(fail)?;
    Ok(Committed {
        thread: thread.to_owned(),
        corrected,
        disputed,
        turn_no,
        turn_id,
        first,
        amended,
        reported,
        answers: answered,
        cuts,
        target,
        warnings,
    })
}

fn unkept_error(item: &str, requested: Option<ErrorKind>, warnings: &mut Vec<String>) {
    if requested.is_some() {
        warnings.push(format!(
            "the error kind on {item} was not kept: a guess asked for before teaching is neither a slip nor a gap"
        ));
    }
}

#[allow(clippy::too_many_arguments)]
fn resolve_slip(
    tx: &Connection,
    item: &str,
    before_answer: i64,
    at_ms: i64,
    mark: Mark,
    help: Help,
    requested: Option<ErrorKind>,
    warnings: &mut Vec<String>,
) -> Result<Option<ErrorKind>, String> {
    if mark == Mark::Right {
        if requested.is_some() {
            warnings.push(format!(
                "the error kind on {item} was not kept: it is for a part not marked right"
            ));
        }
        return Ok(None);
    }
    if requested != Some(ErrorKind::Slip) || help != Help::None {
        return Ok(requested);
    }
    let mut statement = tx
        .prepare(
            "SELECT a.kind, m.mark, m.outcome, a.help, m.error
               FROM marks m JOIN answers a ON a.answer_no = m.answer_no
              WHERE m.item = ?1
                AND a.answer_no <> ?2
                AND (a.at_ms < ?3 OR (a.at_ms = ?3 AND a.answer_no < ?2))
              ORDER BY a.at_ms, a.turn_no, a.answer_no",
        )
        .map_err(fail)?;
    let rows = statement
        .query_map(params![item, before_answer, at_ms], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, Option<String>>(4)?,
            ))
        })
        .map_err(fail)?;
    let mut has_pass = false;
    let mut slips_since_pass = 0usize;
    for row in rows {
        let (kind, prev_mark, outcome, prev_help, prev_error) = row.map_err(fail)?;
        let is_slip =
            prev_mark != "right" && prev_help == "none" && prev_error.as_deref() == Some("slip");
        let is_pass = if kind == "test" {
            prev_mark == "right"
        } else {
            outcome == "pass"
        };
        let is_reset = if kind == "test" {
            prev_mark != "right" && !is_slip
        } else {
            matches!(outcome.as_str(), "helped" | "missed") && !is_slip
        };
        if is_pass {
            has_pass = true;
            slips_since_pass = 0;
        } else if is_reset {
            has_pass = false;
            slips_since_pass = 0;
        } else if is_slip {
            slips_since_pass += 1;
        }
    }
    if !has_pass {
        warnings.push(format!(
            "the slip on {item} was recorded as a gap: {item} has no standing pass yet"
        ));
        return Ok(Some(ErrorKind::Gap));
    }
    if slips_since_pass >= 1 {
        warnings.push(format!(
            "the repeated slip on {item} was recorded as a gap: a second slip without a new pass clears the standing pass"
        ));
        return Ok(Some(ErrorKind::Gap));
    }
    Ok(Some(ErrorKind::Slip))
}

fn verified_key(
    tx: &Connection,
    task: &TaskRecord,
    now_ms: i64,
    warnings: &mut Vec<String>,
) -> Result<Option<KeyHow>, String> {
    let receipt = task
        .receipt
        .as_deref()
        .map(str::trim)
        .filter(|r| !r.is_empty());
    let has_receipt = match receipt.and_then(|text| ComputeReceipt::parse(text).ok()) {
        Some(receipt) => tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM computes WHERE receipt = ?1 AND at_ms <= ?2)",
                params![receipt, now_ms],
                |r| r.get::<_, bool>(0),
            )
            .map_err(fail)?,
        None => false,
    };
    match task.key {
        Some(KeyHow::Computed) => {
            if has_receipt {
                Ok(Some(KeyHow::Computed))
            } else {
                warnings.push(format!(
                    "task {} claimed key: computed without a valid compute receipt; recorded as written instead",
                    task.reference.trim()
                ));
                Ok(Some(KeyHow::Written))
            }
        }
        None if receipt.is_some() => {
            if has_receipt {
                Ok(Some(KeyHow::Computed))
            } else {
                warnings.push(format!(
                    "task {} passed an unknown compute receipt; key not recorded as computed",
                    task.reference.trim()
                ));
                Ok(None)
            }
        }
        other => Ok(other),
    }
}

fn write_reply(
    tx: &Connection,
    thread: &str,
    turn_no: i64,
    reply: &ReplyRecord,
    now_ms: i64,
    warnings: &mut Vec<String>,
) -> Result<(), String> {
    for (how, items) in [
        ("explained", reply.explained.as_deref().unwrap_or_default()),
        ("hinted", reply.hinted.as_slice()),
        ("worked", reply.worked.as_slice()),
        ("read", reply.read.as_slice()),
    ] {
        for item in items {
            tx.execute(
                "INSERT OR IGNORE INTO touches(turn_no, item, how) VALUES(?1, ?2, ?3)",
                params![turn_no, item, how],
            )
            .map_err(fail)?;
        }
    }
    if let Some(task) = &reply.task {
        let again: Option<i64> = tx
            .query_row(
                "SELECT task_no FROM tasks WHERE closed_turn IS NULL AND thread = ?1 AND ref = ?2 AND posed = ?3
                  ORDER BY task_no DESC LIMIT 1",
                params![thread, task.reference.trim(), wire(&task.posed)],
                |r| r.get(0),
            )
            .optional()
            .map_err(fail)?;
        if let Some(task_no) = again {
            for item in &task.items {
                tx.execute(
                    "INSERT OR IGNORE INTO task_items(task_no, item) VALUES(?1, ?2)",
                    params![task_no, item],
                )
                .map_err(fail)?;
            }
            return Ok(());
        }
        let key = verified_key(tx, task, now_ms, warnings)?;
        tx.execute(
            "UPDATE tasks SET closed_turn = ?1 WHERE closed_turn IS NULL AND thread = ?2",
            params![turn_no, thread],
        )
        .map_err(fail)?;
        tx.execute(
            "INSERT INTO tasks(turn_no, thread, ref, posed, key) VALUES(?1, ?2, ?3, ?4, ?5)",
            params![
                turn_no,
                thread,
                task.reference.trim(),
                wire(&task.posed),
                key.as_ref().map(wire)
            ],
        )
        .map_err(fail)?;
        let task_no = tx.last_insert_rowid();
        for item in &task.items {
            tx.execute(
                "INSERT OR IGNORE INTO task_items(task_no, item) VALUES(?1, ?2)",
                params![task_no, item],
            )
            .map_err(fail)?;
        }
    }
    Ok(())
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
        && request.second.is_empty()
}

pub(crate) const PLANNER_BY_WINDOW: &str = "The window starts the planning run with this brief and brings its report back to you as a message from the planner. Teach meanwhile, as the guidance says.";
pub(crate) const PLANNER_BY_TUTOR: &str =
    "Start the magnesium:planner agent with this brief, then reply as usual.";

fn planning(request: &TurnRequest) -> Option<Value> {
    let plan = request.plan.as_ref()?;
    let note = if crate::mcp::catalog::window_surface() {
        PLANNER_BY_WINDOW
    } else {
        PLANNER_BY_TUTOR
    };
    Some(json!({"target": plan.target.trim(), "brief": plan.brief.trim(), "note": note}))
}

fn adds_to_message(request: &TurnRequest) -> bool {
    (request.reply.is_some()
        || !request.answers.is_empty()
        || !request.opening.is_empty()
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
    learner: &LearnerStore,
    host: &HostContext,
    thread: &str,
    used: &BTreeSet<String>,
    request: &TurnRequest,
) -> Result<Option<Value>, String> {
    if pending_events(learner, host)?
        .iter()
        .any(|e| !used.contains(e))
    {
        return Ok(None);
    }
    let latest: Option<(i64, String, String)> = conn
        .query_row(
            "SELECT turn_no, turn_id, record_json FROM turns WHERE thread = ?1 ORDER BY turn_no DESC LIMIT 1",
            [thread],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
        .map_err(fail)?;
    let Some((turn_no, turn_id, kept)) = latest else {
        return Ok(None);
    };
    let sent = serde_json::to_value(request).map_err(fail)?;
    if serde_json::from_str::<Value>(&kept).ok() != Some(sent) {
        return Ok(None);
    }
    let mut out = json!({"turn": turn_id, "replayed": REPLAYED});
    let answer: Option<String> = conn
        .query_row(
            "SELECT answer_id FROM answers WHERE turn_no = ?1 ORDER BY answer_no LIMIT 1",
            [turn_no],
            |r| r.get(0),
        )
        .optional()
        .map_err(fail)?;
    if let Some(answer) = answer {
        out["answer"] = json!(answer);
    }
    let ended: i64 = conn
        .query_row(
            "SELECT count(*) FROM sitting_ends WHERE turn_no = ?1",
            [turn_no],
            |r| r.get(0),
        )
        .map_err(fail)?;
    if ended > 0 {
        out["sitting_ended"] = json!("Sitting ended.");
    }
    if let Some(task) = facts::open_task(conn, thread) {
        out["open_task"] = json!(task);
    }
    if let Some(plan) = planning(request) {
        out["planning"] = plan;
    }
    Ok(Some(out))
}

fn unwire<T: serde::de::DeserializeOwned>(text: &str) -> Result<T, String> {
    serde_json::from_value(json!(text)).map_err(fail)
}

struct StoredAnswer {
    answer_no: i64,
    turn_no: i64,
    task_no: Option<i64>,
    kind: String,
    test: Option<String>,
    posed: String,
    help: String,
    source: Option<String>,
    at_ms: i64,
    guess: bool,
}

fn apply_correction(
    tx: &Connection,
    correction: &Correction,
    turn_no: i64,
    own_ids: bool,
    now_ms: i64,
    warnings: &mut Vec<String>,
) -> Result<Corrected, String> {
    let item = correction.item.trim();
    let found = tx
        .query_row(
            "SELECT answer_no, turn_no, task_no, kind, test, coalesce(posed, 'as_source'), help, source, at_ms, coalesce(guess, 0)
               FROM answers WHERE answer_id = ?1",
            [correction.answer.trim()],
            |r| {
                Ok(StoredAnswer {
                    answer_no: r.get(0)?,
                    turn_no: r.get(1)?,
                    task_no: r.get(2)?,
                    kind: r.get(3)?,
                    test: r.get(4)?,
                    posed: r.get(5)?,
                    help: r.get(6)?,
                    source: r.get(7)?,
                    at_ms: r.get(8)?,
                    guess: r.get(9)?,
                })
            },
        )
        .optional()
        .map_err(fail)?;
    let Some(StoredAnswer {
        answer_no,
        turn_no: answer_turn,
        task_no,
        kind,
        test,
        posed,
        help,
        source,
        at_ms,
        guess,
    }) = found
    else {
        return Err(format!("turn: no answer {} to correct", correction.answer));
    };
    let used: bool = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM answer_items WHERE answer_no = ?1 AND item = ?2)",
            params![answer_no, item],
            |r| r.get(0),
        )
        .map_err(fail)?;
    if !used {
        return Err(format!(
            "turn: answer {} did not use {item}",
            correction.answer
        ));
    }
    let record = AnswerRecord {
        reference: None,
        items: Vec::new(),
        help: unwire(&help)?,
        confidence: None,
        source: source.as_deref().map(unwire).transpose()?,
        kind: unwire(&kind)?,
        test,
        sat_on: None,
        posed: None,
        guess,
        expr: None,
    };
    let shown = last_shown(tx, item, answer_turn, task_no)?;
    let mut outcome = decide(correction.mark, &record, unwire(&posed)?, shown, at_ms);
    own_id_rule(tx, own_ids, item, task_no, at_ms, &mut outcome)?;
    let error = if guess {
        unkept_error(item, correction.error, warnings);
        None
    } else {
        resolve_slip(
            tx,
            item,
            answer_no,
            at_ms,
            correction.mark,
            record.help,
            correction.error,
            warnings,
        )?
    };
    if error == Some(ErrorKind::Slip) && outcome.outcome == "missed" {
        outcome.why.push_str(SLIP);
    }
    let note = correction
        .note
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty() && matches!(outcome.outcome, "missed" | "helped"));
    tx.execute(
        "INSERT INTO corrections(answer_no, item, turn_no, mark, outcome, why, note, at_ms, error)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            answer_no,
            item,
            turn_no,
            wire(&correction.mark),
            outcome.outcome,
            outcome.why,
            note,
            now_ms,
            error.as_ref().map(wire)
        ],
    )
    .map_err(fail)?;
    Ok(Corrected {
        answer: correction.answer.trim().to_owned(),
        item: item.to_owned(),
        mark: correction.mark,
        outcome,
        error,
    })
}

fn names(list: &[Dispute], other: &Dispute) -> bool {
    list.iter().any(|d| d.item.trim() == other.item.trim())
}

fn record_dispute(
    tx: &Connection,
    dispute: &Dispute,
    turn_no: i64,
    now_ms: i64,
) -> Result<Result<Disputed, String>, String> {
    let item = dispute.item.trim();
    let found: Option<(i64, String, String)> = match dispute
        .answer
        .as_deref()
        .map(str::trim)
        .filter(|a| !a.is_empty())
    {
        Some(answer) => tx
            .query_row(
                "SELECT a.answer_no, a.answer_id, m.mark FROM marks m JOIN answers a ON a.answer_no = m.answer_no
                  WHERE a.answer_id = ?1 AND m.item = ?2",
                params![answer, item],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional(),
        None => tx
            .query_row(
                "SELECT a.answer_no, a.answer_id, m.mark FROM marks m JOIN answers a ON a.answer_no = m.answer_no
                  WHERE m.item = ?1 ORDER BY a.answer_no DESC LIMIT 1",
                [item],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional(),
    }
    .map_err(fail)?;
    let Some((answer_no, answer, mark)) = found else {
        return Ok(Err(format!(
            "the disputed mark on {item} was not recorded: no answer marked on it was found"
        )));
    };
    tx.execute(
        "INSERT INTO disputes(turn_no, answer_no, item, at_ms) VALUES(?1, ?2, ?3, ?4)",
        params![turn_no, answer_no, item, now_ms],
    )
    .map_err(fail)?;
    let note = tx
        .query_row(
            "SELECT coalesce(
               (SELECT c.note FROM corrections c WHERE c.answer_no = ?1 AND c.item = ?2 ORDER BY c.correction_no DESC LIMIT 1),
               (SELECT n.text FROM notes n WHERE n.answer_no = ?1 AND n.item = ?2))",
            params![answer_no, item],
            |r| r.get::<_, Option<String>>(0),
        )
        .map_err(fail)?;
    Ok(Ok(Disputed {
        answer,
        item: item.to_owned(),
        mark,
        note,
    }))
}

pub(crate) const SENT_AS_TALK: &str = "turn: the learner sent this message as talk, not as an answer to the task, so it carries no marks: send this turn again without answers, and mark the work when they hand it in.";

fn sent_as_talk(
    workspace: &Workspace,
    host: &HostContext,
    events: &[&str],
    reported: Option<&str>,
) -> bool {
    let talk = Some(crate::learner::MessageIntent::Talk);
    let intents = events
        .iter()
        .map(|event| super::search::event_metadata(workspace, event).and_then(|m| m.intent))
        .chain(reported.map(|text| crate::adapter::native_capture::intent(host, text)))
        .collect::<Vec<_>>();
    !intents.is_empty() && intents.iter().all(|intent| *intent == talk)
}

pub(crate) const AMENDED: &str =
    "Added to the turn for the learner's latest message, whose reply is not sent yet.";

pub(crate) const NO_REPLY: &str = "This turn records no reply yet. If your reply explains, hints at or works an item, or sets a task other than the open one, send turn again with reply, and with answers for marks not sent yet, before you write it.";

fn mark_handled(learner: &LearnerStore, host: &HostContext, turn_id: &str, captured: &Captured) {
    let Some(event) = captured.event.as_deref() else {
        return;
    };
    let dispositions = std::iter::once(json!({"event_id": event, "outcome": "processed"}))
        .chain(
            captured
                .others
                .iter()
                .map(|e| json!({"event_id": e, "outcome": "no_change"})),
        )
        .collect::<Vec<_>>();
    let _ = learner.update_with_native_capture(
        host,
        json!({"schema": crate::learner::SCHEMA, "action": "update",
               "request_id": format!("settle-{turn_id}"), "event_dispositions": dispositions}),
        None,
    );
}

fn said_of(
    workspace: &Workspace,
    event: Option<&str>,
    reported: Option<&str>,
    by_report: Option<&HostContext>,
) -> Said {
    let sees_source = crate::mcp::catalog::window_surface();
    let chosen = match (by_report, reported) {
        (Some(host), Some(text)) => crate::adapter::native_capture::said(host, text),
        _ => event.and_then(|event| super::search::event_said(workspace, event)),
    };
    if let Some(chosen) = chosen {
        return Said {
            confidence: chosen.confidence.map(|sure| match sure {
                crate::learner::Confidence::Sure => Sureness::Sure,
                crate::learner::Confidence::Unsure => Sureness::Unsure,
                crate::learner::Confidence::Guess => Sureness::Guess,
            }),
            source: chosen.source.map(|seen| match seen {
                crate::learner::SourceSeen::Closed => SourceState::Closed,
                crate::learner::SourceSeen::Open => SourceState::Open,
                crate::learner::SourceSeen::Peeked => SourceState::Peeked,
            }),
            disputes: chosen
                .disputes
                .into_iter()
                .map(|dispute| Dispute {
                    item: dispute.item,
                    answer: Some(dispute.answer),
                })
                .collect(),
            sees_source,
            ..Said::default()
        };
    }
    event
        .and_then(|event| super::search::event_text(workspace, event))
        .or_else(|| reported.map(str::to_owned))
        .map(|text| said_in(&text))
        .map(|said| Said {
            sees_source,
            ..said
        })
        .unwrap_or_else(|| Said {
            sees_source,
            ..Said::default()
        })
}

pub(crate) fn commit(
    workspace: &Workspace,
    host: &HostContext,
    request: TurnRequest,
    now_ms: i64,
) -> Result<Value, String> {
    Shaped::of(&request)?;
    if plan_only(&request) {
        return Ok(json!({"planning": planning(&request)}));
    }
    let thread = thread_key(host);
    let mut conn = super::store::open(workspace)?;
    if super::check::second_alone(&request) {
        return Ok(super::check::second_result(&conn, &request, now_ms));
    }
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
    let (request, moved) = moved_ids(request, &kept, valid.items);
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
    let target = choose_target(&conn, &thread, &request, &valid)?;
    let only_test_to_come = view
        .as_ref()
        .and_then(|v| super::schedule::only_test_to_come(&v.targets, now_ms));
    let learner = learner_store(workspace)?;
    let used = used_events(&conn, &thread)?;
    if let Some(out) = replay(&conn, &learner, host, &thread, &used, &request)? {
        return Ok(out);
    }
    let unsent = if adds_to_message(&request)
        && !pending_events(&learner, host)?
            .iter()
            .any(|e| !used.contains(e))
    {
        unsent_turn(&conn, &thread)?
    } else {
        None
    };
    let prepared = super::check::prepare(&conn, &thread, &request, now_ms)?;
    let mut committed = match unsent {
        Some(unsent) => {
            let said = Said {
                own_ids,
                tests,
                only_test_to_come,
                talk: sent_as_talk(
                    workspace,
                    host,
                    unsent.learner_event.as_deref().as_slice(),
                    None,
                ),
                ..said_of(workspace, unsent.learner_event.as_deref(), None, None)
            };
            write(
                &mut conn,
                &thread,
                &checked,
                Row::Unsent(unsent),
                said,
                now_ms,
            )?
        }
        None => {
            let turn_id = TurnId::new()?;
            let captured = capture(workspace, &learner, host, &used, &request, &turn_id)?;
            let row = Row::New {
                id: &turn_id,
                target,
                learner_event: captured.event.as_deref(),
                reported: captured.reported,
            };
            let answering = captured
                .event
                .iter()
                .chain(&captured.others)
                .map(String::as_str)
                .collect::<Vec<_>>();
            let said = Said {
                own_ids,
                tests,
                only_test_to_come,
                talk: sent_as_talk(
                    workspace,
                    host,
                    if captured.reported { &[] } else { &answering },
                    request
                        .learner_text
                        .as_deref()
                        .filter(|_| captured.reported),
                ),
                ..said_of(
                    workspace,
                    captured.event.as_deref(),
                    request.learner_text.as_deref(),
                    captured.reported.then_some(host),
                )
            };
            let committed = write(&mut conn, &thread, &checked, row, said, now_ms)?;
            mark_handled(&learner, host, &turn_id, &captured);
            committed
        }
    };
    for (from, to) in &moved {
        committed.warnings.push(format!(
            "{from} was moved on the course map into {to}, so this turn was recorded under {to}"
        ));
    }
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
    if request.end_sitting
        && super::fit::due(&conn, now_ms)
        && let Err(error) = super::fit::run(&mut conn, now_ms)
    {
        committed.warnings.push(format!(
            "the spacing weights were not fitted to this record: {error}"
        ));
    }
    let mut closing = None;
    if request.end_sitting {
        match crate::closing::end_sitting(workspace, Some(host.host_thread_id.as_str()), now_ms) {
            Ok((_, shown)) => closing = Some(shown.is_some()),
            Err(error) => committed.warnings.push(format!(
                "the sitting's summary for the learner was not made: {error}"
            )),
        }
    }
    let mut out = facts::result(&conn, view.as_ref(), &committed, &request, now_ms);
    super::check::finish(
        &conn,
        &|event| super::search::event_text(workspace, event),
        &committed,
        &request,
        prepared,
        &mut out,
        now_ms,
    );
    super::adapt::after_turn(workspace, &conn, &committed, &request, &mut out, now_ms);
    if let Some(lines) = out.get_mut("state").and_then(Value::as_array_mut)
        && committed.answers.is_empty()
        && let Some(words) = super::open_task_words(workspace, &conn, Some(&thread))
    {
        lines.push(json!(words));
    }
    if committed.first {
        match crate::workspace::instruction_bundle::lesson_guidance(
            workspace.control(),
            crate::mcp::catalog::window_surface(),
        ) {
            Ok(text) => out["guidance"] = json!(text),
            Err(error) => {
                out["guidance"] = json!(format!(
                    "The lesson's instructions did not load ({error}). Load them with context(action:\"instructions\", host:\"claude\", stage:\"lesson\")."
                ))
            }
        }
    }
    if request.reply.is_none() && !request.end_sitting {
        out["reply"] = json!(NO_REPLY);
    }
    if let Some(plan) = planning(&request) {
        out["planning"] = plan;
    }
    if closing == Some(true) {
        out["closing"] = json!(
            "Under your reply, Magnesium shows the learner what the record says they earned today and when each item can count next. Do not say it yourself. Set no task and ask no question: close in a line."
        );
    }
    Ok(out)
}
