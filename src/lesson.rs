use std::process::ExitCode;

use serde_json::json;

use crate::adapter::host::HostIdentity;

pub(crate) fn thread_of(conversation: &str) -> Result<String, String> {
    HostIdentity::new(conversation)
        .map(|host| crate::record::thread_key(&host.context()))
        .map_err(|error| format!("not a conversation id: {error}"))
}

pub(crate) fn print_lesson(conversation: Option<&str>) -> ExitCode {
    crate::record::by_hand(|workspace, _| {
        let thread = conversation.map(thread_of).transpose()?;
        let lesson = crate::record::lesson_value(workspace, thread.as_deref())?;
        Ok(json!({"lesson": lesson}))
    })
}
