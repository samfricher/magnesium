use std::io::{self, Read};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::adapter::{self, HostIdentity, HostKind, InvocationIdentity};
use crate::diagnostics::{HookFailure, record_hook_error};
use crate::workspace::Workspace;

const MAX_HOOK_INPUT_BYTES: u64 = 4 * 1024 * 1024;

pub(crate) const RETIRED_EVENTS: [&str; 3] = ["pre-compact", "post-compact", "post-tool-use"];

const FROM_CLAUDE_CODE: &str = "Magnesium: Claude Code sent this prompt, not the learner. It is not a learner message, and Magnesium recorded nothing for it.";

#[derive(Clone, Copy, Debug)]
enum HookEvent {
    SessionStart,
    UserPromptSubmit,
    Stop,
    SessionEnd,
}

impl HookEvent {
    fn from_command(value: &str) -> Option<Self> {
        match value {
            "session-start" => Some(Self::SessionStart),
            "user-prompt-submit" => Some(Self::UserPromptSubmit),
            "stop" => Some(Self::Stop),
            "session-end" => Some(Self::SessionEnd),
            _ => None,
        }
    }

    const fn waits_for_locks(self) -> Duration {
        match self {
            Self::SessionEnd => Duration::from_secs(1),
            _ => Duration::from_secs(5),
        }
    }

    const fn name(self) -> &'static str {
        match self {
            Self::SessionStart => "SessionStart",
            Self::UserPromptSubmit => "UserPromptSubmit",
            Self::Stop => "Stop",
            Self::SessionEnd => "SessionEnd",
        }
    }
}

#[derive(Debug, Deserialize)]
struct HookInput {
    session_id: String,
    transcript_path: Option<PathBuf>,
    cwd: PathBuf,
    hook_event_name: String,
    model: Option<String>,
    permission_mode: Option<String>,
    prompt_id: Option<String>,
    prompt: Option<String>,
    source: Option<String>,
    reason: Option<String>,
    stop_hook_active: Option<bool>,
    last_assistant_message: Option<String>,
}

fn host_kind(flag: Option<&str>) -> Result<HostKind, String> {
    let flag = flag.ok_or("unavailable_capture: the hook command names no host kind")?;
    HostKind::parse(flag).map_err(|detail| format!("unavailable_capture: {detail}"))
}

pub(crate) fn run(
    command_event: &str,
    plugin_version: Option<String>,
    protocol_version: Option<String>,
    host_kind_flag: Option<String>,
) -> ExitCode {
    if RETIRED_EVENTS.contains(&command_event) {
        return ExitCode::SUCCESS;
    }
    let event = HookEvent::from_command(command_event).expect("clap validates hook events");
    crate::locks::wait_at_most(event.waits_for_locks());
    let current_workspace = std::env::current_dir()
        .ok()
        .and_then(|cwd| Workspace::discover(&cwd).ok().flatten());

    if adapter::validate(&InvocationIdentity {
        plugin_version,
        protocol_version,
    })
    .is_err()
    {
        record_if_active(
            current_workspace.as_ref(),
            event,
            HookFailure::AdapterCompatibility,
        );
        return ExitCode::SUCCESS;
    }

    let input = match read_input() {
        Ok(input) => input,
        Err(_) => {
            record_if_active(
                current_workspace.as_ref(),
                event,
                HookFailure::InputReadDecode,
            );
            return ExitCode::SUCCESS;
        }
    };
    let kind = match host_kind(host_kind_flag.as_deref()) {
        Ok(kind) => kind,
        Err(_) => {
            record_if_active(
                current_workspace.as_ref(),
                event,
                HookFailure::InputValidation,
            );
            return ExitCode::SUCCESS;
        }
    };
    let workspace = match Workspace::discover(&input.cwd) {
        Ok(workspace) => workspace,
        Err(_) => {
            record_if_active(
                current_workspace.as_ref(),
                event,
                HookFailure::WorkspaceDiscovery,
            );
            return ExitCode::SUCCESS;
        }
    };

    if validate_input(event, &input).is_err() {
        record_if_active(workspace.as_ref(), event, HookFailure::InputValidation);
        return ExitCode::SUCCESS;
    }

    let output = match &workspace {
        Some(workspace) => match handle(event, &input, kind, workspace) {
            Ok(output) => output,
            Err(_) => {
                record_hook_error(workspace, event.name(), HookFailure::HookProcessing);
                return ExitCode::SUCCESS;
            }
        },
        None => None,
    };

    if let Some(output) = output
        && serde_json::to_writer(io::stdout().lock(), &output).is_err()
    {
        record_if_active(workspace.as_ref(), event, HookFailure::OutputSerialization);
    }
    ExitCode::SUCCESS
}

