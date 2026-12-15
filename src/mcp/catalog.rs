use rmcp::model::{JsonObject, Tool, ToolAnnotations};
use schemars::JsonSchema;
use serde_json::Value;
use std::sync::Arc;
pub(crate) const CANONICAL_OPERATIONS: [&str; 6] = [
    "context",
    "memory",
    "learning_step",
    "search_sources",
    "sources",
    "course_map",
];
pub(crate) const RECORD_TOOLS: [&str; 3] = ["turn", "record", "compute"];
pub(crate) const UNLISTED: [&str; 2] = ["memory", "learning_step"];
pub(crate) const CALLABLE_OPERATIONS: [&str; 9] = [
    "context",
    "memory",
    "learning_step",
    "search_sources",
    "sources",
    "course_map",
    "turn",
    "record",
    "compute",
];
pub(crate) const SURFACE_ENV: &str = "MAGNESIUM_SURFACE";
pub(crate) fn window_surface() -> bool {
    std::env::var(SURFACE_ENV).is_ok_and(|surface| surface == "window")
}
const GUIDANCE_ENV: &str = "MAGNESIUM_GUIDANCE";
pub(crate) fn guided_by_the_window() -> bool {
    window_surface() && std::env::var(GUIDANCE_ENV).is_ok_and(|place| place == "system")
}
pub(crate) fn tool_definitions() -> Vec<Tool> {
    CANONICAL_OPERATIONS
        .iter()
        .copied()
        .filter(|name| !UNLISTED.contains(name))
        .chain(RECORD_TOOLS)
        .filter_map(tool_for)
        .collect()
}
pub(crate) fn get_tool(name: &str) -> Option<Tool> {
    tool_for(name)
}
fn tool_for(name: &str) -> Option<Tool> {
    let (description, schema) = match name {
        "context" => (
            "Load Magnesium instructions: {\"action\":\"instructions\",\"host\":\"claude\",\"stage\":\"lesson\"|\"window\"|\"window_engine\"|\"planning\"}.".to_owned(),
            generated_schema::<crate::adapter::InstructionRequest>(),
        ),
        "memory" => (
            "Search, browse, read or inspect current learner memories and explicitly historical supporting work. Search is {\"schema\":\"learner-model/v2\",\"action\":\"search\",\"goal\":\"<topic>\",\"original_query\":\"<learner's words>\"}; read is {\"schema\":\"learner-model/v2\",\"action\":\"read\",\"refs\":[{\"kind\":\"current_memory\"|\"observation\"|\"event\",\"id\":\"<id>\"}]}; browse is {\"schema\":\"learner-model/v2\",\"action\":\"browse\"} with an optional topic. The other actions are topics, history, reviews, observations and pending_work. Action reviews pages suggested reviews with current memory and needs_reconsideration notices; accepts memory_id, limit, cursor and max_bytes. A search result can leave state_text out, so read a memory before relying on its description. An empty search does not mean there is no history: rephrase, use the learner's literal words, or browse. Reading never assesses or processes work.".to_owned(),
            generated_schema::<crate::learner::read::MemoryRequest>(),
        ),
        "learning_step" => (
            "Record observations and descriptive memories atomically. Load context instructions operation tool_recipes for complete write examples. Every update carries request_id, an ID you make up that is new to this study folder. A lesson starts with {\"schema\":\"learner-model/v2\",\"action\":\"update\",\"request_id\":\"start-<last 8 characters of the ticket>\",\"session\":{\"operation\":\"start\",\"client_ref\":\"lesson\",\"goal\":\"<the learner's goal>\"},\"native_capture\":{\"ticket\":\"<the ticket in the notice>\",\"text\":\"<the learner's exact message>\"}}. Observations use description and events:[{event_id,role}]. Memory create/revise nests the complete description in record and supplies change_basis separately. Evidence references are objects, never strings. record.current_basis selects 1–8 observations, not the full history. Explicit preferences use self_report. Event dispositions accept only event_id/outcome; image provenance belongs in metadata.attachments/source_refs. A checkpoint requires session:{operation:use,session_id,expected_revision}, or an explicit session.start/resume. Read context.status for the current session revision; preserve the checkpoint when correcting a rejected request. When the learner says they are stopping for now (for today, they have to go, that is enough), send {\"schema\":\"learner-model/v2\",\"action\":\"end_sitting\"} once, before your reply, and follow its note: that reply sets no task. When the learner asks for just the quick checks that are due and nothing else, send {\"schema\":\"learner-model/v2\",\"action\":\"just_checks\"} once, before your reply, and follow its note.".to_owned(),
            generated_schema::<crate::adapter::LearningStepRequest>(),
        ),
        "search_sources" => (
            "Search this folder's PDFs and text files, code included, by a question, plain words or a name from code (its definition comes first). Returns paths and page/line anchors to inspect with sources, and on_the_map: map items whose title or note holds most of the words. Pictures, office files, scans and ignored files are skipped.".to_owned(),
            generated_schema::<crate::adapter::SearchRequest>(),
        ),
        "sources" => (
            "Read original source material: inspect (text at path + page/line anchor, 64 KB cap), status (coverage/limits), or sections (headings/outline with anchors). Pass content_sha256 to verify unchanged; Read PDF pages directly when visuals or notation matter.".to_owned(),
            generated_schema::<crate::adapter::SourcesRequest>(),
        ),
        "course_map" => (
            "Manage the course map and study plan: inventory (list files), add_files (register + auto-section), write (atomic items/links/facts/scope/blocks/carried/traces), read (coverage/forms/item/file), reach (dependency reach counts), earlier (unplaced prior answers), place (map prior answers). Never edit Study/<target>/map.md or plan.md by hand.".to_owned(),
            generated_schema::<crate::course_map::CourseMapRequest>(),
        ),
        "turn" => (
            "Record each learner turn before replying: message, answers, reply, noticed, standing, leave, dispute, correct, opening, end_sitting, just_checks, or plan. Call again before replying to amend the same message. Turn 1 returns lesson guidance. Example: {\"message\":\"answer\",\"answers\":[{\"items\":[{\"item\":\"lec04.s2\",\"mark\":\"wrong\",\"error\":\"gap\",\"note\":\"used sample sd without sqrt(n)\"}],\"help\":\"none\",\"confidence\":\"sure\",\"source\":\"closed\"}],\"reply\":{\"explained\":[{\"item\":\"lec04.s2\",\"form\":\"four heights, spread of their means\"}],\"task\":{\"ref\":\"d2\",\"items\":[\"lec04.s2\"],\"posed\":\"new_setting\"}}}.".to_owned(),
            generated_schema::<crate::record::TurnRequest>(),
        ),
        "record" => (
            "Look up prior turns and verbatim history: search (all words must match), read (messages from event id or latest), or query (read-only SQL SELECT over record.* tables and learning_events).".to_owned(),
            generated_schema::<crate::record::RecordRequest>(),
        ),
        "compute" => (
            compute_description(),
            generated_schema::<crate::compute::ComputeRequest>(),
        ),
        _ => return None,
    };
    let description = if name == "learning_step" {
        format!(
            "{description} Native capture may accompany explicit session.{}. Existing turn_ref is context only; selected_unbound_event_ids explicitly associates prior pending work. Complete-captured can preserve an identical existing pending_task or clear it.",
            crate::learner::SessionEdit::CAPTURE_OPERATIONS.join(" or session.")
        )
    } else {
        description
    };
    let tool = Tool::new(name.to_owned(), description, schema).annotate(
        ToolAnnotations::new()
            .read_only(!matches!(
                name,
                "learning_step" | "course_map" | "turn" | "compute"
            ))
            .destructive(false),
    );
    Some(match output_schema(name) {
        Some(output) => tool.with_raw_output_schema(output),
        None => tool,
    })
}

