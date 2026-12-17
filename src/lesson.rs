use std::process::ExitCode;

use serde_json::{Value, json};

use crate::adapter::host::HostIdentity;
use crate::workspace::Workspace;

fn lesson(workspace: &Workspace, conversation: Option<&str>) -> Result<Option<Value>, String> {
    let thread = conversation
        .map(|native| {
            HostIdentity::claude(native)
                .map(|host| crate::record::thread_key(&crate::adapter::host_context(&host)))
                .map_err(|e| format!("not a conversation id: {e}"))
        })
        .transpose()?;
    crate::record::lesson_value(workspace, thread.as_deref())
}

fn render(lesson: Option<&Value>) -> String {
    let Some(lesson) = lesson else {
        return "No lesson yet.\n".into();
    };
    let mut text = lesson["goal"].as_str().unwrap_or("").to_owned();
    if let Some(day) = lesson["last_day"].as_str() {
        text.push_str(&format!("\n    Last studied {day}."));
    }
    text.push('\n');
    match lesson["open_task"]["text"].as_str() {
        Some(task) => text.push_str(&format!("Open task:\n{}\n", task.trim())),
        None => text.push_str("No task open.\n"),
    }
    text
}

pub(crate) fn print_lesson(conversation: Option<&str>, as_json: bool) -> ExitCode {
    let found = std::env::current_dir()
        .map_err(|e| e.to_string())
        .and_then(|cwd| Workspace::discover(&cwd).map_err(|e| e.to_string()));
    let workspace = match found {
        Ok(Some(workspace)) => workspace,
        Ok(None) => {
            eprintln!("magnesium: this folder is not a Magnesium study folder");
            return ExitCode::FAILURE;
        }
        Err(error) => {
            eprintln!("magnesium: {error}");
            return ExitCode::FAILURE;
        }
    };
    match lesson(&workspace, conversation) {
        Ok(value) => {
            if as_json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "lesson": value })).unwrap_or_default()
                );
            } else {
                print!("{}", render(value.as_ref()));
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("magnesium: {error}");
            ExitCode::FAILURE
        }
    }
}