fn read_input() -> Result<HookInput, String> {
    read_bounded_input(io::stdin())
}

fn read_bounded_input(input: impl Read) -> Result<HookInput, String> {
    let mut bytes = Vec::new();
    input
        .take(MAX_HOOK_INPUT_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("could not read hook input: {error}"))?;
    if bytes.len() as u64 > MAX_HOOK_INPUT_BYTES {
        return Err(format!(
            "hook input exceeds the {MAX_HOOK_INPUT_BYTES}-byte limit"
        ));
    }
    serde_json::from_slice(&bytes).map_err(|error| format!("invalid hook JSON: {error}"))
}

fn validate_input(event: HookEvent, input: &HookInput) -> Result<(), String> {
    if input.hook_event_name != event.name() {
        return Err("hook_event_name does not match the invoked handler".to_owned());
    }
    validate_identifier("session_id", &input.session_id)?;

    let _unpersisted_documented_fields = (&input.model, &input.permission_mode);

    match event {
        HookEvent::SessionStart => validate_choice(
            "source",
            input.source.as_deref(),
            &["startup", "resume", "clear", "compact"],
        ),
        HookEvent::UserPromptSubmit => {
            validate_turn_for(input, true)?;
            input
                .prompt
                .as_ref()
                .ok_or_else(|| "UserPromptSubmit is missing prompt".to_owned())?;
            Ok(())
        }
        HookEvent::Stop => {
            validate_turn_for(input, false)?;
            input
                .stop_hook_active
                .ok_or_else(|| "Stop is missing stop_hook_active".to_owned())?;
            Ok(())
        }
        HookEvent::SessionEnd => validate_choice(
            "reason",
            input.reason.as_deref(),
            &["other", "clear", "resume"],
        ),
    }
}

fn validate_turn_for(input: &HookInput, allocatable: bool) -> Result<(), String> {
    match input.prompt_id.as_deref() {
        Some(prompt_id) => validate_turn_identifier(prompt_id),
        None if allocatable => Ok(()),
        None => Err("turn-scoped hook is missing prompt_id".to_owned()),
    }
}

fn validate_turn_identifier(value: &str) -> Result<(), String> {
    if value.is_empty()
        || value.len() > crate::adapter::MAX_TURN_ID_BYTES
        || value.chars().any(char::is_control)
    {
        return Err(format!(
            "prompt_id must contain 1-{} bytes without control characters",
            crate::adapter::MAX_TURN_ID_BYTES
        ));
    }
    Ok(())
}

fn validate_identifier(field: &str, value: &str) -> Result<(), String> {
    if value.is_empty() || value.len() > 512 || value.chars().any(char::is_control) {
        return Err(format!(
            "{field} must contain 1-512 characters without control characters"
        ));
    }
    Ok(())
}

fn validate_choice(field: &str, value: Option<&str>, choices: &[&str]) -> Result<(), String> {
    let value = value.ok_or_else(|| format!("hook input is missing {field}"))?;
    if choices.contains(&value) {
        Ok(())
    } else {
        Err(format!("hook input contains an unsupported {field}"))
    }
}

