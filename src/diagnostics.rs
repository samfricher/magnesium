use crate::workspace::{Workspace, reject_symlink_components, write_private_atomic};
use serde_json::{Value, json};
use std::process::ExitCode;
#[derive(Clone, Copy, Debug)]
pub(crate) enum HookFailure {
    AdapterCompatibility,
    InputReadDecode,
    WorkspaceDiscovery,
    InputValidation,
    HookProcessing,
    OutputSerialization,
}
pub(crate) fn record_hook_error(workspace: &Workspace, event: &str, failure: HookFailure) {
    let path = workspace
        .control()
        .join("diagnostics/latest-hook-error.json");
    if reject_symlink_components(&path, workspace.control()).is_err() {
        return;
    }
    let event = match event {
        "SessionStart" | "UserPromptSubmit" | "Stop" | "SessionEnd" => event,
        _ => "hook",
    };
    let value = json!({"event":event,"failure":format!("{failure:?}"),"at_ms":chrono::Utc::now().timestamp_millis()});
    if let Ok(bytes) = serde_json::to_vec(&value) {
        let _ = write_private_atomic(&path, &bytes);
    }
}
pub(crate) fn latest_hook_failure(workspace: &Workspace) -> Value {
    let path = workspace
        .control()
        .join("diagnostics/latest-hook-error.json");
    if reject_symlink_components(&path, workspace.control()).is_err() {
        return Value::Null;
    }
    let Ok(metadata) = std::fs::symlink_metadata(&path) else {
        return Value::Null;
    };
    if !metadata.is_file() || metadata.len() > 4096 {
        return Value::Null;
    }
    let Ok(bytes) = std::fs::read(&path) else {
        return Value::Null;
    };
    let Ok(value) = serde_json::from_slice::<Value>(&bytes) else {
        return Value::Null;
    };
    let Some(object) = value.as_object() else {
        return Value::Null;
    };
    if object.len() != 3
        || ![
            "SessionStart",
            "UserPromptSubmit",
            "Stop",
            "SessionEnd",
            "hook",
        ]
        .contains(&value["event"].as_str().unwrap_or(""))
        || ![
            "AdapterCompatibility",
            "InputReadDecode",
            "WorkspaceDiscovery",
            "InputValidation",
            "HookProcessing",
            "OutputSerialization",
        ]
        .contains(&value["failure"].as_str().unwrap_or(""))
        || value["at_ms"].as_i64().is_none()
    {
        return Value::Null;
    }
    value
}
pub(crate) fn inspect(workspace: &Workspace) -> Result<Value, String> {
    let id = workspace.id().map_err(|e| e.to_string())?;
    let record = crate::record::info(workspace)?;
    let instructions = match crate::workspace::instruction_bundle::installed_identity(
        workspace.control(),
    ) {
        Ok(identity) => {
            json!({"status":"current", "bundle_version":identity.version, "bundle_hash":identity.hash, "policy_status":identity.status})
        }
        Err(detail) => json!({"status":"unavailable", "detail":detail}),
    };
    Ok(json!({
        "active": true,
        "instructions": instructions,
        "schema": crate::record::SCHEMA,
        "workspace_id": id,
        "workspace_path": workspace.root().to_string_lossy(),
        "runtime_version": env!("CARGO_PKG_VERSION"),
        "record": record,
        "last_hook_error": latest_hook_failure(workspace),
    }))
}
pub(crate) fn print_info(as_json: bool) -> ExitCode {
    let result = (|| {
        let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
        match Workspace::discover(&cwd).map_err(|e| e.to_string())? {
            Some(w) => inspect(&w),
            None => Ok(
                json!({"active":false,"reason":"workspace_not_initialized","schema":crate::record::SCHEMA}),
            ),
        }
    })();
    match result {
        Ok(value) => {
            if as_json {
                println!("{value}")
            } else {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&value).unwrap_or_default()
                )
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("magnesium: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_hook_event_is_named_in_the_latest_failure() {
        let root = std::env::temp_dir().join(crate::ids::new_id("diagnostics-test").unwrap());
        let control = root.join(crate::workspace::CONTROL_DIR);
        std::fs::create_dir_all(&control).unwrap();
        std::fs::write(
            control.join("config.toml"),
            "schema_version = 1\nworkspace_id = \"diagnostics-test\"\n",
        )
        .unwrap();
        let workspace = Workspace::discover(&root).unwrap().unwrap();
        for event in ["SessionStart", "UserPromptSubmit", "Stop", "SessionEnd"] {
            record_hook_error(&workspace, event, HookFailure::HookProcessing);
            let latest = latest_hook_failure(&workspace);
            assert_eq!(latest["event"], event, "{latest}");
            assert_eq!(latest["failure"], "HookProcessing", "{latest}");
        }
        record_hook_error(&workspace, "Unknown", HookFailure::HookProcessing);
        assert_eq!(latest_hook_failure(&workspace)["event"], "hook");
        std::fs::remove_dir_all(root).unwrap();
    }
}
