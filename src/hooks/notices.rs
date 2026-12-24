use crate::adapter::host::{self, Carried, HostIdentity};
use crate::adapter::native_capture::{self, learner_message};
use crate::message::HostContext;
use crate::workspace::Workspace;

const CLAUDE_CODE_TAKES: usize = 10_000;
const STANDING_ROOM: usize = 9_500;
const START_ROOM: usize = 4096;
const PROMPT_ROOM: usize = 1024;

const TURN_GUIDANCE: &str = "Magnesium. A lesson is active: call turn once for this learner message, before you reply, and read what it returns.";
const TURN_GUIDANCE_AT_START: &str = "Magnesium. A lesson is active: call turn once for each learner message, before you reply, and read what it returns.";
const LESSON_RELOAD: &str = " If the lesson's guidance, which the first turn result of this conversation returned, is no longer in the conversation, as after a compaction, load it with context(action:\"instructions\", host:\"claude\", stage:\"lesson\") before you reply.";
const NO_LESSON_AT_START: &str = "Magnesium. Magnesium is on in this session and no lesson is open here, so nothing typed is kept yet: when the learner wants to study, your first turn call opens the lesson. For practice papers for an exam, the learner types /magnesium:papers.";
const NEW_LEARNER: &str = " No lesson is recorded in this study folder, and no study folder on this machine has greeted the learner yet, so they are probably new to Magnesium: when it fits, tell them \"New here? Type /magnesium:help.\"";
const JUST_CHECKS_BY_TURN: &str = " The learner asks for just the checks that are due: send just_checks with this turn and pose only what its checks list.";
const STANDING: &str = "\n\nWhere this lesson stands, from the record:";
const REST_OF_STANDING: &str = "\n(The rest comes with your first turn.)";
const NO_TICKET: &str = "Magnesium. No lesson is open here, so this message was not kept. If it is about studying, call turn before you reply, with learner_text set to the learner's exact words: that opens the lesson.";

fn facts_before_reply() -> bool {
    std::env::var("MAGNESIUM_FACTS_BEFORE_REPLY").is_ok_and(|value| value == "1")
}

fn ticket_notice(ticket: &str) -> String {
    format!(
        "Magnesium. No lesson is open here, so this message was not kept. If it is about studying, call turn before you reply, with ticket \"{ticket}\" and learner_text set to the learner's exact words: that opens the lesson and keeps the message as they sent it."
    )
}

pub(super) fn session_start(
    workspace: &Workspace,
    conversation: &HostIdentity,
) -> Result<String, String> {
    let host = conversation.context();
    let now_ms = crate::study_day::now_ms();
    let open = crate::record::lesson_open(workspace, &host)?;
    if open && host::still_to_be(workspace, conversation, Carried::Handed)? {
        let standing = if facts_before_reply() {
            String::new()
        } else {
            where_the_lesson_stands(workspace, conversation, &host, now_ms)
        };
        return Ok(format!("{TURN_GUIDANCE_AT_START}{standing}"));
    }
    let mut notice = match (open, crate::mcp::catalog::guided_by_the_window()) {
        (true, true) => TURN_GUIDANCE_AT_START.to_owned(),
        (true, false) => format!("{TURN_GUIDANCE_AT_START}{LESSON_RELOAD}"),
        (false, _) => NO_LESSON_AT_START.to_owned(),
    };
    if first_greeting_on_this_machine() && !crate::record::any_lesson(workspace)? {
        notice.push_str(NEW_LEARNER);
    }
    if let Some(state) = crate::record::state_text(workspace, &host, now_ms) {
        let limit = if open { STANDING_ROOM } else { START_ROOM };
        let (kept, _) = lines_within(state.lines(), limit.saturating_sub(notice.len() + 2));
        if !kept.is_empty() {
            notice.push('\n');
            notice.push_str(&kept);
        }
    }
    Ok(notice)
}

fn where_the_lesson_stands(
    workspace: &Workspace,
    conversation: &HostIdentity,
    host: &HostContext,
    now_ms: i64,
) -> String {
    let Some(standing) = crate::record::standing(workspace, host, now_ms) else {
        return String::new();
    };
    let (kept, whole) = lines_within(standing.lines.iter().map(String::as_str), STANDING_ROOM);
    if !whole {
        return format!("{STANDING}{kept}{REST_OF_STANDING}");
    }
    let _ = host::mark_told(workspace, conversation, standing.target.as_deref(), now_ms);
    format!("{STANDING}{kept}")
}