fn handle(
    event: HookEvent,
    input: &HookInput,
    kind: HostKind,
    workspace: &Workspace,
) -> Result<Option<Value>, String> {
    let _once = crate::record::OpenedOnce::begin();
    adapter::check_workspace_binding(workspace)?;
    let host = &HostIdentity::new(kind, &input.session_id)
        .map_err(|detail| format!("unavailable_capture: {detail}"))?
        .in_this_process();
    match event {
        HookEvent::SessionStart => adapter::host::clear_session_ended(workspace, host)?,
        HookEvent::SessionEnd => {
            if matches!(input.reason.as_deref(), Some("clear" | "resume")) {
                adapter::host::mark_session_ended(workspace, host)?;
            }
            return Ok(None);
        }
        _ => {}
    }
    if !adapter::host::session_on(workspace, &host.stored_session_id())? {
        let typed = input
            .prompt
            .as_deref()
            .filter(|_| matches!(event, HookEvent::UserPromptSubmit));
        if !typed.is_some_and(adapter::host::turns_on) {
            return Ok(None);
        }
        adapter::host::turn_on(workspace, &host.stored_session_id())?;
    }
    match event {
        HookEvent::SessionStart => {
            let context = adapter::host_session_start(&input.cwd, host)?;
            Ok(context.map(|c| additional_context(event, c)))
        }
        HookEvent::UserPromptSubmit => {
            let prompt = input.prompt.as_deref().expect("validated prompt");
            if adapter::native_capture::from_claude_code(prompt) {
                return Ok(Some(additional_context(event, FROM_CLAUDE_CODE.to_owned())));
            }
            if let Some(path) = input.transcript_path.as_deref() {
                adapter::host_keep_cut_short(&input.cwd, host, path, input.prompt_id.as_deref())?;
            }
            adapter::open_lesson_on_prompt(&input.cwd, host, prompt)?;
            let context = if input.prompt_id.is_none() {
                let ordinal =
                    adapter::host::allocate_native_ordinal(workspace, &host.stored_session_id())?;
                adapter::host_user_prompt_submit(&input.cwd, host, None, Some(ordinal), prompt)?
            } else {
                adapter::host_user_prompt_submit(
                    &input.cwd,
                    host,
                    input.prompt_id.as_deref(),
                    None,
                    prompt,
                )?
            };
            Ok(context.map(|c| additional_context(event, c)))
        }
        HookEvent::Stop => {
            let native = input
                .prompt_id
                .as_deref()
                .ok_or("turn-scoped hook is missing prompt_id")?;
            let stored_turn = host
                .stored_turn_id(native)
                .map_err(|detail| format!("unavailable_capture: {detail}"))?;
            adapter::host_response_stop_with_delivery(
                &input.cwd,
                host,
                &stored_turn,
                input.last_assistant_message.as_deref(),
            )?;
            if let Some(earlier) = input.transcript_path.as_deref().and_then(|path| {
                crate::asides::said_before(path, native, input.last_assistant_message.as_deref())
            }) {
                adapter::host_keep_aside(&input.cwd, host, &stored_turn, &earlier)?;
            }
            let closing = crate::closing::stop_hook_lines(workspace, &host.stored_session_id());
            Ok(Some(closing.map_or_else(
                || json!({}),
                |lines| json!({"systemMessage": lines}),
            )))
        }
        HookEvent::SessionEnd => Ok(None),
    }
}

fn additional_context(event: HookEvent, context: String) -> Value {
    debug_assert!(matches!(
        event,
        HookEvent::SessionStart | HookEvent::UserPromptSubmit
    ));
    json!({
        "hookSpecificOutput": {
            "hookEventName": event.name(),
            "additionalContext": context,
        }
    })
}

