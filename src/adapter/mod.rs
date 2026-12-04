pub(crate) mod core_rules;
use crate::workspace::Workspace;
use std::borrow::Cow;
use std::path::Path;
pub(crate) mod cli;
pub(crate) mod helpers;
pub(crate) mod host;
pub(crate) mod native_capture;
mod reply_check;
pub(crate) mod search;
pub(crate) mod sources;
pub(crate) mod types;
pub(crate) use helpers::resolve_workspace;
pub(crate) use host::{HostIdentity, HostKind, check_workspace_binding};
pub(crate) use search::handle_search;
pub(crate) use sources::{PdfCopyError, handle_sources, read_authorized_pdf, read_bounded_bytes};
pub(crate) use types::*;
pub(crate) const SUPPORTED_PROTOCOL_VERSION: u64 = 2;
pub(crate) const INSTRUCTIONS_FILENAME: &str = "INSTRUCTIONS.md";
pub(crate) const HARNESS_INSTRUCTIONS: &str = include_str!("../workspace/instructions.md");
pub(crate) const TEACHING_POLICY_VERSION: &str = "teaching-policy/v2";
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

#[allow(dead_code)]
#[derive(serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(untagged)]
pub(crate) enum LearningStepRequest {
    Update(Box<crate::learner::UpdateRequest>),
    EndSitting(crate::closing::EndSittingRequest),
    JustChecks(crate::just_checks::JustChecksRequest),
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
    pub operation: Option<crate::workspace::instruction_bundle::InstructionOperation>,
}
#[allow(dead_code)]
#[derive(serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(untagged)]
pub(crate) enum ContextRequest {
    Learner(Box<crate::learner::read::ContextReadRequest>),
    Instructions(InstructionRequest),
}

pub(crate) fn host_context(host: &HostIdentity) -> crate::learner::HostContext {
    crate::learner::HostContext {
        host_kind: host.kind().as_str().into(),
        host_thread_id: host.stored_session_id(),
    }
}
const CONTEXT_SHAPES: &str = r#"context takes either an instruction load {"action":"instructions","host":"claude","stage":"orient_and_probe"|"plan_and_route"|"teach_and_practice"|"interpret_and_repair"|"review_and_transfer"|"consolidate_and_resume"|"papers"|"papers_loop"|"planning"} with optional "operation":"state_and_evidence"|"source_use"|"tool_recipes", or a learner-state read {"schema":"learner-model/v2","action":"status"|"prepare"|"session_choices"|"pending_events",...} without host or stage; with no action, a stage loads instructions and a goal prepares"#;
const MEMORY_SHAPES: &str = r#"memory takes {"schema":"learner-model/v2","action":"search","goal":"<topic>","original_query":"<learner's words>"}, {"schema":"learner-model/v2","action":"read","refs":[{"kind":"current_memory"|"observation"|"event","id":"<id>"}]}, or {"schema":"learner-model/v2","action":"browse"} with optional "topic"; other actions are topics, history, reviews, observations and pending_work"#;
fn tool_host() -> crate::learner::HostContext {
    if let Some(host) = host::process_host_identity() {
        return host_context(&host);
    }
    static THREAD: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    crate::learner::HostContext {
        host_kind: "tool_only".into(),
        host_thread_id: THREAD
            .get_or_init(|| crate::learner::store::new_id("tool").expect("host identity entropy"))
            .clone(),
    }
}
fn complete_context_request(
    mut request: serde_json::Value,
    native_host: Option<&crate::learner::HostContext>,
) -> serde_json::Value {
    let Some(fields) = request.as_object_mut() else {
        return request;
    };
    if !fields.contains_key("action") {
        if fields.contains_key("stage") {
            fields.insert("action".into(), "instructions".into());
        } else if fields.contains_key("goal") {
            fields.insert("action".into(), "prepare".into());
            fields
                .entry("schema")
                .or_insert_with(|| crate::learner::SCHEMA.into());
        }
    }
    if fields.get("action").and_then(serde_json::Value::as_str) == Some("instructions")
        && !fields.contains_key("host")
    {
        let kind = native_host
            .and_then(|host| HostKind::parse(&host.host_kind).ok())
            .or_else(|| host::process_host_identity().map(|host| host.kind()))
            .or_else(host::launch_host);
        if let Some(kind) = kind {
            fields.insert("host".into(), kind.as_str().into());
        }
    }
    request
}
fn open_store(workspace: &Workspace) -> Result<crate::learner::LearnerStore, String> {
    crate::learner::LearnerStore::open(
        &workspace.store_path(),
        &workspace.id().map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())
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
    native_host: Option<crate::learner::HostContext>,
) -> Result<serde_json::Value, String> {
    let caller = native_host
        .clone()
        .or_else(|| host::process_host_identity().map(|host| host_context(&host)));
    if operation == "learning_step"
        && (crate::closing::is_end_request(&request) || crate::just_checks::is_request(&request))
        && !crate::mcp::catalog::window_surface()
        && let Some(host) = caller.as_ref()
        && let Ok(Some(workspace)) = Workspace::discover(cwd)
        && crate::record::thread_uses_turn(&workspace, host)
    {
        return Err(crate::record::RECORDED_BY_TURN.into());
    }
    if operation == "learning_step" && crate::closing::is_end_request(&request) {
        return crate::closing::end_from_tool(cwd, caller.as_ref());
    }
    if operation == "learning_step" && crate::just_checks::is_request(&request) {
        let by = caller.as_ref().map(|host| host.host_thread_id.as_str());
        let asker = |workspace: &Workspace| crate::just_checks::Asker {
            lesson_active: caller.as_ref().is_some_and(|host| {
                open_store(workspace)
                    .and_then(|store| store.binding(host).map_err(|e| e.to_string()))
                    .is_ok_and(|(_, active)| active)
            }),
        };
        let start = || {
            let request = serde_json::json!({
                "schema": crate::learner::SCHEMA,
                "action": "update",
                "request_id": crate::learner::store::new_id("checks").map_err(|e| e.to_string())?,
                "session": {"operation": "start", "client_ref": "quick-checks", "goal": "Quick checks"},
            });
            let result = dispatch_inner(cwd, "learning_step", request, native_host.clone())?;
            (result["update_status"] == "committed")
                .then_some(())
                .ok_or_else(|| result.to_string())
        };
        return Ok(crate::just_checks::from_tool(cwd, by, asker, start));
    }
    let lifted = crate::just_checks::lift_on_stage(
        cwd,
        operation,
        &request,
        caller.as_ref().map(|host| host.host_thread_id.as_str()),
    );
    if let Some(refusal) = due_checks_first(cwd, operation, &request) {
        return Ok(refusal);
    }
    if operation == "learning_step" {
        let _ = sittings_here(cwd, false);
    }
    let update = (operation == "learning_step").then(|| request.clone());
    let paper_stage = operation == "context"
        && matches!(
            request.get("stage").and_then(serde_json::Value::as_str),
            Some("papers" | "papers_loop")
        );
    let status = operation == "context"
        && request.get("action").and_then(serde_json::Value::as_str) == Some("status");
    let mut result = dispatch_inner(cwd, operation, request, native_host.clone())?;
    if lifted && result.is_object() {
        result["sitting_note"] = crate::just_checks::LIFTED_NOTE.into();
    }
    open_sitting(
        cwd,
        update.as_ref(),
        paper_stage,
        caller.as_ref(),
        &mut result,
    );
    if let Some(update) = &update {
        add_goal_context(cwd, update, native_host, &mut result);
    }
    if status {
        add_repairs_waiting(cwd, &mut result);
    }
    Ok(result)
}

