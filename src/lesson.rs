use std::process::ExitCode;

use serde_json::{Value, json};

use crate::adapter::host::HostIdentity;
use crate::workspace::Workspace;

pub(crate) fn thread_of(conversation: &str) -> Result<String, String> {
    HostIdentity::new(conversation)
        .map(|host| crate::record::thread_key(&host.context()))
        .map_err(|error| format!("not a conversation id: {error}"))
}

fn lesson_here(conversation: Option<&str>) -> Result<Value, String> {
    let workspace = Workspace::needed_here()?;
    let thread = conversation.map(thread_of).transpose()?;
    crate::record::lesson_value(&workspace, thread.as_deref())
        .map(|lesson| json!({"lesson": lesson}))
}

fn render(lesson: &Value) -> String {
    if lesson.is_null() {
        return "No lesson yet.\n".into();
    }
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
    crate::cli::show(lesson_here(conversation), as_json, |value| {
        render(&value["lesson"])
    })
}