fn record_if_active(workspace: Option<&Workspace>, event: HookEvent, failure: HookFailure) {
    if let Some(workspace) = workspace {
        record_hook_error(workspace, event.name(), failure);
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use std::time::Duration;

    use serde_json::{Value, json};

    use super::{
        HookEvent, HostKind, MAX_HOOK_INPUT_BYTES, handle, read_bounded_input,
        validate_turn_identifier,
    };
    use crate::record::store::OPENINGS;
    use crate::workspace::Workspace;

    const EVENTS: [(HookEvent, &str); 4] = [
        (HookEvent::SessionStart, r#"{"source": "startup"}"#),
        (
            HookEvent::UserPromptSubmit,
            r#"{"prompt_id": "p1", "prompt": "/magnesium:learn quadratics"}"#,
        ),
        (
            HookEvent::Stop,
            r#"{"prompt_id": "p1", "stop_hook_active": false, "last_assistant_message": "Solve it."}"#,
        ),
        (HookEvent::SessionEnd, r#"{"reason": "clear"}"#),
    ];

    #[test]
    fn a_hook_opens_the_record_once_however_much_it_reads_and_writes() {
        let root = std::env::temp_dir().join(crate::ids::new_id("hook-once").unwrap());
        let control = root.join(crate::workspace::CONTROL_DIR);
        std::fs::create_dir_all(&control).unwrap();
        std::fs::write(
            control.join("config.toml"),
            "schema_version = 1\nworkspace_id = \"hook-once\"\n",
        )
        .unwrap();
        let workspace = Workspace::discover(&root).unwrap().unwrap();
        drop(crate::record::store::open(&workspace).unwrap());
        for openings in [[0, 1, 1, 0], [1, 1, 1, 0]] {
            for ((event, fields), openings) in EVENTS.into_iter().zip(openings) {
                let mut input: Value = serde_json::from_str(fields).unwrap();
                input["session_id"] = json!("conversation");
                input["cwd"] = json!(root);
                input["hook_event_name"] = json!(event.name());
                let input = serde_json::from_value(input).unwrap();
                OPENINGS.set(0);
                handle(event, &input, HostKind::Claude, &workspace).unwrap();
                assert_eq!(OPENINGS.get(), openings, "{event:?}");
            }
        }
        let kept: i64 = crate::record::store::open(&workspace)
            .unwrap()
            .query_row("SELECT count(*) FROM messages", [], |r| r.get(0))
            .unwrap();
        assert_eq!(kept, 2);
        OPENINGS.set(0);
        for _ in 0..2 {
            drop(crate::record::store::open(&workspace).unwrap());
        }
        assert_eq!(OPENINGS.get(), 2, "nothing stays open after a hook");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_hook_stops_waiting_for_a_lock_well_before_its_host_stops_it() {
        let hooks: Value =
            serde_json::from_str(include_str!("../claude-plugin/hooks/hooks.json")).unwrap();
        for (event, _) in EVENTS {
            let limit = hooks["hooks"][event.name()][0]["hooks"][0]["timeout"]
                .as_u64()
                .unwrap();
            assert!(
                event.waits_for_locks() * 2 <= Duration::from_secs(limit),
                "{event:?}"
            );
        }
    }

    #[test]
    fn hook_input_accepts_exact_limit_and_rejects_one_byte_over() {
        let prefix =
            br#"{"session_id":"fixture","cwd":"/tmp","hook_event_name":"UserPromptSubmit"}"#;
        let mut exact = prefix.to_vec();
        exact.resize(MAX_HOOK_INPUT_BYTES as usize, b' ');
        assert!(read_bounded_input(Cursor::new(exact)).is_ok());

        let mut oversized = prefix.to_vec();
        oversized.resize(MAX_HOOK_INPUT_BYTES as usize + 1, b' ');
        let error = read_bounded_input(Cursor::new(oversized)).expect_err("oversized hook input");
        assert!(error.contains("exceeds the 4194304-byte limit"));
    }

    #[test]
    fn turn_identifier_bound_matches_context_assembly_limit() {
        assert!(validate_turn_identifier(&"t".repeat(256)).is_ok());
        assert!(validate_turn_identifier(&"t".repeat(257)).is_err());
    }
}
