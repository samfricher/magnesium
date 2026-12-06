use std::collections::BTreeSet;

use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::facts;
use super::store::fail;
use crate::learner::{HostContext, LearnerStore};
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

#[derive(Clone, Debug, Default, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TurnRequest {
    #[serde(default)]
    #[schemars(
        description = "The test or goal this lesson is for: its slug, the folder name under Study/. Leave it out to keep the one the last turn used."
    )]
    pub(crate) target: Option<String>,
    #[serde(default)]
    #[schemars(
        description = "What the learner's message was: answer (an answer to a task), question (a question of their own), explain (a request for an explanation or a worked solution) or talk (anything else). With answers set, it is answer."
    )]
    pub(crate) message: Option<Message>,
    #[serde(default)]
    #[schemars(
        description = "The learner's message exactly as written, byte for byte. Send it with ticket when the notice carries a native_capture ticket, or alone when a turn result says no hook captured the message; otherwise leave it out."
    )]
    pub(crate) learner_text: Option<String>,
    #[serde(default)]
    #[schemars(
        description = "The native_capture ticket from this message's notice, unchanged, when no lesson is open in this conversation yet. With learner_text it opens the lesson and keeps the message as the host saw it."
    )]
    pub(crate) ticket: Option<String>,
    #[serde(default)]
    #[schemars(
        description = "When the learner's message answers a task: its marks, as one entry. When it answers several at once, such as a paper returned whole or a real test's marks, one entry for each question, each with its ref, its own marks, help, confidence and source. Marks decided after this message's first turn call go in a later call, before the reply is sent: they are added to the same message, once."
    )]
    pub(crate) answers: Vec<AnswerRecord>,
    #[serde(default)]
    #[schemars(
        description = "What the reply you are about to send does: the items it explains, hints at or shows worked, and the task it sets. Decided after this message's first turn call, it goes in a later call, before the reply is sent, and is added to the same message."
    )]
    pub(crate) reply: Option<ReplyRecord>,
    #[serde(default)]
    #[schemars(
        description = "true when the learner asks for answers only: no tasks and no questions back. false when they ask for practice again. It ends with the sitting."
    )]
    pub(crate) answers_only: Option<bool>,
    #[serde(default)]
    #[schemars(
        description = "The learner's choice to leave an item: set_aside (stuck or tired; it comes back at the next sitting), cut (dropped from this test for time; it leaves the plan) or back (they take it up again)."
    )]
    pub(crate) leave: Vec<Leave>,
    #[serde(default)]
    #[schemars(
        description = "Your own earlier mark that was wrong, found later: the answer id a turn result gave, the item, and the mark it should have had. Each item of an answer is corrected once, and the runtime decides its outcome again."
    )]
    pub(crate) correct: Vec<Correction>,
    #[serde(default)]
    #[schemars(
        description = "Only from the marker agent, alone: an answer id with no items shows the task and the answer to mark; with items, its own marks for that answer."
    )]
    pub(crate) second_mark: Option<SecondMark>,
    #[serde(default)]
    #[schemars(
        description = "true when the learner ends this sitting, such as \"done for now\". Send opening with it."
    )]
    pub(crate) end_sitting: bool,
    #[serde(default)]
    #[schemars(
        description = "true when the learner asks for only the checks that are due, such as /magnesium:checks or \"just the checks\". The result's checks then list every due check for the whole sitting."
    )]
    pub(crate) just_checks: bool,
    #[serde(default)]
    #[schemars(
        description = "With end_sitting: the next sitting's opening tasks, written now so each key exists before the answer. One per item due at the next sitting: those this sitting did not reach and those missed today. A task may carry several due items; pose each whole."
    )]
    pub(crate) opening: Vec<Opening>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(
        description = "In the study window, which has no Agent tool: the brief for a planning run, when the learner names a test or goal or asks to re-plan. The window starts the planner with it and brings back its report. It may be sent alone. Elsewhere, start the magnesium:planner agent yourself."
    )]
    pub(crate) plan: Option<PlanBrief>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PlanBrief {
    #[schemars(
        description = "The target's slug, such as midterm-1: the folder name under Study/."
    )]
    pub(crate) target: String,
    #[schemars(
        description = "The brief, in lines: the learner's own words about the test or goal (what, when, how long, aids), the hours they have in their words or none, when and where they practise, and what they have already agreed or refused."
    )]
    pub(crate) brief: String,
}