fn add_repairs_waiting(cwd: &Path, result: &mut serde_json::Value) {
    if !crate::sittings::checks_wanted() || !result.is_object() || result.get("error").is_some() {
        return;
    }
    let Ok(Some(workspace)) = Workspace::discover(cwd) else {
        return;
    };
    if let Ok(store) = crate::practice::open_store(&workspace)
        && let Ok(items) = crate::practice::snapshot(&store.conn, workspace.root())
    {
        result["repairs_waiting"] = crate::practice::waiting_rows_json(&items);
    }
}
fn add_goal_context(
    cwd: &Path,
    update: &serde_json::Value,
    native_host: Option<crate::learner::HostContext>,
    result: &mut serde_json::Value,
) {
    if result["update_status"] != "committed"
        || !matches!(
            update["session"]["operation"].as_str(),
            Some("start" | "resume")
        )
    {
        return;
    }
    let Ok(Some(workspace)) = Workspace::discover(cwd) else {
        return;
    };
    let Ok(store) = open_store(&workspace) else {
        return;
    };
    let goal = update["session"]["goal"]
        .as_str()
        .map(str::to_owned)
        .or_else(|| {
            let id = update["session"]["session_id"].as_str()?;
            store
                .conn
                .query_row(
                    "SELECT goal FROM learning_sessions WHERE session_id=?1",
                    [id],
                    |r| r.get::<_, String>(0),
                )
                .ok()
        });
    let Some(goal) = goal.filter(|goal| !goal.trim().is_empty()) else {
        return;
    };
    let host = native_host.unwrap_or_else(tool_host);
    let read = crate::learner::read::prepare_snapshot_for_tool(
        &store.conn,
        &host.host_kind,
        &host.host_thread_id,
        serde_json::json!({"schema": crate::learner::SCHEMA, "action": "prepare", "goal": goal}),
        crate::learner::read::Tool::Context,
    )
    .and_then(|prepared| crate::learner::read::finish_trace(&store.conn, prepared, false));
    if let Ok(context) = read
        && context.get("error").is_none()
    {
        result["context"] = context;
    }
}
pub(crate) fn session_gate(
    cwd: &Path,
    host: Option<&crate::learner::HostContext>,
) -> Result<Option<bool>, String> {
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
    host: &crate::learner::HostContext,
) -> Result<(), String> {
    if host::launch_host() == Some(host::HostKind::Claude)
        && host.host_kind == "claude"
        && host::session_ended(workspace, &host.host_thread_id)?
    {
        return Err("conversation_changed: this Claude Code conversation was cleared or switched after Magnesium's tool connection started, so Magnesium will not read or record learner state for it. Start a new Claude Code session, or resume this conversation, to continue the lesson.".into());
    }
    Ok(())
}
fn sittings_here(cwd: &Path, write: bool) -> Option<(Workspace, crate::sittings::Sittings)> {
    let workspace = Workspace::discover(cwd).ok()??;
    check_workspace_binding(&workspace).ok()?;
    let sittings = if write {
        crate::sittings::Sittings::open(&workspace).ok()?
    } else {
        crate::sittings::Sittings::open_existing(&workspace).ok()??
    };
    Some((workspace, sittings))
}
fn open_sitting(
    cwd: &Path,
    update: Option<&serde_json::Value>,
    paper_stage: bool,
    caller: Option<&crate::learner::HostContext>,
    result: &mut serde_json::Value,
) {
    if !result.is_object() {
        return;
    }
    let Ok(Some(workspace)) = Workspace::discover(cwd) else {
        return;
    };
    if check_workspace_binding(&workspace).is_err() {
        return;
    }
    let now = crate::sittings::now_ms();
    let today = crate::sittings::local_day(now);
    let committed = update.filter(|_| result["update_status"] == "committed");
    let practice_change = committed.is_some_and(touches_practice);
    let mut report = crate::practice::GapLogReport::default();
    if paper_stage || practice_change {
        report = crate::practice::sync_gap_logs(&workspace, today);
    }
    let mut outcomes = Vec::new();
    if let Some(request) = committed.filter(|_| practice_change)
        && let Ok(store) = crate::practice::open_store(&workspace)
        && let Ok(items) = crate::practice::snapshot(&store.conn, workspace.root())
    {
        let effects = crate::practice::attempt_effects(&store.conn, &items, request, result);
        if let Some(summary) =
            crate::practice::update_summary(&items, &effects, request, &store.conn)
        {
            result["practice"] = summary;
        }
        let chat = |id: &str| {
            items.iter().any(|item| {
                item.facts.item_id == id
                    && item.facts.origin == crate::learner::practice::Origin::Chat
            })
        };
        for attempt in &effects {
            for (item, effect) in &attempt.effects {
                if chat(item)
                    && let Some(outcome) = crate::sittings::outcome(effect)
                {
                    outcomes.push((item.clone(), outcome));
                }
            }
        }
        if has_chat_attempt(request) {
            result["quick_checks"] = serde_json::json!({
                "open_labels": crate::practice::open_labels(&items),
                "note": "One quick check per misunderstanding. When an attempt shows the same misunderstanding as one of these, even in another form or another step, reuse its label exactly. Make a new label only for a different misunderstanding.",
            });
        }
    }
    let message =
        update.is_some_and(|request| crate::sittings::carries_learner_message(request, result));
    if let Some((workspace, mut sittings)) = sittings_here(cwd, message || !outcomes.is_empty()) {
        if message {
            let _ = sittings.note_learner_message(&workspace, now);
        }
        let _ = sittings.settle(&outcomes);
        let by = caller.map(|host| host.host_thread_id.as_str());
        if (practice_change || !outcomes.is_empty())
            && sittings
                .end_checks_only_when_done(&workspace, by, now)
                .unwrap_or(false)
        {
            result["sitting_ended"] = true.into();
            result["sitting_note"] = crate::just_checks::ENDED_NOTE.into();
        }
        let alone = sittings
            .take_checks_only_opener(&workspace, by, now)
            .ok()
            .flatten();
        if alone.is_some() || workspace.opener() != crate::workspace::OpenerMode::Off {
            let mut synced = crate::practice::GapLogReport::default();
            let opener = match alone {
                Some(alone) => Some(alone),
                None => sittings
                    .take_opener(&workspace, now, &mut synced)
                    .ok()
                    .flatten(),
            };
            if let Some(opener) = opener {
                result["sitting_opener"] = opener.text.into();
                if crate::sittings::checks_wanted() {
                    result["sitting_checks"] = opener.checks;
                    result["sitting_redos"] = opener.redos;
                }
            }
            report.merge(synced);
        }
    }
    if let Some(gap_logs) = report.to_json() {
        result["gap_logs"] = gap_logs;
    }
    crate::readings::add_to_result(&workspace, committed, practice_change, paper_stage, result);
}
fn touches_practice(request: &serde_json::Value) -> bool {
    let nonempty = |field: &str| {
        request[field]
            .as_array()
            .is_some_and(|items| !items.is_empty())
    };
    nonempty("practice")
        || nonempty("attempt_corrections")
        || request["observations"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|o| {
                o.get("attempt").is_some_and(|a| !a.is_null())
                    || o["attempts"].as_array().is_some_and(|a| !a.is_empty())
            })
}
fn has_chat_attempt(request: &serde_json::Value) -> bool {
    request["observations"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|o| o.get("attempt").filter(|a| a.is_object()))
        .any(|a| {
            a.get("paper").is_none_or(serde_json::Value::is_null)
                && a["counts_for"].as_array().is_none_or(Vec::is_empty)
        })
}
fn due_checks_first(
    cwd: &Path,
    operation: &str,
    request: &serde_json::Value,
) -> Option<serde_json::Value> {
    let stage = request.get("stage")?.as_str()?;
    if operation != "context"
        || request
            .get("action")
            .is_some_and(|action| action != "instructions")
        || !matches!(
            stage,
            "orient_and_probe" | "plan_and_route" | "teach_and_practice"
        )
    {
        return None;
    }
    let (workspace, mut sittings) = sittings_here(cwd, false)?;
    if workspace.opener() != crate::workspace::OpenerMode::Block {
        return None;
    }
    let counts = sittings.open_counts().ok()??;
    let now = crate::sittings::now_ms();
    let mut synced = crate::practice::GapLogReport::default();
    let claimed = sittings
        .take_opener(&workspace, now, &mut synced)
        .ok()
        .flatten();
    let opener = claimed.or_else(|| sittings.opener_now(&workspace, now).ok().flatten());
    let mut refusal = serde_json::json!({
        "status": "unavailable",
        "recommended_stage": stage,
        "error": {
            "code": "due_checks_first",
            "message": format!(
                "This study folder opens each sitting with its quick checks before new material: due {}, posed {}. Pose each one, or record the learner's decline, then load this stage again. Stages review_and_transfer, interpret_and_repair, consolidate_and_resume, papers and papers_loop stay open.",
                counts.due, counts.posed
            ),
        },
    });
    if let Some(opener) = opener {
        refusal["sitting_opener"] = opener.text.into();
        if crate::sittings::checks_wanted() {
            refusal["sitting_checks"] = opener.checks;
            refusal["sitting_redos"] = opener.redos;
        }
    }
    if let Some(gap_logs) = synced.to_json() {
        refusal["gap_logs"] = gap_logs;
    }
    Some(refusal)
}
fn dispatch_inner(
    cwd: &Path,
    operation: &str,
    request: serde_json::Value,
    native_host: Option<crate::learner::HostContext>,
) -> Result<serde_json::Value, String> {
    use serde_json::json;
    if operation == "learning_step"
        && serde_json::to_vec(&request)
            .map_err(|e| e.to_string())?
            .len()
            > crate::learner::limits::REQUEST_BYTES
    {
        return Err("field_too_large: semantic request exceeds 1 MiB".into());
    }
    let request = if operation == "context" {
        complete_context_request(request, native_host.as_ref())
    } else {
        request
    };
    if operation == "context" && request["action"] == "instructions" {
        let request: InstructionRequest =
            serde_json::from_value(request).map_err(|e| format!("{e}. {CONTEXT_SHAPES}"))?;
        let Some(control) = crate::workspace::instruction_bundle::resolve_authorized_control(cwd)?
        else {
            return Ok(json!({"status":"unavailable","error":{"code":"inactive_workspace"}}));
        };
        return Ok(crate::workspace::instruction_bundle::load(
            &control,
            request.stage,
            request.host,
            request.operation,
            "instruction_only",
        ));
    }
    if operation == "search_sources" {
        return handle_search(
            cwd,
            &serde_json::from_value(request).map_err(|e| e.to_string())?,
        );
    }
    if operation == "course_map" {
        let request: crate::course_map::CourseMapRequest = serde_json::from_value(request)
            .map_err(|e| format!("{e}. course_map takes {{\"action\": \"inventory\" | \"add_files\" | \"write\" | \"read\" | \"reach\", ...}}"))?;
        return crate::course_map::handle(cwd, request);
    }
    if operation == "turn" && !crate::mcp::catalog::window_surface() {
        let request: crate::record::TurnRequest = serde_json::from_value(request)
            .map_err(|e| format!("{e}. turn takes {{\"message\": \"answer\" | \"question\" | \"explain\" | \"talk\", \"answers\": [{{...}}], \"reply\": {{...}}}}"))?;
        let host = native_host.unwrap_or_else(tool_host);
        return crate::record::handle_turn(cwd, &host, request);
    }
    if operation == "record" && !crate::mcp::catalog::window_surface() {
        let request: crate::record::RecordRequest =
            serde_json::from_value(request).map_err(|e| {
                format!("{e}. record takes {{\"action\": \"search\" | \"read\" | \"query\", ...}}")
            })?;
        return crate::record::handle_record(cwd, request);
    }
    if operation == "sources" {
        return handle_sources(
            cwd,
            &serde_json::from_value(request).map_err(|e| e.to_string())?,
        );
    }
    if operation == crate::mcp::catalog::REPLY_TOOL && crate::mcp::catalog::window_surface() {
        let request: ReplyRequest = serde_json::from_value(request)
            .map_err(|e| format!("{e}. reply takes {{\"text\":\"<your whole reply>\"}}"))?;
        let host = native_host.unwrap_or_else(tool_host);
        let event = host_reply(cwd, &host, &request.text)?;
        let next = match (request.save_after, &event) {
            (true, Some(event)) => format!(
                "Send the memory edit or checkpoint due now, in one learning_step, with no text: the learner already has your reply. If this reply set a task, the checkpoint's pending_task names it: proposal_event_ref {event}, and conditions the task's words copied exactly from your reply."
            ),
            (true, None) => "Send the memory edit or checkpoint due now, in one learning_step, with no text: the learner already has your reply.".to_owned(),
            (false, _) => "End the turn now, with no text: the learner already has your reply.".to_owned(),
        };
        return Ok(match event {
            Some(event) => json!({"shown": true, "event_id": event, "next": next}),
            None => json!({"shown": true, "next": next}),
        });
    }
    if !matches!(operation, "context" | "memory" | "learning_step") {
        return Err(format!("unknown tool: {operation}"));
    }
    let host = native_host.unwrap_or_else(tool_host);
    let Some(resolved) = resolve_workspace(cwd)? else {
        return Ok(json!({"schema":crate::learner::SCHEMA,"active":false,"outcome":"inactive"}));
    };
    refuse_changed_conversation(resolved.workspace(), &host)?;
    if operation == "learning_step"
        && crate::record::records_by_turn(&request)
        && crate::record::thread_uses_turn(resolved.workspace(), &host)
    {
        return Err(crate::record::RECORDED_BY_TURN.into());
    }
    let store = open_store(resolved.workspace())?;
    match operation {
        "context" | "memory" => {
            use crate::learner::read::Tool;
            let tool = if operation == "context" {
                Tool::Context
            } else {
                Tool::Memory
            };
            let prepared = crate::learner::read::prepare_snapshot_for_tool(
                &store.conn,
                &host.host_kind,
                &host.host_thread_id,
                request,
                tool,
            )
            .map_err(|error| match operation {
                _ if !error.starts_with("invalid_variant") => error,
                "context" => format!("{error}. {CONTEXT_SHAPES}"),
                _ => format!("{error}. {MEMORY_SHAPES}"),
            })?;
            let allowed = store.binding(&host).is_ok_and(|(_, active)| active);
            crate::learner::read::finish_trace(&store.conn, prepared, allowed)
        }
        _ if request["action"] == "control" => Err(CONTROL_REMOVED.into()),
        _ => update(resolved.workspace(), &host, &store, request),
    }
}
const CONTROL_REMOVED: &str = "control_removed: learning_step has no control action. Pause, stop and recording on or off no longer exist: a session that is on keeps everything typed in its lesson until the session ends, and a session that is off keeps nothing. When the learner is done for now, send {\"schema\":\"learner-model/v2\",\"action\":\"end_sitting\"}; the next message here goes on with the same lesson. When they have finished the lesson for good, send an update with session.complete.";
const NATIVE_SESSION_SHAPE: &str = r#""session":{"operation":"start","client_ref":"<name>","goal":"<goal>"} or "session":{"operation":"resume","session_id":"<id>","expected_revision":<revision>}"#;
fn update(
    workspace: &Workspace,
    host: &crate::learner::HostContext,
    store: &crate::learner::LearnerStore,
    request: serde_json::Value,
) -> Result<serde_json::Value, String> {
    use serde_json::json;
    match store.replay(host, &request) {
        Ok(Some(receipt)) => return serde_json::to_value(receipt).map_err(|e| e.to_string()),
        Err(error) => return Ok(json!({"schema":crate::learner::SCHEMA,"error":error})),
        Ok(None) => {}
    }
    let native = match request.get("native_capture").filter(|v| !v.is_null()) {
        Some(proof) => {
            if request["schema"] != crate::learner::SCHEMA
                || request["action"] != "update"
                || !crate::learner::SessionEdit::accepts_capture_operation(
                    request
                        .pointer("/session/operation")
                        .and_then(serde_json::Value::as_str),
                )
            {
                return Err(format!(
                    "invalid_variant: native_capture requires explicit session.{}: {NATIVE_SESSION_SHAPE}",
                    crate::learner::SessionEdit::CAPTURE_OPERATIONS.join(" or session.")
                ));
            }
            let proof: crate::learner::NativeCaptureRequest =
                serde_json::from_value(proof.clone()).map_err(|e| e.to_string())?;
            Some(native_capture::verify(
                workspace,
                host,
                &proof.ticket,
                &proof.text,
                crate::learner::store::now_ms(),
            )?)
        }
        None => None,
    };
    match store.update_with_native_capture(host, request, native.as_ref()) {
        Ok(value) => {
            if native.is_some() {
                let _ = native_capture::invalidate(workspace, host);
            }
            serde_json::to_value(value).map_err(|e| e.to_string())
        }
        Err(error) => Ok(json!({"schema":crate::learner::SCHEMA,"error":error})),
    }
}
pub(crate) fn host_session_start(
    cwd: &Path,
    host: &HostIdentity,
) -> Result<Option<String>, String> {
    let Some(workspace) = Workspace::discover(cwd).map_err(|e| e.to_string())? else {
        return Ok(None);
    };
    check_workspace_binding(&workspace)?;
    let store = open_store(&workspace)?;
    let host = host_context(host);
    let mut notice = hook_notice(
        &workspace,
        &store,
        &host,
        None,
        NoticeHook::SessionStart {
            core_rules: workspace.core_rules_on(),
        },
        None,
        None,
    )?;
    let folder_has_lessons = store
        .conn
        .query_row("SELECT EXISTS(SELECT 1 FROM learning_sessions)", [], |r| {
            r.get::<_, bool>(0)
        })
        .map_err(|e| e.to_string())?;
    if first_greeting_on_this_machine(folder_has_lessons) {
        notice.push_str(CLAUDE_NEW_LEARNER_GUIDANCE);
    }
    if crate::mcp::catalog::window_surface() {
        notice.push_str(CLAUDE_WINDOW_REPLY_GUIDANCE);
    } else if let Some(state) =
        crate::record::state_text(&workspace, &host, crate::learner::store::now_ms())
    {
        let room = NoticeHook::SessionStart { core_rules: false }
            .additional_context_limit()
            .saturating_sub(notice.len() + 2);
        let mut kept = String::new();
        for line in state.lines() {
            if kept.len() + line.len() + 1 > room {
                break;
            }
            kept.push('\n');
            kept.push_str(line);
        }
        if !kept.is_empty() {
            notice.push('\n');
            notice.push_str(&kept);
        }
    }
    Ok(Some(notice))
}
pub(crate) fn set_core_rules(on: bool) -> std::process::ExitCode {
    let result = std::env::current_dir()
        .and_then(|cwd| Workspace::discover(&cwd))
        .map_err(|error| error.to_string())
        .and_then(|workspace| {
            workspace.ok_or_else(|| {
                "no Magnesium study folder here; run `magnesium init` first".to_owned()
            })
        })
        .and_then(|workspace| {
            workspace
                .set_core_rules(on)
                .map_err(|error| error.to_string())
        });
    match result {
        Ok(()) if on => {
            println!(
                "Core rules on: after a compaction during a lesson, Magnesium puts its core teaching rules in front of the tutor."
            );
            std::process::ExitCode::SUCCESS
        }
        Ok(()) => {
            println!(
                "Core rules off: after a compaction during a lesson, Magnesium asks the tutor to reload its instructions, as before."
            );
            std::process::ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("magnesium: {error}");
            std::process::ExitCode::FAILURE
        }
    }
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
    SessionStart { core_rules: bool },
    UserPromptSubmit,
}
impl NoticeHook {
    const fn additional_context_limit(self) -> usize {
        match self {
            Self::SessionStart { .. } => 4096,
            Self::UserPromptSubmit => 512,
        }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Clause {
    Required,
    ConfusionReminder,
    TaskReminder,
    ReplyFeedback,
    Sitting,
    UnboundRecovery,
}
const GIVE_WAY_ORDER: [Clause; 5] = [
    Clause::TaskReminder,
    Clause::ReplyFeedback,
    Clause::ConfusionReminder,
    Clause::Sitting,
    Clause::UnboundRecovery,
];
const STATE_ADVICE: &str = " Read context.prepare on new conversation, compaction, changed goal or contradiction; learning_step revises memory without an assessment gate.";
fn hook_notice(
    workspace: &Workspace,
    store: &crate::learner::LearnerStore,
    host: &crate::learner::HostContext,
    event: Option<&str>,
    hook: NoticeHook,
    sitting: Option<&str>,
    closing: Option<&'static str>,
) -> Result<String, String> {
    let (_, active) = store.binding(host).map_err(|e| e.to_string())?;
    let by_turn =
        !crate::mcp::catalog::window_surface() && crate::record::thread_uses_turn(workspace, host);
    if by_turn && active {
        return Ok(turn_notice(
            hook,
            sitting.into_iter().map(str::to_owned).collect(),
        ));
    }
    let (generation,pending,unbound):(i64,i64,i64)=store.conn.query_row("SELECT memory_generation,(SELECT count(*) FROM learning_events WHERE host_kind=?1 AND host_thread_id=?2 AND processing='pending'),(SELECT count(*) FROM learning_events WHERE session_id IS NULL AND processing='pending') FROM workspace_meta",rusqlite::params![host.host_kind,host.host_thread_id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).map_err(|e|e.to_string())?;
    let state = format!(
        "Magnesium learner-model/v2; generation {generation}; pending {pending}; unbound {unbound}; learning {active}; current event {}.",
        event.unwrap_or("unavailable (use labeled reported events)")
    );
    let mut clauses: Vec<(Clause, Cow<'static, str>)> = Vec::new();
    if active {
        clauses.push((Clause::Required, CLAUDE_LESSON_GUIDANCE.into()));
        if hook == (NoticeHook::SessionStart { core_rules: false }) {
            clauses.push((Clause::Required, CLAUDE_RELOAD_GUIDANCE.into()));
        }
        if matches!(hook, NoticeHook::SessionStart { .. }) {
            clauses.push((Clause::Required, crate::closing::END_GUIDANCE.into()));
        }
    } else {
        clauses.push((Clause::Required, CLAUDE_START_GUIDANCE.into()));
    }
    if active && hook == (NoticeHook::SessionStart { core_rules: true }) {
        clauses.push((
            Clause::Required,
            format!("\n\n{}", core_rules::text()).into(),
        ));
    }
    if let Some(sitting) = sitting {
        clauses.push((Clause::Sitting, sitting.to_owned().into()));
    }
    if unbound > 0 {
        clauses.push((
            Clause::UnboundRecovery,
            " Unbound work: context.pending_work unbound_only:true.".into(),
        ));
    }
    if let (true, NoticeHook::UserPromptSubmit) = (active, hook) {
        clauses.push((Clause::TaskReminder, reply_check::task_reminder().into()));
        clauses.push((
            Clause::ConfusionReminder,
            reply_check::CONFUSION_REMINDER.into(),
        ));
        if let Some(feedback) = event.and_then(|event| {
            reply_check::feedback(&store.conn, host, event)
                .ok()
                .flatten()
        }) {
            clauses.push((Clause::ReplyFeedback, feedback.into()));
        }
    }
    if let Some(closing) = closing {
        clauses.push((Clause::Required, closing.into()));
    }
    Ok(fit(state, clauses, hook.additional_context_limit()))
}
fn fit(mut state: String, mut clauses: Vec<(Clause, Cow<'static, str>)>, limit: usize) -> String {
    let length = |state: &str, clauses: &[(Clause, Cow<'static, str>)]| {
        state.len() + clauses.iter().map(|(_, text)| text.len()).sum::<usize>()
    };
    if length(&state, &clauses) + STATE_ADVICE.len() <= limit {
        state.push_str(STATE_ADVICE);
    }
    for droppable in GIVE_WAY_ORDER {
        if length(&state, &clauses) <= limit {
            break;
        }
        clauses.retain(|(clause, _)| *clause != droppable);
    }
    clauses
        .iter()
        .fold(state, |notice, (_, text)| notice + text.as_ref())
}
const CLAUDE_LESSON_GUIDANCE: &str =
    " A lesson is active: interpret this learner turn with learning_step.";
const JUST_CHECKS_BY_TURN: &str = " The learner asks for just the checks that are due: send just_checks with this turn and pose only what its checks list.";
const TURN_GUIDANCE: &str = " A lesson is active: call turn once for this learner message, before you reply, and read what it returns.";
const TURN_GUIDANCE_AT_START: &str = " A lesson is active: call turn once for each learner message, before you reply, and read what it returns.";
const LESSON_RELOAD: &str = " If the lesson's guidance, which the first turn result of this conversation returned, is no longer in the conversation, as after a compaction, load it with context(action:\"instructions\", host:\"claude\", stage:\"lesson\") before you reply.";
const CLAUDE_RELOAD_GUIDANCE: &str = " After a new conversation or compaction, Read .magnesium/INSTRUCTIONS.md and load the current stage's instructions first.";
const CLAUDE_START_GUIDANCE: &str = " Magnesium is on in this session and no lesson is open here: when the learner wants to study, start or resume one as the instructions say. For practice papers for an exam, the learner types /magnesium:papers.";
const NATIVE_TICKET_FALLBACK: &str =
    " Native ticket unavailable; use labeled model-reported fallback.";
const CLAUDE_WINDOW_REPLY_GUIDANCE: &str = " This conversation is in the Magnesium study window: record the answer's observation and attempt, then send the reply as the text of Magnesium's reply tool, then send any memory edit or checkpoint due in one learning_step (set save_after on the reply). Write no other text. Teach exactly as you would in a terminal.";
const CLAUDE_NEW_LEARNER_GUIDANCE: &str = " No learning session is recorded in this study folder, and no study folder on this machine has greeted the learner yet, so they are probably new to Magnesium: when it fits, tell them \"New here? Type /magnesium:help.\"";
pub(crate) fn host_user_prompt_submit(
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
    let store = open_store(&workspace)?;
    let key = match (turn, ordinal) {
        (Some(t), None) => host.stored_turn_id(t)?,
        (None, Some(n)) => host.stored_ordinal_turn_id(n),
        _ => return Err("unavailable_capture: ambiguous current turn".into()),
    };
    let event = crate::learner::RawEvent {
        external_event_key: native_capture::event_key(&key),
        speaker: crate::learner::Speaker::Learner,
        kind: "message".into(),
        text: native_capture::learner_text(&context, text).into_owned(),
        metadata: Some(crate::learner::EventMetadata {
            intent: native_capture::intent(&context, text),
            ..Default::default()
        }),
        occurred_at_ms: None,
    };
    let (_, active) = store.binding(&context).map_err(|e| e.to_string())?;
    let by_turn = !crate::mcp::catalog::window_surface()
        && crate::record::thread_uses_turn(&workspace, &context);
    let mut sitting_begins = false;
    if let Ok(mut sittings) = crate::sittings::Sittings::open(&workspace) {
        let now = crate::sittings::now_ms();
        sitting_begins = sittings
            .note_learner_message(&workspace, now)
            .unwrap_or(false);
        let _ = sittings.reopen();
        if !by_turn && crate::just_checks::asked_in_words(text) {
            let _ = sittings.ask_checks_only(&workspace, Some(&context.host_thread_id), now);
        }
    }
    let map = sitting_begins
        .then(|| crate::course_map::notice_clause(&workspace))
        .flatten();
    let mut sitting = if by_turn {
        None
    } else {
        crate::sittings::notice_clause(&workspace, Some(&context.host_thread_id))
    };
    if !by_turn && let Some(map) = &map {
        sitting = Some(sitting.unwrap_or_default() + map);
    }
    if !active {
        match native_capture::issue(
            &workspace,
            &context,
            &key,
            text,
            crate::learner::store::now_ms(),
        ) {
            Ok(ticket) => {
                let unbound:i64=store.conn.query_row("SELECT count(*) FROM learning_events WHERE session_id IS NULL AND processing='pending'",[],|r|r.get(0)).map_err(|e|e.to_string())?;
                let mut notice = native_ticket_notice(&ticket, unbound);
                notice.push_str(CLAUDE_START_GUIDANCE);
                if let Some(sitting) = sitting.as_deref()
                    && notice.len() + sitting.len()
                        <= NoticeHook::UserPromptSubmit.additional_context_limit()
                {
                    notice.push_str(sitting);
                }
                return Ok(Some(notice));
            }
            Err(_) => {
                return Ok(Some(hook_notice(
                    &workspace,
                    &store,
                    &context,
                    None,
                    NoticeHook::UserPromptSubmit,
                    sitting.as_deref(),
                    Some(NATIVE_TICKET_FALLBACK),
                )?));
            }
        }
    }
    native_capture::invalidate(&workspace, &context)?;
    let ids = if active {
        store
            .capture(&context, &[event], "host_observed", false)
            .map_err(|e| e.to_string())?
    } else {
        vec![]
    };
    if by_turn && active {
        let checks_only = crate::just_checks::asked_in_words(text);
        let mut clauses: Vec<String> = checks_only
            .then(|| JUST_CHECKS_BY_TURN.to_owned())
            .into_iter()
            .collect();
        clauses.extend(crate::record::turn_facts(
            &workspace,
            &context,
            crate::learner::store::now_ms(),
            checks_only,
        ));
        clauses.extend(map);
        return Ok(Some(turn_notice(NoticeHook::UserPromptSubmit, clauses)));
    }
    Ok(Some(hook_notice(
        &workspace,
        &store,
        &context,
        ids.first().map(String::as_str),
        NoticeHook::UserPromptSubmit,
        sitting.as_deref(),
        None,
    )?))
}
fn turn_notice(hook: NoticeHook, clauses: Vec<String>) -> String {
    let limit = hook.additional_context_limit();
    let mut notice = String::from("Magnesium.");
    match hook {
        NoticeHook::UserPromptSubmit => notice.push_str(TURN_GUIDANCE),
        NoticeHook::SessionStart { .. } => {
            notice.push_str(TURN_GUIDANCE_AT_START);
            notice.push_str(LESSON_RELOAD);
        }
    }
    for clause in clauses {
        if notice.len() + clause.len() <= limit {
            notice.push_str(&clause);
        }
    }
    notice
}
fn native_ticket_notice(ticket: &str, unbound: i64) -> String {
    let count = if unbound > 9999 {
        "9999+".to_owned()
    } else {
        unbound.to_string()
    };
    let recovery = if unbound > 0 {
        "; context.pending_work unbound_only:true"
    } else {
        ""
    };
    let notice = format!(
        "learner-model/v2 native_capture.ticket={ticket}; {}:exact text; compaction:context.prepare; unbound:{count}{recovery}.",
        crate::learner::SessionEdit::CAPTURE_OPERATIONS.join("/")
    );
    debug_assert!(notice.len() <= 512);
    notice
}

const REPLY_KEY_PREFIX: &str = "reply:";
pub(crate) fn reply_key(learner_key: &str, nth: usize) -> String {
    if nth <= 1 {
        format!("{REPLY_KEY_PREFIX}{learner_key}")
    } else {
        format!("{REPLY_KEY_PREFIX}{learner_key}#{nth}")
    }
}
pub(crate) fn answered_key(reply_key: &str) -> String {
    match reply_key.strip_prefix(REPLY_KEY_PREFIX) {
        Some(rest) => rest.split('#').next().unwrap_or(rest).to_owned(),
        None => native_capture::event_key(reply_key),
    }
}
fn latest_learner_key(
    store: &crate::learner::LearnerStore,
    host: &crate::learner::HostContext,
) -> Result<Option<String>, String> {
    store
        .conn
        .query_row(
            "SELECT external_event_key FROM learning_events WHERE host_kind=?1 AND host_thread_id=?2 AND origin='host_observed' AND speaker='learner' AND kind='message' ORDER BY event_no DESC LIMIT 1",
            rusqlite::params![host.host_kind, host.host_thread_id],
            |r| r.get(0),
        )
        .map(Some)
        .or_else(|e| match e {
            rusqlite::Error::QueryReturnedNoRows => Ok(None),
            e => Err(e.to_string()),
        })
}
pub(crate) fn replied_this_turn(cwd: &Path, host: &HostIdentity) -> Result<bool, String> {
    let Some(workspace) = Workspace::discover(cwd).map_err(|e| e.to_string())? else {
        return Ok(false);
    };
    check_workspace_binding(&workspace)?;
    let store = open_store(&workspace)?;
    let context = host_context(host);
    match latest_learner_key(&store, &context)? {
        Some(key) => Ok(!tool_replies(&store, &context, &key)?.is_empty()),
        None => Ok(false),
    }
}
pub(crate) fn refused_save_after_reply(cwd: &Path, host: &HostIdentity) -> Result<bool, String> {
    let Some(workspace) = Workspace::discover(cwd).map_err(|e| e.to_string())? else {
        return Ok(true);
    };
    check_workspace_binding(&workspace)?;
    let store = open_store(&workspace)?;
    let context = host_context(host);
    let Some(key) = latest_learner_key(&store, &context)? else {
        return Ok(true);
    };
    let dir = workspace
        .private_dir(Path::new("cache/refused-saves"))
        .map_err(|e| e.to_string())?;
    let path = dir.join(sha256_hex(context.host_thread_id.as_bytes()));
    if std::fs::read_to_string(&path).is_ok_and(|noted| noted == key) {
        let _ = std::fs::remove_file(&path);
        return Ok(true);
    }
    crate::workspace::write_private_atomic(&path, key.as_bytes()).map_err(|e| e.to_string())?;
    Ok(false)
}
fn tool_replies(
    store: &crate::learner::LearnerStore,
    host: &crate::learner::HostContext,
    learner_key: &str,
) -> Result<Vec<String>, String> {
    let first = reply_key(learner_key, 1);
    let mut statement = store
        .conn
        .prepare("SELECT text FROM learning_events WHERE host_kind=?1 AND host_thread_id=?2 AND speaker='tutor' AND kind='delivery' AND (external_event_key=?3 OR substr(external_event_key,1,length(?3)+1)=?3||'#') ORDER BY event_no")
        .map_err(|e| e.to_string())?;
    statement
        .query_map(
            rusqlite::params![host.host_kind, host.host_thread_id, first],
            |r| r.get::<_, String>(0),
        )
        .map_err(|e| e.to_string())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| e.to_string())
}
pub(crate) fn host_reply(
    cwd: &Path,
    host: &crate::learner::HostContext,
    text: &str,
) -> Result<Option<String>, String> {
    if text.trim().is_empty() {
        return Err("reply text is empty: put the whole reply in text".into());
    }
    crate::learner::limits::text("text", text, crate::learner::limits::EVENT_BYTES)
        .map_err(|e| e.to_string())?;
    let Some(workspace) = Workspace::discover(cwd).map_err(|e| e.to_string())? else {
        return Ok(None);
    };
    check_workspace_binding(&workspace)?;
    if let Ok(Some(mut sittings)) = crate::sittings::Sittings::open_existing(&workspace) {
        let _ = sittings.note_reply(text);
    }
    let store = open_store(&workspace)?;
    let (_, active) = store.binding(host).map_err(|e| e.to_string())?;
    if !active {
        return Ok(None);
    }
    let learner_key = latest_learner_key(&store, host)?;
    let key = match learner_key {
        Some(learner_key) => {
            let earlier = tool_replies(&store, host, &learner_key)?;
            if earlier.iter().any(|said| said == text) {
                return Ok(None);
            }
            reply_key(&learner_key, earlier.len() + 1)
        }
        None => format!(
            "{REPLY_KEY_PREFIX}unpaired:{}",
            crate::learner::store::new_id("r").map_err(|e| e.to_string())?
        ),
    };
    let event = crate::learner::RawEvent {
        external_event_key: key,
        speaker: crate::learner::Speaker::Tutor,
        kind: "delivery".into(),
        text: text.into(),
        metadata: Some(crate::learner::EventMetadata {
            delivery: Some(crate::learner::Delivery::Observed),
            ..Default::default()
        }),
        occurred_at_ms: None,
    };
    let ids = store
        .capture(host, &[event], "host_observed", false)
        .map_err(|e| e.to_string())?;
    Ok(ids.into_iter().next())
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
    let context = host_context(host);
    {
        let store = open_store(&workspace)?;
        let sent = tool_replies(&store, &context, &native_capture::event_key(turn))?;
        let said = text.trim();
        if !sent.is_empty() && (said.is_empty() || sent.iter().any(|reply| reply.contains(said))) {
            return Ok(());
        }
    }
    if let Ok(Some(mut sittings)) = crate::sittings::Sittings::open_existing(&workspace) {
        let _ = sittings.note_reply(text);
    }
    let store = open_store(&workspace)?;
    let event = crate::learner::RawEvent {
        external_event_key: turn.into(),
        speaker: crate::learner::Speaker::Tutor,
        kind: "delivery".into(),
        text: text.into(),
        metadata: Some(crate::learner::EventMetadata {
            delivery: Some(crate::learner::Delivery::Observed),
            ..Default::default()
        }),
        occurred_at_ms: None,
    };
    let (_, active) = store.binding(&context).map_err(|e| e.to_string())?;
    if active {
        let ids = store
            .capture(&context, &[event], "host_observed", false)
            .map_err(|e| e.to_string())?;
        if !crate::mcp::catalog::window_surface()
            && let Some(id) = ids.first()
        {
            crate::record::link_reply(&workspace, &context, id)?;
        }
    }
    Ok(())
}
const LESSON_COMMANDS: [&str; 3] = ["/magnesium:learn", "/magnesium:papers", "/magnesium:checks"];
pub(crate) fn open_terminal_lesson(
    cwd: &Path,
    host: &HostIdentity,
    prompt: &str,
) -> Result<(), String> {
    let Some(workspace) = Workspace::discover(cwd).map_err(|e| e.to_string())? else {
        return Ok(());
    };
    check_workspace_binding(&workspace)?;
    let context = host_context(host);
    let typed = prompt.trim_start();
    let opens = LESSON_COMMANDS.iter().any(|command| {
        typed
            .strip_prefix(command)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(char::is_whitespace))
    });
    if !opens && !crate::record::thread_uses_turn(&workspace, &context) {
        return Ok(());
    }
    let store = open_store(&workspace)?;
    crate::record::open_lesson(&workspace, &store, &context)
}
pub(crate) fn start_with_ticket(
    workspace: &Workspace,
    host: &crate::learner::HostContext,
    store: &crate::learner::LearnerStore,
    request_id: &str,
    ticket: &str,
    text: &str,
) -> Result<Vec<String>, String> {
    let request = serde_json::json!({
        "schema": crate::learner::SCHEMA,
        "action": "update",
        "request_id": request_id,
        "session": {"operation": "start", "client_ref": "lesson", "goal": "Lesson"},
        "native_capture": {"ticket": ticket, "text": text},
    });
    let result = update(workspace, host, store, request)?;
    if let Some(error) = result.get("error") {
        return Err(error.to_string());
    }
    Ok(result["captured_event_ids"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|id| id.as_str().map(str::to_owned))
        .collect())
}

#[cfg(test)]
mod native_capture_tests;
#[cfg(test)]
mod tests;

#[cfg(test)]
mod reply_check_tests;