const OTHER: &str = "other";
const TURN_OUTPUT: &[(&str, &str)] = &[
    ("turn", "string"),
    ("replayed", "string"),
    ("guidance", "string"),
    ("state", "array"),
    ("checks", "array"),
    ("recorded", "array"),
    ("answer", "string"),
    ("answers", "array"),
    ("corrected", "array"),
    ("disputed", "object"),
    ("recheck", "string"),
    ("tell_learner", "string"),
    ("hypercorrection", "array"),
    ("foundation_risk", "array"),
    ("exam_wrapper", "object"),
    ("open_task", "string"),
    ("items", "object"),
    ("written", "object"),
    ("opening", "string"),
    ("answers_only", "boolean"),
    ("standing", "array"),
    ("skipped", "string"),
    ("plan_written", "string"),
    ("planning", "object"),
    ("reply", "string"),
    ("warnings", "array"),
    ("sitting_ended", "string"),
    ("closing", "string"),
];
const COMPUTE_OUTPUT: &[(&str, &str)] = &[
    ("ok", "boolean"),
    ("exit_code", "integer?"),
    ("stdout", "string"),
    ("stderr", "string"),
    ("timed_out", "boolean"),
    ("truncated", "boolean"),
    ("libraries", "array"),
];

fn output_fields(name: &str) -> Option<&'static [(&'static str, &'static str)]> {
    match name {
        "turn" => Some(TURN_OUTPUT),
        "compute" => Some(COMPUTE_OUTPUT),
        _ => None,
    }
}

