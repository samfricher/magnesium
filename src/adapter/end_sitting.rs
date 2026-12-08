use serde_json::{Value, json};

use crate::learner::HostContext;
use crate::workspace::Workspace;

pub(crate) const END_ACTION: &str = "end_sitting";

pub(crate) const END_GUIDANCE: &str = " When the learner says they are stopping for now, send learning_step {\"schema\":\"learner-model/v2\",\"action\":\"end_sitting\"} before your reply, and set no task.";

#[allow(dead_code)]
#[derive(serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[schemars(
    description = "`learning_step` `{\"schema\":\"learner-model/v2\",\"action\":\"end_sitting\"}`."
)]
#[serde(deny_unknown_fields)]
pub(crate) struct EndSittingRequest {
    pub schema: crate::learner::SchemaVersion,
    pub action: EndSittingTag,
}

#[derive(serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
pub(crate) enum EndSittingTag {
    #[serde(rename = "end_sitting")]
    EndSitting,
}

pub(crate) fn is_end_request(request: &Value) -> bool {
    request.get("action").and_then(Value::as_str) == Some(END_ACTION)
}

pub(crate) fn end_from_tool(
    cwd: &std::path::Path,
    caller: Option<&HostContext>,
) -> Result<Value, String> {
    let workspace = match Workspace::discover(cwd) {
        Ok(Some(workspace)) => workspace,
        _ => {
            return Ok(
                json!({"error": {"code": "workspace_not_initialized", "message": "No Magnesium study folder here."}}),
            );
        }
    };
    if let Err(error) = super::check_workspace_binding(&workspace) {
        return Ok(json!({"error": {"code": "workspace_binding", "message": error}}));
    }
    if let Some(host) = caller {
        super::refuse_changed_conversation(&workspace, host)?;
    }
    let by = caller.map(|host| host.host_thread_id.as_str());
    let now = crate::sittings::now_ms();
    Ok(match crate::closing::end_sitting(&workspace, by, now) {
        Ok((Some(_), shown)) => json!({
            "schema": crate::learner::SCHEMA,
            "action": END_ACTION,
            "sitting_ended": true,
            "closing_shown": shown.is_some(),
            "note": if shown.is_some() {
                "The sitting has ended. Under your reply, Magnesium shows the learner what the record says they earned today and when each skill they answered can count next. Do not say any of it yourself. Set no task and ask no question: close in a line."
            } else {
                "The sitting has ended. The record holds no answer from today that earned a pass or set a next day, so Magnesium shows nothing. Set no task and ask no question: close in a line."
            },
        }),
        Ok((None, _)) => json!({
            "schema": crate::learner::SCHEMA,
            "action": END_ACTION,
            "sitting_ended": false,
            "closing_shown": false,
            "note": "No sitting has begun in this study folder, so there is nothing to end. Set no task and ask no question: close in a line.",
        }),
        Err(error) => json!({"error": {"code": "sittings_unavailable", "message": error}}),
    })
}

#[cfg(test)]
mod tests {
    use super::is_end_request;
    use serde_json::json;

    #[test]
    fn only_an_end_sitting_request_ends_the_sitting() {
        assert!(!is_end_request(
            &json!({"action": "control", "control": "pause"})
        ));
        assert!(is_end_request(
            &json!({"schema": "learner-model/v2", "action": "end_sitting"})
        ));
        assert!(!is_end_request(&json!({"action": "update"})));
    }
}