pub(crate) const PLANNER_BRIEF_BYTES: usize = 4000;

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Opening {
    #[serde(rename = "ref")]
    #[schemars(
        description = "The task's own reference: a listed exercise's number, a drill's id, or a short name."
    )]
    pub(crate) reference: String,
    #[schemars(description = "The items it asks the learner to use, by item id.")]
    pub(crate) items: Vec<String>,
    #[schemars(description = "The task exactly as it will be posed.")]
    pub(crate) text: String,
    #[schemars(
        description = "Its answer: each step and the result, enough to mark every item against."
    )]
    pub(crate) key: String,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Correction {
    #[schemars(description = "The answer id a turn result gave.")]
    pub(crate) answer: String,
    #[schemars(description = "The item whose mark was wrong.")]
    pub(crate) item: String,
    pub(crate) mark: Mark,
    #[serde(default)]
    #[schemars(description = "For a mark other than right: one line on what broke.")]
    pub(crate) note: Option<String>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct AnswerRecord {
    #[serde(rename = "ref", default)]
    #[schemars(
        description = "The question this entry answers: the course map's item id for it, such as task.mocka.q3 for a paper's question on the map, or its number on the paper, such as q3. Needed on each entry when there are several, each different. Leave it out for an answer to the open task."
    )]
    pub(crate) reference: Option<String>,
    #[schemars(
        description = "Each item the answer had to use, with its mark: right, partly, wrong, or blank when that part was not attempted. Use the map's item ids, or your own short ids while there is no map."
    )]
    pub(crate) items: Vec<ItemMark>,
    #[schemars(
        description = "The most help given on this question before the answer: none, hint, step (a step of this task worked for them) or solution. A worked example of another problem is not help on this one."
    )]
    pub(crate) help: Help,
    #[serde(default)]
    #[schemars(
        description = "The learner's own sure, unsure or guess for this question, given before they saw the mark, such as the S, U or G they wrote beside it on a paper. Leave it out when they gave none."
    )]
    pub(crate) confidence: Option<Sureness>,
    #[serde(default)]
    #[schemars(
        description = "closed, open or peeked: whether the source was open while they answered this question, only where you saw it or they said."
    )]
    pub(crate) source: Option<SourceState>,
    #[serde(default)]
    #[schemars(
        description = "practice, or test for marks from a real test the learner sat, entered in a debrief."
    )]
    pub(crate) kind: AnswerKind,
    #[serde(default)]
    #[schemars(description = "For kind test: the test's name.")]
    pub(crate) test: Option<String>,
    #[serde(default)]
    #[schemars(
        description = "How this question was posed, when no task is open or it differs from the open task's: step_supplied (it gave a step it tests), as_source (as the material poses it) or new_setting (the source's form with one thing changed)."
    )]
    pub(crate) posed: Option<Posed>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ItemMark {
    #[schemars(
        description = "A course map item id. With no course map yet, a short id of your own for the idea, such as variance-definition, the same every time."
    )]
    pub(crate) item: String,
    pub(crate) mark: Mark,
    #[serde(default)]
    #[schemars(
        description = "For a part marked partly, wrong or blank, or done with help: one line on what broke, in your words. It is written once and never changed."
    )]
    pub(crate) note: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ReplyRecord {
    #[serde(default)]
    #[schemars(description = "Items the reply explains.")]
    pub(crate) explained: Vec<String>,
    #[serde(default)]
    #[schemars(description = "Items the reply hints at without explaining.")]
    pub(crate) hinted: Vec<String>,
    #[serde(default)]
    #[schemars(description = "Items the reply shows worked in full, in this problem or another.")]
    pub(crate) worked: Vec<String>,
    #[serde(default)]
    #[schemars(
        description = "Items the reply has the learner read worked out, such as the worked solutions a block opens with."
    )]
    pub(crate) read: Vec<String>,
    #[serde(default)]
    #[schemars(description = "The task the reply sets, if it sets one.")]
    pub(crate) task: Option<TaskRecord>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TaskRecord {
    #[serde(rename = "ref")]
    #[schemars(
        description = "The task's name: a map item id for a listed exercise or past question, or a drill's ref such as d3."
    )]
    pub(crate) reference: String,
    #[schemars(
        description = "The items the task asks the learner to use, named as in an answer's items."
    )]
    pub(crate) items: Vec<String>,
    #[schemars(
        description = "step_supplied (the task gives a step it tests), as_source (as the material poses it) or new_setting (the source's form with one thing changed)."
    )]
    pub(crate) posed: Posed,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Leave {
    #[schemars(
        description = "A course map item id. With no course map yet, a short id of your own for the idea, such as variance-definition, the same every time."
    )]
    pub(crate) item: String,
    pub(crate) choice: Choice,
    #[serde(default)]
    #[schemars(
        description = "For cut: what the learner keeps of it, in their words, such as \"the rule only, not the reason\"."
    )]
    pub(crate) holds: Option<String>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SecondMark {
    #[schemars(description = "The answer id the turn result named.")]
    pub(crate) answer: String,
    #[serde(default)]
    #[schemars(
        description = "Your mark for each item of that answer. Leave it out to be shown the task and the answer."
    )]
    pub(crate) items: Vec<SecondItem>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SecondItem {
    pub(crate) item: String,
    pub(crate) mark: Mark,
}

