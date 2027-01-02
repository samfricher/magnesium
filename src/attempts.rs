use chrono::{Local, TimeZone};
use serde_json::json;
use std::process::ExitCode;

pub(crate) fn local_time(ms: i64) -> String {
    Local
        .timestamp_millis_opt(ms)
        .single()
        .map(|time| time.format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_default()
}

pub(crate) fn print_attempts() -> ExitCode {
    crate::record::by_hand(|workspace, _| {
        Ok(json!({"attempts": crate::record::attempts(workspace)?}))
    })
}
