use crate::adapter::host::{self, HANDED, HostIdentity};
use crate::adapter::native_capture::{self, learner_message};
use crate::message::HostContext;
use crate::workspace::Workspace;

const CLAUDE_CODE_TAKES: usize = 10_000;
const STANDING_ROOM: usize = 9_500;
const START_ROOM: usize = 4096;

const TURN_GUIDANCE: &str = "Magnesium. A lesson is active: call turn once for this learner message, before you reply, and read what it returns.";
const FACTS_ROOM: usize = 1024 - TURN_GUIDANCE.len();
const TURN_GUIDANCE_AT_START: &str = "Magnesium. A lesson is active: call turn once for each learner message, before you reply, and read what it returns.";
const LESSON_RELOAD: &str = " If the lesson's guidance, which the first turn result of this conversation returned, is no longer in the conversation, as after a compaction, load it with context(stage:\"lesson\") before you reply.";
const NOT_BEGUN_AT_START: &str = "Magnesium. This is a study folder, and no lesson has begun in this conversation. When the learner wants to study, call turn once for their message before you reply, and read what it returns: that begins the lesson. To plan for a test or build practice papers, use the magnesium:papers skill.";
const NOT_BEGUN: &str = "Magnesium. This is a study folder. If this message is about studying, call turn once for it before you reply, and read what it returns: that begins the lesson.";

fn lesson_on(workspace: &Workspace, host: &HostContext) -> Result<bool, String> {
    Ok(crate::mcp::catalog::window_surface() || crate::record::lesson_begun(workspace, host)?)
}

pub(super) fn session_start(
    workspace: &Workspace,
    conversation: &HostIdentity,
) -> Result<String, String> {
    let host = conversation.context();
    if host::still_to_be(workspace, conversation, HANDED)? {
        return Ok(TURN_GUIDANCE_AT_START.to_owned());
    }
    let on = lesson_on(workspace, &host)?;
    let mut notice = match (on, crate::mcp::catalog::guided_by_the_window()) {
        (true, true) => TURN_GUIDANCE_AT_START.to_owned(),
        (true, false) => format!("{TURN_GUIDANCE_AT_START}{LESSON_RELOAD}"),
        (false, _) => NOT_BEGUN_AT_START.to_owned(),
    };
    let now_ms = crate::study_day::now_ms();
    if let Some(state) = crate::record::state_text(workspace, &host, now_ms) {
        let limit = if on { STANDING_ROOM } else { START_ROOM };
        notice.push('\n');
        notice.push_str(&lines_within(
            &state,
            limit.saturating_sub(notice.len() + 2),
        ));
    }
    Ok(notice)
}

fn lines_within(text: &str, room: usize) -> String {
    let mut used = 0;
    let kept = text.lines().take_while(|line| {
        used += line.encode_utf16().count() + 1;
        used <= room
    });
    kept.collect::<Vec<_>>().join("\n")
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
    let on = lesson_on(workspace, context)?;
    crate::record::keep_prompt(workspace, context, &message, now_ms)?;
    if !on {
        return Ok(NOT_BEGUN.to_owned() + &map.unwrap_or_default());
    }
    let room = FACTS_ROOM.saturating_sub(map.as_ref().map_or(0, String::len));
    let mut notice = TURN_GUIDANCE.to_owned();
    notice.extend(crate::record::turn_facts(workspace, context, now_ms, room));
    notice.extend(map);
    Ok(notice)
}