pub(crate) fn thread_key(host: &HostContext) -> String {
    format!("{}:{}", host.host_kind, host.host_thread_id)
}

fn new_id(prefix: &str) -> Result<String, String> {
    crate::learner::store::new_id(prefix).map_err(|e| e.to_string())
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Said {
    pub(crate) confidence: Option<Sureness>,
    pub(crate) peeked: bool,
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
        } else if line.eq_ignore_ascii_case("Source: peeked") {
            said.peeked = true;
        }
    }
    said
}

fn as_said(answer: &AnswerRecord, said: Said, single: bool) -> AnswerRecord {
    if answer.kind == AnswerKind::Test {
        return answer.clone();
    }
    AnswerRecord {
        confidence: if single {
            said.confidence.or(answer.confidence)
        } else {
            answer.confidence.or(said.confidence)
        },
        source: if said.peeked {
            Some(SourceState::Peeked)
        } else {
            answer.source
        },
        ..answer.clone()
    }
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
    match shown {
        Some(at) if day(at) >= day(now_ms) => Outcome {
            outcome: "practised",
            why: format!(
                "shown or asked earlier today, at {}",
                chrono::DateTime::from_timestamp_millis(at)
                    .map(|t| t.with_timezone(&chrono::Local).format("%H:%M").to_string())
                    .unwrap_or_default()
            ),
        },
        Some(at) => Outcome {
            outcome: "awaiting_second",
            why: format!("from a blank page, last shown or asked {}", day(at)),
        },
        None => Outcome {
            outcome: "awaiting_second",
            why: "from a blank page, never shown or asked before".into(),
        },
    }
}

struct OpenTask {
    task_no: i64,
    reference: String,
    posed: Posed,
}

fn posed_from(text: &str) -> Posed {
    match text {
        "step_supplied" => Posed::StepSupplied,
        "new_setting" => Posed::NewSetting,
        _ => Posed::AsSource,
    }
}

