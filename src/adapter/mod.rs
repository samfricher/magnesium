use crate::message::{HostContext, MESSAGE, Metadata, NewMessage, Origin, Speaker};
use crate::workspace::Workspace;
use std::path::Path;
pub(crate) mod cli;
pub(crate) mod helpers;
pub(crate) mod host;
pub(crate) mod native_capture;
pub(crate) mod search;
pub(crate) mod sources;
pub(crate) mod types;
pub(crate) use host::{HostIdentity, HostKind, check_workspace_binding};
pub(crate) use search::handle_search;
pub(crate) use sources::{PdfCopyError, handle_sources, read_authorized_pdf, read_bounded_bytes};
pub(crate) use types::*;
pub(crate) const SUPPORTED_PROTOCOL_VERSION: u64 = 2;
pub(crate) const INSTRUCTIONS_FILENAME: &str = "INSTRUCTIONS.md";
pub(crate) const HARNESS_INSTRUCTIONS: &str = include_str!("../workspace/instructions.md");
const MAX_VERSION_BYTES: usize = 128;
pub(crate) const MAX_TURN_ID_BYTES: usize = 256;
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct InvocationIdentity {
    pub(crate) plugin_version: Option<String>,
    pub(crate) protocol_version: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct CompatibilityError {
    pub(crate) reason: &'static str,
    pub(crate) detail: String,
}

pub(crate) fn validate(identity: &InvocationIdentity) -> Result<(), CompatibilityError> {
    let plugin_version = identity.plugin_version.as_deref().ok_or_else(|| {
        error(
            "missing_plugin_version",
            "the Magnesium plugin did not provide its version",
        )
    })?;
    validate_version(plugin_version).map_err(|detail| CompatibilityError {
        reason: "invalid_plugin_version",
        detail,
    })?;
    if !compatible_version(plugin_version) {
        return Err(error(
            "plugin_version_mismatch",
            format!(
                "plugin version {plugin_version} is not compatible with runtime {}",
                env!("CARGO_PKG_VERSION")
            ),
        ));
    }

    let protocol = identity.protocol_version.as_deref().ok_or_else(|| {
        error(
            "missing_adapter_protocol_version",
            "the Magnesium plugin did not provide an adapter protocol version",
        )
    })?;
    if protocol != SUPPORTED_PROTOCOL_VERSION.to_string() {
        return Err(error(
            "adapter_protocol_mismatch",
            format!(
                "adapter protocol {protocol} is not supported; runtime supports {}",
                SUPPORTED_PROTOCOL_VERSION
            ),
        ));
    }
    Ok(())
}

fn compatible_version(version: &str) -> bool {
    version == env!("CARGO_PKG_VERSION")
}

fn validate_version(version: &str) -> Result<(), String> {
    if version.is_empty() || version.len() > MAX_VERSION_BYTES {
        return Err(format!(
            "plugin version is outside the {MAX_VERSION_BYTES}-byte bound"
        ));
    }
    let (without_build, build) = match version.split_once('+') {
        Some((base, build)) => (base, Some(build)),
        None => (version, None),
    };
    let (core, prerelease) = match without_build.split_once('-') {
        Some((core, prerelease)) => (core, Some(prerelease)),
        None => (without_build, None),
    };
    let components = core.split('.').collect::<Vec<_>>();
    if components.len() != 3 || components.iter().any(|part| !valid_numeric(part)) {
        return Err(format!(
            "plugin version {version} is not bounded semantic version text"
        ));
    }
    if let Some(prerelease) = prerelease
        && (prerelease.is_empty() || !prerelease.split('.').all(valid_identifier))
    {
        return Err(format!(
            "plugin version {version} has malformed prerelease metadata"
        ));
    }
    if let Some(build) = build
        && (build.is_empty() || !build.split('.').all(valid_identifier))
    {
        return Err(format!(
            "plugin version {version} has malformed build metadata"
        ));
    }
    Ok(())
}

fn valid_numeric(value: &str) -> bool {
    !value.is_empty()
        && (value == "0" || !value.starts_with('0'))
        && value.bytes().all(|b| b.is_ascii_digit())
}

fn valid_identifier(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

fn error(reason: &'static str, detail: impl Into<String>) -> CompatibilityError {
    CompatibilityError {
        reason,
        detail: detail.into(),
    }
}

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(bytes);
    let mut output = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write as _;
        write!(&mut output, "{byte:02x}").expect("writing to String cannot fail");
    }
    output
}