fn lines_within<'a>(lines: impl Iterator<Item = &'a str>, room: usize) -> (String, bool) {
    let mut kept = String::new();
    let mut used = 0;
    for line in lines {
        used += line.encode_utf16().count() + 1;
        if used > room {
            return (kept, false);
        }
        kept.push('\n');
        kept.push_str(line);
    }
    (kept, true)
}

fn first_greeting_on_this_machine() -> bool {
    let Ok(paths) = crate::workspace::GlobalPaths::resolve() else {
        return true;
    };
    let greeted = paths.root().join("greeted");
    if greeted.exists() {
        return false;
    }
    if paths.root().exists() {
        let _ = crate::workspace::write_private_atomic(&greeted, b"");
    }
    true
}

pub(super) fn prompt(
    workspace: &Workspace,
    conversation: &HostIdentity,
    turn: &str,
    text: &str,
) -> Result<String, String> {
    let host = conversation.context();
    let now_ms = crate::study_day::now_ms();
    let checks_only = crate::just_checks::asked_in_words(text);
    let mut notice = prompt_notice(workspace, &host, turn, text, checks_only, now_ms)?;
    let goes_on = host::still_to_be(workspace, conversation, Carried::Handed)?;
    let room = CLAUDE_CODE_TAKES.saturating_sub(notice.encode_utf16().count() + 2);
    let carried = goes_on
        .then(|| crate::record::carried(workspace, &host, now_ms, room))
        .flatten();
    let facts = if facts_before_reply() {
        crate::record::opening_facts(workspace, &host, now_ms, checks_only, carried)
    } else {
        carried.map(|carried| format!("\n{carried}"))
    };
    if goes_on {
        let _ = host::mark_carried(workspace, conversation, Carried::Handed);
    }
    if let Some(facts) = facts {
        notice.push('\n');
        notice.push_str(&facts);
    }
    Ok(notice)
}

fn prompt_notice(
    workspace: &Workspace,
    context: &HostContext,
    turn: &str,
    text: &str,
    checks_only: bool,
    now_ms: i64,
) -> Result<String, String> {
    let message = learner_message(context, native_capture::event_key(turn), text);
    let map = crate::sittings::learner_wrote(workspace, now_ms)
        .unwrap_or(false)
        .then(|| crate::course_map::notice_clause(workspace))
        .flatten();
    if !crate::record::lesson_open(workspace, context)? {
        let mut notice = match native_capture::issue(workspace, context, &message, now_ms) {
            Ok(ticket) => ticket_notice(&ticket),
            Err(_) => NO_TICKET.to_owned(),
        };
        if let Some(map) = map.filter(|map| notice.len() + map.len() <= PROMPT_ROOM) {
            notice.push_str(&map);
        }
        return Ok(notice);
    }
    host::unmark(workspace, &context.host_thread_id, host::TICKET)?;
    crate::record::keep_prompt(workspace, context, &message, now_ms)?;
    let mut clauses = Vec::new();
    if checks_only {
        clauses.push(("just the checks", JUST_CHECKS_BY_TURN.to_owned()));
    }
    clauses.extend(crate::record::turn_facts(
        workspace,
        context,
        now_ms,
        checks_only,
    ));
    clauses.extend(map.map(|clause| ("the course map's counts", clause)));
    Ok(turn_notice(&clauses))
}

fn turn_notice(clauses: &[(&'static str, String)]) -> String {
    let mut used = TURN_GUIDANCE.len();
    let mut kept: Vec<bool> = clauses
        .iter()
        .map(|(_, clause)| {
            let fits = used + clause.len() <= PROMPT_ROOM;
            used += if fits { clause.len() } else { 0 };
            fits
        })
        .collect();
    let left_out = |kept: &[bool]| {
        let names: Vec<&str> = std::iter::zip(clauses, kept)
            .filter(|(_, kept)| !**kept)
            .map(|((name, _), _)| *name)
            .collect();
        match names.is_empty() {
            true => String::new(),
            false => format!(" Left out for room: {}.", names.join(", ")),
        }
    };
    while used + left_out(&kept).len() > PROMPT_ROOM
        && let Some(last) = kept.iter().rposition(|kept| *kept)
    {
        kept[last] = false;
        used -= clauses[last].1.len();
    }
    let told: String = std::iter::zip(clauses, &kept)
        .filter(|(_, kept)| **kept)
        .map(|((_, clause), _)| clause.as_str())
        .collect();
    format!("{TURN_GUIDANCE}{told}{}", left_out(&kept))
}