fn output_schema(name: &str) -> Option<Arc<JsonObject>> {
    let fields = output_fields(name)?;
    let mut properties = serde_json::Map::new();
    for (key, kind) in fields {
        let kind = match kind.strip_suffix('?') {
            Some(kind) => serde_json::json!([kind, "null"]),
            None => serde_json::json!(kind),
        };
        properties.insert((*key).to_owned(), serde_json::json!({"type": kind}));
    }
    properties.insert(OTHER.to_owned(), serde_json::json!({"type": "object"}));
    let schema = serde_json::json!({
        "type": "object",
        "additionalProperties": false,
        "properties": properties,
    });
    schema.as_object().cloned().map(Arc::new)
}

fn fits(kind: &str, value: &Value) -> bool {
    let (kind, null) = match kind.strip_suffix('?') {
        Some(kind) => (kind, true),
        None => (kind, false),
    };
    match value {
        Value::Null => null,
        Value::Bool(_) => kind == "boolean",
        Value::Number(number) => kind == "number" || (kind == "integer" && !number.is_f64()),
        Value::String(_) => kind == "string",
        Value::Array(_) => kind == "array",
        Value::Object(_) => kind == "object",
    }
}

pub(crate) fn structured(name: &str, value: &Value) -> Option<Value> {
    let fields = output_fields(name)?;
    let mut kept = serde_json::Map::new();
    let mut other = serde_json::Map::new();
    match value {
        Value::Object(given) => {
            for (key, value) in given {
                let declared = fields
                    .iter()
                    .any(|(field, kind)| field == key && fits(kind, value));
                if declared {
                    kept.insert(key.clone(), value.clone());
                } else {
                    other.insert(key.clone(), value.clone());
                }
            }
        }
        value => {
            other.insert("value".to_owned(), value.clone());
        }
    }
    if !other.is_empty() {
        kept.insert(OTHER.to_owned(), Value::Object(other));
    }
    Some(Value::Object(kept))
}

fn compute_description() -> String {
    let libs = crate::compute::available_libraries();
    let stack = if libs.is_empty() {
        "Python 3 standard library only (no sympy/numpy/scipy installed in this environment)"
            .to_owned()
    } else {
        format!("Python 3 with {}", libs.join(", "))
    };
    format!(
        "Run short {stack} code in an OS-sandboxed scratch dir (5 s limit, no network, no workspace access) to compute answer keys and check learner answers with preloaded equiv(a, b)."
    )
}
fn without_empty_defaults(value: &mut Value) {
    match value {
        Value::Object(fields) => {
            if fields.get("default").is_some_and(|default| {
                default.is_null()
                    || *default == Value::Bool(false)
                    || default.as_array().is_some_and(Vec::is_empty)
            }) {
                fields.remove("default");
            }
            fields.values_mut().for_each(without_empty_defaults);
        }
        Value::Array(list) => list.iter_mut().for_each(without_empty_defaults),
        _ => {}
    }
}
pub(crate) fn generated_schema<T: JsonSchema>() -> Arc<JsonObject> {
    let settings = schemars::generate::SchemaSettings::default().with(|settings| {
        settings.inline_subschemas = true;
    });
    let mut value = serde_json::to_value(settings.into_generator().into_root_schema_for::<T>())
        .expect("serializing a generated Magnesium MCP schema cannot fail");
    without_empty_defaults(&mut value);
    let mut schema = value
        .as_object()
        .expect("a generated Magnesium MCP schema is an object")
        .clone();
    schema
        .entry("type".to_owned())
        .or_insert_with(|| Value::String("object".to_owned()));
    Arc::new(schema)
}

#[cfg(test)]
mod tests;