#[derive(serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
pub(crate) enum InstructionAction {
    #[serde(rename = "instructions")]
    Instructions,
}
#[derive(serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct InstructionRequest {
    pub action: InstructionAction,
    pub stage: crate::workspace::instruction_bundle::InstructionStage,
    pub host: crate::workspace::instruction_bundle::InstructionHost,
}

pub(crate) fn host_context(host: &HostIdentity) -> HostContext {
    HostContext {
        host_kind: host.kind().as_str().into(),
        host_thread_id: host.stored_session_id(),
    }
}
const CONTEXT_SHAPES: &str = r#"context loads instructions: {"action":"instructions","host":"claude","stage":"lesson"|"window"|"window_engine"|"planning"}"#;
fn tool_host() -> HostContext {
    if let Some(host) = host::process_host_identity() {
        return host_context(&host);
    }
    static THREAD: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    HostContext {
        host_kind: "tool_only".into(),
        host_thread_id: THREAD
            .get_or_init(|| crate::ids::new_id("tool").expect("host identity entropy"))
            .clone(),
    }
}
fn complete_context_request(
    mut request: serde_json::Value,
    native_host: Option<&HostContext>,
) -> serde_json::Value {
    let Some(fields) = request.as_object_mut() else {
        return request;
    };
    if !fields.contains_key("action") && fields.contains_key("stage") {
        fields.insert("action".into(), "instructions".into());
    }
    if fields.get("action").and_then(serde_json::Value::as_str) == Some("instructions") {
        if !fields.contains_key("host") {
            let kind = native_host
                .and_then(|host| HostKind::parse(&host.host_kind).ok())
                .or_else(|| host::process_host_identity().map(|host| host.kind()))
                .or_else(host::launch_host);
            if let Some(kind) = kind {
                fields.insert("host".into(), kind.as_str().into());
            }
        }
        if let Some(stage) = fields.get("stage").and_then(serde_json::Value::as_str)
            && matches!(
                stage,
                "orient_and_probe"
                    | "plan_and_route"
                    | "teach_and_practice"
                    | "interpret_and_repair"
                    | "review_and_transfer"
                    | "consolidate_and_resume"
                    | "papers"
                    | "papers_loop"
                    | "paper_build"
                    | "paper_marking"
                    | "test_debrief"
            )
        {
            fields.insert("stage".into(), "lesson".into());
        }
        if fields
            .get("operation")
            .and_then(serde_json::Value::as_str)
            .is_some_and(|op| matches!(op, "state_and_evidence" | "source_use" | "tool_recipes"))
        {
            fields.remove("operation");
        }
    }
    request
}
pub(crate) fn dispatch(
    cwd: &Path,
    operation: &str,
    request: serde_json::Value,
) -> Result<serde_json::Value, String> {
    dispatch_with_host(cwd, operation, request, None)
}
pub(crate) fn dispatch_with_host(
    cwd: &Path,
    operation: &str,
    request: serde_json::Value,
    native_host: Option<HostContext>,
) -> Result<serde_json::Value, String> {
    use serde_json::json;
    if matches!(operation, "turn" | "record")
        && let Some(workspace) = Workspace::discover(cwd).ok().flatten()
    {
        let host = native_host.clone().unwrap_or_else(tool_host);
        refuse_changed_conversation(&workspace, &host)?;
    }
    match operation {
        "context" => {
            let request: InstructionRequest =
                serde_json::from_value(complete_context_request(request, native_host.as_ref()))
                    .map_err(|e| format!("{e}. {CONTEXT_SHAPES}"))?;
            let Some(control) =
                crate::workspace::instruction_bundle::resolve_authorized_control(cwd)?
            else {
                return Ok(json!({"status":"unavailable","error":{"code":"inactive_workspace"}}));
            };
            Ok(crate::workspace::instruction_bundle::load(
                &control,
                request.stage,
                request.host,
                "instruction_only",
            ))
        }
        "search_sources" => handle_search(
            cwd,
            &serde_json::from_value(request).map_err(|e| e.to_string())?,
        ),
        "sources" => handle_sources(
            cwd,
            &serde_json::from_value(request).map_err(|e| e.to_string())?,
        ),
        "course_map" => {
            let request: crate::course_map::CourseMapRequest = serde_json::from_value(request)
                .map_err(|e| format!("{e}. course_map takes {{\"action\": \"inventory\" | \"add_files\" | \"write\" | \"read\" | \"reach\" | \"earlier\" | \"place\", ...}}"))?;
            crate::course_map::handle(cwd, request)
        }
        "turn" => {
            let request: crate::record::TurnRequest = serde_json::from_value(request)
                .map_err(|e| format!("{e}. turn takes {{\"message\": \"answer\" | \"question\" | \"explain\" | \"talk\", \"answers\": [{{...}}], \"reply\": {{...}}}}"))?;
            crate::record::handle_turn(cwd, &native_host.unwrap_or_else(tool_host), request)
        }
        "record" => {
            let request: crate::record::RecordRequest =
                serde_json::from_value(request).map_err(|e| {
                    format!(
                        "{e}. record takes {{\"action\": \"search\" | \"read\" | \"query\", ...}}"
                    )
                })?;
            crate::record::handle_record(cwd, request)
        }
        "compute" => {
            let request: crate::compute::ComputeRequest = serde_json::from_value(request)
                .map_err(|e| format!("{e}. compute takes {{\"code\": \"<python 3 snippet>\"}}"))?;
            crate::compute::handle_in(cwd, request)
        }
        _ => Err(format!("unknown tool: {operation}")),
    }
}
pub(crate) fn session_gate(cwd: &Path, host: Option<&HostContext>) -> Result<Option<bool>, String> {
    let Some(workspace) = Workspace::discover(cwd).ok().flatten() else {
        return Ok(None);
    };
    if host::started_on() {
        return Ok(Some(true));
    }
    let host = match host {
        Some(host) => host.clone(),
        None => match host::process_host_identity() {
            Some(identity) => host_context(&identity),
            None => return Ok(Some(false)),
        },
    };
    refuse_changed_conversation(&workspace, &host)?;
    Ok(Some(
        host::session_on(&workspace, &host.host_thread_id).unwrap_or(false),
    ))
}
pub(crate) fn refuse_changed_conversation(
    workspace: &Workspace,
    host: &HostContext,
) -> Result<(), String> {
    if host::launch_host() == Some(host::HostKind::Claude)
        && host.host_kind == "claude"
        && host::session_ended(workspace, &host.host_thread_id)?
    {
        return Err("conversation_changed: this Claude Code conversation was cleared or switched after Magnesium's tool connection started, so Magnesium will not read or record learner state for it. Start a new Claude Code session, or resume this conversation, to continue the lesson.".into());
    }
    Ok(())
}
pub(crate) fn host_session_start(
    cwd: &Path,
    host: &HostIdentity,
) -> Result<Option<String>, String> {
    let Some(workspace) = Workspace::discover(cwd).map_err(|e| e.to_string())? else {
        return Ok(None);
    };
    check_workspace_binding(&workspace)?;
    let begun = crate::record::set_up(&workspace)?;
    let goes_on = host::still_to_be(&workspace, host, host::Carried::Handed)?;
    let conversation = host;
    let host = host_context(host);
    let open = crate::record::lesson_open(&workspace, &host)?;
    if goes_on && open {
        let mut notice = format!("Magnesium.{TURN_GUIDANCE_AT_START}");
        if !crate::sittings::facts_before_reply() {
            notice.push_str(&where_the_lesson_stands(&workspace, conversation, &host));
        }
        return Ok(Some(notice));
    }
    let mut notice = if open {
        turn_notice(NoticeHook::SessionStart, Vec::new())
    } else {
        format!("Magnesium.{CLAUDE_START_GUIDANCE}")
    };
    if first_greeting_on_this_machine(begun.any_lesson) {
        notice.push_str(CLAUDE_NEW_LEARNER_GUIDANCE);
    }
    if let Some(why) = begun.earlier_waits {
        notice.push_str(&format!(" The history kept before this version of Magnesium is not in the record yet: {why}. Nothing is lost and Magnesium tries again each time; tell the learner once."));
    }
    if let Some(state) = crate::record::state_text(&workspace, &host, crate::study_day::now_ms()) {
        let limit = if open {
            STANDING_ROOM
        } else {
            NoticeHook::SessionStart.limit()
        };
        let room = limit.saturating_sub(notice.len() + 2);
        let (kept, _) = lines_within(state.lines(), room);
        if !kept.is_empty() {
            notice.push('\n');
            notice.push_str(&kept);
        }
    }
    Ok(Some(notice))
}
const STANDING: &str = "\n\nWhere this lesson stands, from the record:";
const CLAUDE_CODE_TAKES: usize = 10_000;
const STANDING_ROOM: usize = 9_500;
const REST_OF_STANDING: &str = "\n(The rest comes with your first turn.)";