fn open_task(tx: &Connection, turn_no: i64) -> Result<Option<OpenTask>, String> {
    tx.query_row(
        "SELECT task_no, ref, posed FROM tasks WHERE turn_no < ?1 AND (closed_turn IS NULL OR closed_turn = ?1)
          ORDER BY task_no DESC LIMIT 1",
        [turn_no],
        |r| {
            Ok(OpenTask {
                task_no: r.get(0)?,
                reference: r.get(1)?,
                posed: posed_from(&r.get::<_, String>(2)?),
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
    let result = learner
        .update_with_native_capture(
            host,
            json!({"schema": crate::learner::SCHEMA, "action": "update", "request_id": format!("said-{turn_id}"),
                   "reported_events": [{"external_event_key": format!("turn:{turn_id}"), "speaker": "learner",
                                        "kind": "message", "text": text}]}),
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
}

const ANSWERS_AT_MOST: usize = 40;

fn question_of(answer: &AnswerRecord) -> Option<&str> {
    answer
        .reference
        .as_deref()
        .map(str::trim)
        .filter(|r| !r.is_empty())
}

pub(super) const NAME_ITEMS: &str = "turn: an answer names each item it used, with its mark: a course map item id, or with no course map yet a short id of your own for the idea, such as variance-definition. Send this turn again with them: an answer sent as talk is not recorded.";

pub(super) fn check_items(request: &TurnRequest, valid: &Validation<'_>) -> Result<(), String> {
    let Some(known) = valid.items.filter(|items| !items.is_empty()) else {
        return Ok(());
    };
    let mut named = Vec::new();
    for answer in &request.answers {
        named.extend(answer.items.iter().map(|i| i.item.as_str()));
    }
    if let Some(reply) = &request.reply {
        for list in [&reply.explained, &reply.hinted, &reply.worked, &reply.read] {
            named.extend(list.iter().map(String::as_str));
        }
        if let Some(task) = &reply.task {
            named.extend(task.items.iter().map(String::as_str));
        }
    }
    named.extend(request.leave.iter().map(|l| l.item.as_str()));
    let unknown = named
        .into_iter()
        .filter(|id| !known.contains_key(*id))
        .collect::<BTreeSet<_>>();
    if unknown.is_empty() {
        return Ok(());
    }
    Err(format!(
        "turn: not on the course map: {}. Use the map's item ids (course_map read), or add the item with course_map write first.",
        unknown.into_iter().collect::<Vec<_>>().join(", ")
    ))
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
    if !request.opening.is_empty() && !request.end_sitting {
        return Err(
            "turn: opening tasks are written with end_sitting, when the learner ends the sitting"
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
    Ok(())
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

pub(crate) type Marked = (String, Mark, Outcome);

pub(crate) struct Corrected {
    pub(crate) answer: String,
    pub(crate) item: String,
    pub(crate) mark: Mark,
    pub(crate) outcome: Outcome,
}

pub(crate) struct Answered {
    pub(crate) id: String,
    pub(crate) question: Option<String>,
    pub(crate) help: Help,
    pub(crate) confidence: Option<Sureness>,
    pub(crate) marks: Vec<Marked>,
}

pub(crate) struct Committed {
    pub(crate) corrected: Vec<Corrected>,
    pub(crate) turn_no: i64,
    pub(crate) turn_id: String,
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
        id: &'a str,
        target: Option<String>,
        learner_event: Option<&'a str>,
        reported: bool,
    },
    Unsent(Unsent),
}

pub(crate) struct Unsent {
    learner_event: Option<String>,
    turn_no: i64,
    turn_id: String,
    target: Option<String>,
    at_ms: i64,
    day: String,
}

const UNSENT: &str = "SELECT turn_no, turn_id, target, at_ms, day, learner_event FROM turns
  WHERE turn_no = (SELECT max(turn_no) FROM turns WHERE thread = ?1)
    AND reply_event IS NULL AND learner_reported = 0";

fn unsent_turn(conn: &Connection, thread: &str) -> Result<Option<Unsent>, String> {
    conn.query_row(UNSENT, [thread], |r| {
        Ok(Unsent {
            turn_no: r.get(0)?,
            turn_id: r.get(1)?,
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
    request: &TurnRequest,
    row: Row<'_>,
    said: Said,
    now_ms: i64,
) -> Result<Committed, String> {
    let tx = Transaction::new(conn, TransactionBehavior::Immediate).map_err(fail)?;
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
    let open = open_task(&tx, turn_no)?;
    let task_no = open.as_ref().map(|t| t.task_no);
    let single = request.answers.len() == 1;
    for sent in &request.answers {
        let answer = &as_said(sent, said, single);
        let question = question_of(answer).map(str::to_owned).or_else(|| {
            open.as_ref()
                .filter(|_| single)
                .map(|t| t.reference.clone())
        });
        let posed = match (&open, answer.posed) {
            (_, Some(posed)) => posed,
            (Some(task), None) => task.posed,
            (None, None) if answer.kind == AnswerKind::Test => Posed::AsSource,
            (None, None) => {
                return Err(match question_of(answer) {
                    Some(q) => format!("turn: no task is open, so say how {q} was posed: posed step_supplied, as_source or new_setting"),
                    None => "turn: no task is open, so say how this one was posed: posed step_supplied, as_source or new_setting".into(),
                });
            }
        };
        let answer_id = new_id("a")?;
        tx.execute(
            "INSERT INTO answers(answer_id, turn_no, task_no, kind, test, posed, help, confidence, source, at_ms, day, ref)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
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
                at_ms,
                day,
                question
            ],
        )
        .map_err(fail)?;
        let answer_no = tx.last_insert_rowid();
        let mut marks = Vec::new();
        for item in &answer.items {
            let shown = last_shown(&tx, &item.item, turn_no, task_no)?;
            let outcome = decide(item.mark, answer, posed, shown, at_ms);
            tx.execute(
                "INSERT INTO answer_items(answer_no, item, mark, outcome, why) VALUES(?1, ?2, ?3, ?4, ?5)",
                params![answer_no, item.item, wire(&item.mark), outcome.outcome, outcome.why],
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
            marks.push((item.item.clone(), item.mark, outcome));
        }
        answered.push(Answered {
            id: answer_id,
            question,
            help: answer.help,
            confidence: answer.confidence,
            marks,
        });
    }
    if let Some(task) = task_no.filter(|_| !answered.is_empty()) {
        tx.execute(
            "UPDATE tasks SET closed_turn = ?2 WHERE task_no = ?1 AND closed_turn IS NULL",
            params![task, turn_no],
        )
        .map_err(fail)?;
    }
    if let Some(reply) = &request.reply {
        write_reply(&tx, thread, turn_no, reply)?;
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
        tx.execute(
            "INSERT INTO choices(turn_no, item, target, choice, holds, at_ms) VALUES(?1, ?2, ?3, ?4, ?5, ?6)",
            params![turn_no, leave.item, target, wire(&leave.choice), holds, now_ms],
        )
        .map_err(fail)?;
        if leave.choice == Choice::Cut {
            cuts.push((leave.item.clone(), target.clone(), holds.map(str::to_owned)));
        }
    }
    let corrected = request
        .correct
        .iter()
        .map(|correction| apply_correction(&tx, correction, turn_no, now_ms))
        .collect::<Result<Vec<_>, _>>()?;
    if request.end_sitting {
        tx.execute(
            "INSERT INTO sitting_ends(turn_no, at_ms) VALUES(?1, ?2)",
            params![turn_no, now_ms],
        )
        .map_err(fail)?;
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
    }
    tx.commit().map_err(fail)?;
    Ok(Committed {
        corrected,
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

fn write_reply(
    tx: &Connection,
    thread: &str,
    turn_no: i64,
    reply: &ReplyRecord,
) -> Result<(), String> {
    for (how, items) in [
        ("explained", &reply.explained),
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
    if let Some(task) = &reply.task {
        tx.execute(
            "UPDATE tasks SET closed_turn = ?1 WHERE closed_turn IS NULL",
            params![turn_no],
        )
        .map_err(fail)?;
        tx.execute(
            "INSERT INTO tasks(turn_no, thread, ref, posed) VALUES(?1, ?2, ?3, ?4)",
            params![turn_no, thread, task.reference.trim(), wire(&task.posed)],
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
        && request.second_mark.is_none()
        && !request.end_sitting
        && !request.just_checks
        && request.opening.is_empty()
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
    (request.reply.is_some() || !request.answers.is_empty())
        && request.ticket.is_none()
        && request.answers_only.is_none()
        && request.leave.is_empty()
        && request.correct.is_empty()
        && request.second_mark.is_none()
        && !request.end_sitting
        && !request.just_checks
        && request.opening.is_empty()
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
    let awaiting: Option<String> = conn
        .query_row(
            "SELECT a.answer_id FROM answers a JOIN answer_items i ON i.answer_no = a.answer_no
              WHERE a.turn_no = ?1 AND i.outcome = 'awaiting_second' LIMIT 1",
            [turn_no],
            |r| r.get(0),
        )
        .optional()
        .map_err(fail)?;
    if let Some(answer) = awaiting {
        out["answer"] = json!(answer);
        out["second_marking"] = json!({"answer": answer, "note": facts::second_note()});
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
    if let Some(task) = facts::open_task(conn) {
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
}

fn apply_correction(
    tx: &Connection,
    correction: &Correction,
    turn_no: i64,
    now_ms: i64,
) -> Result<Corrected, String> {
    let item = correction.item.trim();
    let found = tx
        .query_row(
            "SELECT answer_no, turn_no, task_no, kind, test, coalesce(posed, 'as_source'), help, source, at_ms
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
    }) = found
    else {
        return Err(format!("turn: no answer {} to correct", correction.answer));
    };
    let corrected_turn: Option<Option<i64>> = tx
        .query_row(
            "SELECT corrected_turn FROM marks WHERE answer_no = ?1 AND item = ?2",
            params![answer_no, item],
            |r| r.get(0),
        )
        .optional()
        .map_err(fail)?;
    match corrected_turn {
        None => {
            return Err(format!(
                "turn: answer {} did not use {item}",
                correction.answer
            ));
        }
        Some(Some(_)) => {
            return Err(format!(
                "turn: {item} in answer {} was corrected once already",
                correction.answer
            ));
        }
        Some(None) => {}
    }
    let record = AnswerRecord {
        reference: None,
        items: Vec::new(),
        help: unwire(&help)?,
        confidence: None,
        source: source.as_deref().map(unwire).transpose()?,
        kind: unwire(&kind)?,
        test,
        posed: None,
    };
    let shown = last_shown(tx, item, answer_turn, task_no)?;
    let mut outcome = decide(correction.mark, &record, unwire(&posed)?, shown, at_ms);
    if outcome.outcome == "awaiting_second" {
        let second: Option<String> = tx
            .query_row(
                "SELECT mark FROM second_marks WHERE answer_no = ?1 AND item = ?2",
                params![answer_no, item],
                |r| r.get(0),
            )
            .optional()
            .map_err(fail)?;
        if let Some(second) = second {
            outcome = settled_outcome(&wire(&correction.mark), &second);
        }
    }
    let note = correction
        .note
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty() && matches!(outcome.outcome, "missed" | "helped"));
    tx.execute(
        "INSERT INTO corrections(answer_no, item, turn_no, mark, outcome, why, note, at_ms)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            answer_no,
            item,
            turn_no,
            wire(&correction.mark),
            outcome.outcome,
            outcome.why,
            note,
            now_ms
        ],
    )
    .map_err(fail)?;
    Ok(Corrected {
        answer: correction.answer.trim().to_owned(),
        item: item.to_owned(),
        mark: correction.mark,
        outcome,
    })
}

fn settled_outcome(mark: &str, second: &str) -> Outcome {
    if mark == second {
        Outcome {
            outcome: "pass",
            why: "from a blank page; a second marking agreed".to_owned(),
        }
    } else {
        Outcome {
            outcome: "disputed",
            why: format!("marked {mark}, a second marking found {second}: no pass"),
        }
    }
}

pub(crate) const AMENDED: &str =
    "Added to the turn for the learner's latest message, whose reply is not sent yet.";

pub(crate) const NO_REPLY: &str = "This turn records no reply yet. If your reply explains, hints at or works an item, or sets a task other than the open one, send turn again with reply, and with answers for marks not sent yet, before you write it.";

pub(crate) const PACKET_NOTE: &str = "Mark each item from the task and the answer alone, checking every step and every figure yourself. Then send second_mark once for each entry in answers: its answer id and your marks for its items.";

fn packet(workspace: &Workspace, conn: &Connection, answer: &str) -> Result<Value, String> {
    let (turn_no, event): (i64, Option<String>) = conn
        .query_row(
            "SELECT a.turn_no, t.learner_event FROM answers a JOIN turns t ON t.turn_no = a.turn_no
              WHERE a.answer_id = ?1",
            [answer],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(fail)?
        .ok_or_else(|| format!("turn: no answer {answer}"))?;
    let mut statement = conn
        .prepare(
            "SELECT a.answer_id, a.ref, i.item FROM marks i JOIN answers a ON a.answer_no = i.answer_no
              WHERE a.turn_no = ?1 AND i.outcome = 'awaiting_second' ORDER BY a.answer_no, i.item",
        )
        .map_err(fail)?;
    let waiting = statement
        .query_map([turn_no], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, Option<String>>(1)?,
                r.get::<_, String>(2)?,
            ))
        })
        .map_err(fail)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(fail)?;
    if waiting.is_empty() {
        return Ok(
            json!({"answer": answer, "note": "Nothing in this answer or the message it came in waits for a second marking. Stop."}),
        );
    }
    let event =
        event.ok_or_else(|| format!("turn: answer {answer} has no learner message kept"))?;
    let (task, said) = super::search::answer_packet(workspace, &event)?;
    let view = crate::course_map::record_view(workspace);
    let title = |id: &str| view.as_ref().and_then(|v| v.items.get(id)).cloned();
    let mut answers: Vec<Value> = Vec::new();
    for (id, question, item) in waiting {
        let item = match title(&item) {
            Some(title) => json!({"item": item, "title": title}),
            None => json!({"item": item}),
        };
        if let Some(entry) = answers.last_mut().filter(|e| e["answer"] == id) {
            if let Some(items) = entry["items"].as_array_mut() {
                items.push(item);
            }
            continue;
        }
        let mut entry = json!({"answer": id, "items": [item]});
        if let Some(question) = question {
            entry["question"] = json!(match title(&question) {
                Some(title) => format!("{question} ({title})"),
                None => question,
            });
        }
        answers.push(entry);
    }
    Ok(
        json!({"answer": answer, "task": task, "learner": said, "answers": answers, "note": PACKET_NOTE}),
    )
}

pub(crate) fn settle(
    conn: &mut Connection,
    second: &SecondMark,
    now_ms: i64,
) -> Result<Value, String> {
    let tx = Transaction::new(conn, TransactionBehavior::Immediate).map_err(fail)?;
    let answer_no: i64 = tx
        .query_row(
            "SELECT answer_no FROM answers WHERE answer_id = ?1",
            [&second.answer],
            |r| r.get(0),
        )
        .optional()
        .map_err(fail)?
        .ok_or_else(|| format!("turn: no answer {}", second.answer))?;
    let mut settled = Vec::new();
    for item in &second.items {
        let first: Option<(String, String, Option<i64>)> = tx
            .query_row(
                "SELECT mark, outcome, corrected_turn FROM marks WHERE answer_no = ?1 AND item = ?2",
                params![answer_no, item.item],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(fail)?;
        let Some((mark, outcome, corrected)) = first else {
            return Err(format!(
                "turn: answer {} did not use {}",
                second.answer, item.item
            ));
        };
        if outcome != "awaiting_second" {
            settled.push(json!({"item": item.item, "already": outcome}));
            continue;
        }
        tx.execute(
            "INSERT INTO second_marks(answer_no, item, mark, at_ms) VALUES(?1, ?2, ?3, ?4)",
            params![answer_no, item.item, wire(&item.mark), now_ms],
        )
        .map_err(fail)?;
        let Outcome { outcome: next, why } = settled_outcome(&mark, &wire(&item.mark));
        let table = if corrected.is_some() {
            "corrections"
        } else {
            "answer_items"
        };
        tx.execute(
            &format!(
                "UPDATE {table} SET outcome = ?3, why = ?4 WHERE answer_no = ?1 AND item = ?2"
            ),
            params![answer_no, item.item, next, why],
        )
        .map_err(fail)?;
        settled.push(json!({"item": item.item, "outcome": next}));
    }
    tx.commit().map_err(fail)?;
    Ok(json!({"answer": second.answer, "settled": settled}))
}

pub(crate) fn bridge(
    learner: &LearnerStore,
    host: &HostContext,
    committed: &Committed,
    captured: &Captured,
    question: Option<&str>,
) -> Result<(), String> {
    let Some(event) = captured.event.as_deref() else {
        return Ok(());
    };
    let mut dispositions = captured
        .others
        .iter()
        .map(|e| json!({"event_id": e, "outcome": "no_change"}))
        .collect::<Vec<_>>();
    let attempts = |cold_allowed: bool| -> Vec<Value> {
        committed
            .answers
            .iter()
            .flat_map(|answer| answer.marks.iter().map(move |marked| (answer, marked)))
            .filter(|(_, (_, _, outcome))| outcome.outcome != "test")
            .map(|(answer, (item, mark, outcome))| {
                let mut attempt = json!({
                    "label": item,
                    "question": answer.question.as_deref().or(question).unwrap_or("the task set"),
                    "first_try": match mark { Mark::Blank => "wrong".to_owned(), other => wire(other) },
                    "help": wire(&answer.help),
                    "cold": cold_allowed && matches!(outcome.outcome, "awaiting_second" | "pass"),
                });
                if let Some(confidence) = answer.confidence {
                    attempt["confidence"] = json!(wire(&confidence));
                }
                attempt
            })
            .collect()
    };
    let send = |cold_allowed: bool, dispositions: &mut Vec<Value>| {
        let attempts = attempts(cold_allowed);
        let mut payload = json!({"schema": crate::learner::SCHEMA, "action": "update",
                                 "request_id": format!("turn-{}{}", committed.turn_id, if cold_allowed { "" } else { "-warm" })});
        if attempts.is_empty() {
            dispositions.push(json!({"event_id": event, "outcome": "no_change"}));
        } else {
            payload["observations"] = json!([{
                "client_ref": "answer", "kind": "learner_work",
                "description": format!("Answer to {}", question.unwrap_or("the task set")),
                "events": [{"event_id": event, "role": "learner_response"}],
                "attempts": attempts,
            }]);
            dispositions.push(json!({"event_id": event, "outcome": "processed"}));
        }
        payload["event_dispositions"] = json!(dispositions);
        learner
            .update_with_native_capture(host, payload, None)
            .map(|_| ())
            .map_err(|e| e.to_string())
    };
    let mut first = dispositions.clone();
    match send(true, &mut first) {
        Ok(()) => Ok(()),
        Err(_) => send(false, &mut dispositions),
    }
}

fn said_of(workspace: &Workspace, event: Option<&str>, reported: Option<&str>) -> Said {
    event
        .and_then(|event| super::search::event_text(workspace, event))
        .or_else(|| reported.map(str::to_owned))
        .map(|text| said_in(&text))
        .unwrap_or_default()
}

pub(crate) fn commit(
    workspace: &Workspace,
    host: &HostContext,
    request: TurnRequest,
    now_ms: i64,
) -> Result<Value, String> {
    check_shape(&request)?;
    if plan_only(&request) {
        return Ok(json!({"planning": planning(&request)}));
    }
    let thread = thread_key(host);
    let mut conn = super::store::open(workspace)?;
    if let Some(second) = &request.second_mark {
        let alone = request.answers.is_empty()
            && request.reply.is_none()
            && request.leave.is_empty()
            && request.correct.is_empty()
            && !request.end_sitting
            && !request.just_checks
            && request.answers_only.is_none()
            && request.learner_text.is_none()
            && request.ticket.is_none();
        if !alone {
            return Err("turn: a second marking is sent alone, by the marker agent".into());
        }
        if second.items.is_empty() {
            return packet(workspace, &conn, second.answer.trim());
        }
        return settle(&mut conn, second, now_ms);
    }
    let view = crate::course_map::record_view(workspace);
    let targets = view
        .as_ref()
        .map(|v| v.targets.iter().map(|t| t.slug.clone()).collect::<Vec<_>>())
        .unwrap_or_default();
    let valid = Validation {
        items: view.as_ref().map(|v| &v.items),
        targets: &targets,
    };
    check_items(&request, &valid)?;
    let target = choose_target(&conn, &thread, &request, &valid)?;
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
    let mut committed = match unsent {
        Some(unsent) => {
            let said = said_of(workspace, unsent.learner_event.as_deref(), None);
            write(
                &mut conn,
                &thread,
                &request,
                Row::Unsent(unsent),
                said,
                now_ms,
            )?
        }
        None => {
            let turn_id = new_id("t")?;
            let captured = capture(workspace, &learner, host, &used, &request, &turn_id)?;
            let question = if request.answers.is_empty() {
                None
            } else {
                conn.query_row(
                    "SELECT ref FROM tasks WHERE closed_turn IS NULL ORDER BY task_no DESC LIMIT 1",
                    [],
                    |r| r.get::<_, String>(0),
                )
                .optional()
                .ok()
                .flatten()
            };
            let row = Row::New {
                id: &turn_id,
                target,
                learner_event: captured.event.as_deref(),
                reported: captured.reported,
            };
            let said = said_of(
                workspace,
                captured.event.as_deref(),
                request.learner_text.as_deref(),
            );
            let mut committed = write(&mut conn, &thread, &request, row, said, now_ms)?;
            if let Err(error) = bridge(&learner, host, &committed, &captured, question.as_deref()) {
                committed.warnings.push(format!(
                    "the lesson's older record did not take this turn: {error}"
                ));
            }
            committed
        }
    };
    for (item, target, holds) in &committed.cuts {
        let Some(target) = target else {
            committed.warnings.push(format!(
                "{item} was not cut from a plan: this lesson names no target"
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
    let mut closing = None;
    if request.end_sitting {
        match crate::closing::end_sitting(workspace, Some(host.host_thread_id.as_str()), now_ms) {
            Ok((_, shown)) => closing = Some(shown.is_some()),
            Err(error) => committed.warnings.push(format!(
                "the sitting's summary for the learner was not made: {error}"
            )),
        }
    }
    let mut out = facts::result(&conn, view.as_ref(), &thread, &committed, &request, now_ms);
    if let Some(lines) = out.get_mut("state").and_then(Value::as_array_mut)
        && committed.answers.is_empty()
        && let Some(words) = super::open_task_words(workspace, &conn)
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
