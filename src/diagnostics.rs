use std::process::ExitCode;

use serde_json::{Value, json};

use crate::workspace::{Workspace, write_private_atomic};

const LATEST_HOOK_ERROR: &str = "diagnostics/latest-hook-error.json";

pub(crate) fn record_hook_error(workspace: &Workspace, event: &str, failure: &str) {
    let error = json!({"event": event, "failure": failure, "at_ms": crate::study_day::now_ms()});
    if let Ok(path) = workspace.private_file(LATEST_HOOK_ERROR) {
        let _ = write_private_atomic(&path, error.to_string().as_bytes());
    }
}

fn latest_hook_error(workspace: &Workspace) -> Value {
    workspace
        .private_file(LATEST_HOOK_ERROR)
        .and_then(std::fs::read)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn info_here() -> Result<Value, String> {
    let Some(workspace) = Workspace::here()? else {
        return Ok(json!({
            "active": false,
            "reason": "workspace_not_initialized",
            "schema": crate::record::SCHEMA,
        }));
    };
    Ok(json!({
        "active": true,
        "schema": crate::record::SCHEMA,
        "workspace_id": workspace.id().map_err(|error| error.to_string())?,
        "workspace_path": workspace.root().to_string_lossy(),
        "runtime_version": env!("CARGO_PKG_VERSION"),
        "record": crate::record::info(&workspace)?,
        "last_hook_error": latest_hook_error(&workspace),
    }))
}

pub(crate) fn print_info(on_one_line: bool) -> ExitCode {
    let found = info_here();
    match found {
        Ok(value) if on_one_line => {
            println!("{value}");
            ExitCode::SUCCESS
        }
        found => crate::cli::show(found, true, |_| String::new()),
    }
}