fn where_the_lesson_stands(
    workspace: &Workspace,
    conversation: &HostIdentity,
    host: &HostContext,
) -> String {
    let now_ms = crate::study_day::now_ms();
    let Some(standing) = crate::record::standing(workspace, host, now_ms) else {
        return String::new();
    };
    let (kept, whole) = lines_within(standing.lines.iter().map(String::as_str), STANDING_ROOM);
    if whole {
        let _ = host::mark_told(workspace, conversation, standing.target.as_deref(), now_ms);
        format!("{STANDING}{kept}")
    } else {
        format!("{STANDING}{kept}{REST_OF_STANDING}")
    }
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
fn first_greeting_on_this_machine(folder_has_lessons: bool) -> bool {
    let Ok(paths) = crate::workspace::GlobalPaths::resolve() else {
        return !folder_has_lessons;
    };
    let marker = paths.greeted_marker();
    if marker.exists() {
        return false;
    }
    if paths.installed() {
        let _ = crate::workspace::write_private_atomic(&marker, b"");
    }
    !folder_has_lessons
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum NoticeHook {
    SessionStart,
    UserPromptSubmit,
}
impl NoticeHook {
    const fn limit(self) -> usize {
        match self {
            Self::SessionStart => 4096,
            Self::UserPromptSubmit => 1024,
        }
    }
}
const JUST_CHECKS_BY_TURN: &str = " The learner asks for just the checks that are due: send just_checks with this turn and pose only what its checks list.";
const TURN_GUIDANCE: &str = " A lesson is active: call turn once for this learner message, before you reply, and read what it returns.";
const TURN_GUIDANCE_AT_START: &str = " A lesson is active: call turn once for each learner message, before you reply, and read what it returns.";
const LESSON_RELOAD: &str = " If the lesson's guidance, which the first turn result of this conversation returned, is no longer in the conversation, as after a compaction, load it with context(action:\"instructions\", host:\"claude\", stage:\"lesson\") before you reply.";
const CLAUDE_START_GUIDANCE: &str = " Magnesium is on in this session and no lesson is open here, so nothing typed is kept yet: when the learner wants to study, your first turn call opens the lesson. For practice papers for an exam, the learner types /magnesium:papers.";
const CLAUDE_NEW_LEARNER_GUIDANCE: &str = " No lesson is recorded in this study folder, and no study folder on this machine has greeted the learner yet, so they are probably new to Magnesium: when it fits, tell them \"New here? Type /magnesium:help.\"";
pub(crate) fn host_user_prompt_submit(
    cwd: &Path,
    host: &HostIdentity,
    turn: Option<&str>,
    ordinal: Option<u64>,
    text: &str,
) -> Result<Option<String>, String> {
    let notice = prompt_notice(cwd, host, turn, ordinal, text)?;
    let Some(workspace) = Workspace::discover(cwd).map_err(|e| e.to_string())? else {
        return Ok(notice);
    };
    let now_ms = crate::study_day::now_ms();
    let context = host_context(host);
    let goes_on = host::still_to_be(&workspace, host, host::Carried::Handed)?;
    let before = notice.as_deref().unwrap_or_default().encode_utf16().count() + 2;
    let room = CLAUDE_CODE_TAKES.saturating_sub(before);
    let carried = goes_on
        .then(|| crate::record::carried(&workspace, &context, now_ms, room))
        .flatten();
    let facts = if crate::sittings::facts_before_reply() {
        crate::record::opening_facts(
            &workspace,
            &context,
            now_ms,
            crate::just_checks::asked_in_words(text),
            carried,
        )
    } else {
        carried.map(|carried| format!("\n{carried}"))
    };
    if goes_on {
        let _ = host::mark_carried(&workspace, host, host::Carried::Handed);
    }
    Ok(match (notice, facts) {
        (Some(notice), Some(facts)) => Some(format!("{notice}\n{facts}")),
        (notice, _) => notice,
    })
}

fn prompt_notice(
    cwd: &Path,
    host: &HostIdentity,
    turn: Option<&str>,
    ordinal: Option<u64>,
    text: &str,
) -> Result<Option<String>, String> {
    let Some(workspace) = Workspace::discover(cwd).map_err(|e| e.to_string())? else {
        return Ok(None);
    };
    check_workspace_binding(&workspace)?;
    let context = host_context(host);
    let key = match (turn, ordinal) {
        (Some(t), None) => host.stored_turn_id(t)?,
        (None, Some(n)) => host.stored_ordinal_turn_id(n),
        _ => return Err("unavailable_capture: ambiguous current turn".into()),
    };
    let now = crate::study_day::now_ms();
    let mut sitting_begins = false;
    if let Ok(mut sittings) = crate::sittings::Sittings::open(&workspace) {
        sitting_begins = sittings.note_learner_message(now).unwrap_or(false);
        let _ = sittings.reopen();
    }
    let map = sitting_begins
        .then(|| crate::course_map::notice_clause(&workspace))
        .flatten();
    if !crate::record::lesson_open(&workspace, &context)? {
        let mut notice = match native_capture::issue(&workspace, &context, &key, text, now) {
            Ok(ticket) => native_ticket_notice(&ticket),
            Err(_) => NO_TICKET.to_owned(),
        };
        if let Some(map) =
            map.filter(|map| notice.len() + map.len() <= NoticeHook::UserPromptSubmit.limit())
        {
            notice.push_str(&map);
        }
        return Ok(Some(notice));
    }
    native_capture::invalidate(&workspace, &context)?;
    crate::record::keep_prompt(
        &workspace,
        &context,
        &NewMessage {
            key: native_capture::event_key(&key),
            speaker: Speaker::Learner,
            kind: MESSAGE.into(),
            text: native_capture::learner_text(&context, text).into_owned(),
            metadata: Metadata {
                intent: native_capture::intent(&context, text),
                said: native_capture::said(&context, text),
                ..Default::default()
            },
        },
        now,
    )?;
    let checks_only = crate::just_checks::asked_in_words(text);
    let mut clauses: Vec<(&'static str, String)> = checks_only
        .then(|| ("just the checks", JUST_CHECKS_BY_TURN.to_owned()))
        .into_iter()
        .collect();
    clauses.extend(crate::record::turn_facts(
        &workspace,
        &context,
        now,
        checks_only,
    ));
    clauses.extend(map.map(|clause| ("the course map's counts", clause)));
    Ok(Some(turn_notice(NoticeHook::UserPromptSubmit, clauses)))
}
fn left_out(names: &[&str]) -> String {
    if names.is_empty() {
        String::new()
    } else {
        format!(" Left out for room: {}.", names.join(", "))
    }
}
fn turn_notice(hook: NoticeHook, clauses: Vec<(&'static str, String)>) -> String {
    let limit = hook.limit();
    let mut notice = String::from("Magnesium.");
    match hook {
        NoticeHook::UserPromptSubmit => notice.push_str(TURN_GUIDANCE),
        NoticeHook::SessionStart => {
            notice.push_str(TURN_GUIDANCE_AT_START);
            if !crate::mcp::catalog::guided_by_the_window() {
                notice.push_str(LESSON_RELOAD);
            }
        }
    }
    let mut used = notice.len();
    let mut kept = vec![false; clauses.len()];
    for (at, (_, clause)) in clauses.iter().enumerate() {
        if used + clause.len() <= limit {
            kept[at] = true;
            used += clause.len();
        }
    }
    let missing = |kept: &[bool]| {
        clauses
            .iter()
            .zip(kept)
            .filter(|(_, kept)| !**kept)
            .map(|((name, _), _)| *name)
            .collect::<Vec<_>>()
    };
    while used + left_out(&missing(&kept)).len() > limit {
        let Some(last) = kept.iter().rposition(|kept| *kept) else {
            break;
        };
        kept[last] = false;
        used -= clauses[last].1.len();
    }
    for ((_, clause), kept) in clauses.iter().zip(&kept) {
        if *kept {
            notice.push_str(clause);
        }
    }
    notice.push_str(&left_out(&missing(&kept)));
    notice
}
const NO_TICKET: &str = "Magnesium. No lesson is open here, so this message was not kept. If it is about studying, call turn before you reply, with learner_text set to the learner's exact words: that opens the lesson.";
fn native_ticket_notice(ticket: &str) -> String {
    format!(
        "Magnesium. No lesson is open here, so this message was not kept. If it is about studying, call turn before you reply, with ticket \"{ticket}\" and learner_text set to the learner's exact words: that opens the lesson and keeps the message as they sent it."
    )
}

pub(crate) fn host_response_stop_with_delivery(
    cwd: &Path,
    host: &HostIdentity,
    turn: &str,
    text: Option<&str>,
) -> Result<(), String> {
    let Some(text) = text else { return Ok(()) };
    let Some(workspace) = Workspace::discover(cwd).map_err(|e| e.to_string())? else {
        return Ok(());
    };
    check_workspace_binding(&workspace)?;
    crate::record::keep_reply(&workspace, &host_context(host), turn, text)
}
pub(crate) fn host_keep_aside(
    cwd: &Path,
    host: &HostIdentity,
    turn: &str,
    text: &str,
) -> Result<(), String> {
    let Some(workspace) = Workspace::discover(cwd).map_err(|e| e.to_string())? else {
        return Ok(());
    };
    crate::record::keep_aside(&workspace, &host_context(host), turn, text)
}
pub(crate) fn host_keep_cut_short(
    cwd: &Path,
    host: &HostIdentity,
    transcript: &Path,
    prompt: Option<&str>,
) -> Result<(), String> {
    let Some(workspace) = Workspace::discover(cwd).map_err(|e| e.to_string())? else {
        return Ok(());
    };
    let mut unkept = Vec::new();
    for said in crate::asides::said_to_earlier_prompts(transcript, prompt) {
        unkept.push((host.stored_turn_id(&said.prompt)?, said));
    }
    crate::record::keep_replies_cut_short(&workspace, &host_context(host), unkept)
}
pub(crate) fn open_lesson_on_prompt(
    cwd: &Path,
    host: &HostIdentity,
    prompt: &str,
) -> Result<(), String> {
    let Some(workspace) = Workspace::discover(cwd).map_err(|e| e.to_string())? else {
        return Ok(());
    };
    check_workspace_binding(&workspace)?;
    let goes_on = || {
        crate::mcp::catalog::window_surface()
            && !prompt.trim_start().starts_with('/')
            && crate::record::under_way(&workspace)
    };
    if host::turns_on(prompt) || goes_on() {
        crate::record::open_lesson(&workspace, &host_context(host))?;
    }
    Ok(())
}
pub(crate) fn start_with_ticket(
    workspace: &Workspace,
    conn: &rusqlite::Connection,
    host: &HostContext,
    ticket: &str,
    text: &str,
    now_ms: i64,
) -> Result<String, String> {
    let message = native_capture::verify(workspace, host, ticket, text, now_ms)?;
    let event =
        crate::record::log::capture_opening(conn, host, &message, Origin::HostObserved, now_ms)?;
    let _ = native_capture::invalidate(workspace, host);
    Ok(event)
}

#[cfg(test)]
mod native_capture_tests;
#[cfg(test)]
mod tests;
