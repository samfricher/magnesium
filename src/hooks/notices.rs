use crate::adapter::host::{self, HANDED, HostIdentity};
use crate::adapter::native_capture::{self, learner_message};
use crate::mcp::catalog::{guided_by_the_window, window_surface};
use crate::message::HostContext;
use crate::workspace::Workspace;

const CLAUDE_CODE_TAKES: usize = 10_000;
const STANDING_ROOM: usize = 9_500;
const START_ROOM: usize = 4096;

const TURN_GUIDANCE: &str = "Magnesium. A lesson is active: call turn once for this learner message, before you reply, and read what it returns.";
const TURN_IN_WINDOW: &str = "Magnesium. A lesson is active: record this learner message and answer it with turn, your whole reply in say.";
const FACTS_ROOM: usize = 1024 - TURN_GUIDANCE.len();
const TURN_GUIDANCE_AT_START: &str = "Magnesium. A lesson is active: call turn once for each learner message, before you reply, and read what it returns.";
const TURN_IN_WINDOW_AT_START: &str = "Magnesium. A lesson is active: record each learner message and answer it with turn, your whole reply in say.";
const LESSON_RELOAD: &str = " If the lesson's guidance, which the first turn result of this conversation returned, is no longer in the conversation, as after a compaction, load it with context(stage:\"lesson\") before you reply.";
const NO_LESSON_AT_START: &str = "Magnesium. Magnesium is on in this session and no lesson is open here, so nothing typed is kept yet: when the learner wants to study, your first turn call opens the lesson. For practice papers for an exam, the learner types /magnesium:papers.";
const STANDING: &str = "\n\nWhere this lesson stands, from the record:";
const REST_OF_STANDING: &str = "\n(The rest comes with your first turn.)";
const NO_TICKET: &str = "Magnesium. No lesson is open here, so this message was not kept. If it is about studying, call turn before you reply, with learner_text set to the learner's exact words: that opens the lesson.";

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
    let guidance = match window_surface() {
        true => TURN_IN_WINDOW_AT_START,
        false => TURN_GUIDANCE_AT_START,
    };
    if open && host::still_to_be(workspace, conversation, HANDED)? {
        let standing = where_the_lesson_stands(workspace, conversation, &host, now_ms);
        return Ok(format!("{guidance}{standing}"));
    }
    let mut notice = match (open, guided_by_the_window()) {
        (true, true) => guidance.to_owned(),
        (true, false) => format!("{guidance}{LESSON_RELOAD}"),
        (false, _) => NO_LESSON_AT_START.to_owned(),
    };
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

pub(super) fn prompt(
    workspace: &Workspace,
    conversation: &HostIdentity,
    turn: &str,
    text: &str,
) -> Result<String, String> {
    let host = conversation.context();
    let now_ms = crate::study_day::now_ms();
    let mut notice = prompt_notice(workspace, &host, turn, text, now_ms)?;
    let goes_on = host::still_to_be(workspace, conversation, HANDED)?;
    let room = CLAUDE_CODE_TAKES.saturating_sub(notice.encode_utf16().count() + 2);
    let carried = goes_on
        .then(|| crate::record::carried(workspace, &host, now_ms, room))
        .flatten();
    if goes_on {
        let _ = host::mark_carried(workspace, conversation, HANDED);
    }
    if let Some(carried) = carried {
        notice.push_str("\n\n");
        notice.push_str(&carried);
    }
    Ok(notice)
}

fn prompt_notice(
    workspace: &Workspace,
    context: &HostContext,
    turn: &str,
    text: &str,
    now_ms: i64,
) -> Result<String, String> {
    let message = learner_message(native_capture::event_key(turn), text);
    let map = crate::sittings::learner_wrote(workspace, now_ms)
        .unwrap_or(false)
        .then(|| crate::course_map::notice_clause(workspace))
        .flatten();
    if !crate::record::lesson_open(workspace, context)? {
        let mut notice = match native_capture::issue(workspace, context, &message) {
            Ok(ticket) => ticket_notice(&ticket),
            Err(_) => NO_TICKET.to_owned(),
        };
        notice.extend(map);
        return Ok(notice);
    }
    host::unmark(workspace, &context.host_thread_id, host::TICKET)?;
    crate::record::keep_prompt(workspace, context, &message, now_ms)?;
    let room = FACTS_ROOM.saturating_sub(map.as_ref().map_or(0, String::len));
    let mut notice = match window_surface() {
        true => TURN_IN_WINDOW,
        false => TURN_GUIDANCE,
    }
    .to_owned();
    notice.extend(crate::record::turn_facts(workspace, context, now_ms, room));
    notice.extend(map);
    Ok(notice)
}
