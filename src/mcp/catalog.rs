use rmcp::model::{JsonObject, Tool, ToolAnnotations};
use schemars::JsonSchema;
use serde_json::{Value, json};
use std::sync::Arc;

pub(crate) const TOOLS: [&str; 7] = [
    "context",
    "search_sources",
    "sources",
    "course_map",
    "turn",
    "record",
    "compute",
];

const SURFACE_ENV: &str = "MAGNESIUM_SURFACE";
pub(crate) fn window_surface() -> bool {
    std::env::var(SURFACE_ENV).is_ok_and(|surface| surface == "window")
}

const GUIDANCE_ENV: &str = "MAGNESIUM_GUIDANCE";
pub(crate) fn guided_by_the_window() -> bool {
    window_surface() && std::env::var(GUIDANCE_ENV).is_ok_and(|place| place == "system")
}

pub(crate) fn get_tool(name: &str) -> Option<Tool> {
    let (description, schema) = match name {
        "context" => (
            "Load Magnesium instructions: {\"action\":\"instructions\",\"host\":\"claude\",\"stage\":\"lesson\"|\"window\"|\"planning\"}.".to_owned(),
            schema_of::<crate::adapter::InstructionRequest>(),
        ),
        "search_sources" => (
            "Search this folder's PDFs and text files, code included, by a question, plain words or a name from code (its definition comes first). Returns paths and page/line anchors to inspect with sources, and on_the_map: map items whose title or note holds most of the words. Pictures, office files, scans and ignored files are skipped.".to_owned(),
            schema_of::<crate::adapter::SearchRequest>(),
        ),
        "sources" => (
            "Read original source material: inspect (text at path + page/line anchor, 64 KB cap), status (coverage/limits), or sections (outline with anchors). Pass content_sha256 to verify unchanged; Read PDF pages directly when visuals or notation matter.".to_owned(),
            schema_of::<crate::adapter::SourcesRequest>(),
        ),
        "course_map" => (
            "Manage the course map and study plan: inventory (list files), add_files (register + auto-section), write (atomic items/links/facts/scope/blocks/carried/traces/forecast), read (coverage/forms/item/file), reach (dependency reach counts). Never edit Study/<target>/map.md or plan.md by hand.".to_owned(),
            schema_of::<crate::course_map::CourseMapRequest>(),
        ),
        "turn" => (
            "Record each learner turn before replying: message, answers, reply, noticed, standing, leave, dispute, correct, opening, end_sitting, just_checks, or plan. Call again before replying to amend the same message. Example: {\"message\":\"answer\",\"answers\":[{\"items\":[{\"item\":\"lec04.s2\",\"mark\":\"wrong\",\"error\":\"gap\",\"note\":\"used sample sd without sqrt(n)\"}],\"help\":\"none\",\"confidence\":\"sure\",\"source\":\"closed\"}],\"reply\":{\"explained\":[{\"item\":\"lec04.s2\",\"form\":\"four heights, spread of their means\"}],\"task\":{\"ref\":\"d2\",\"items\":[\"lec04.s2\"],\"posed\":\"new_setting\"}}}.".to_owned(),
            schema_of::<crate::record::TurnRequest>(),
        ),
        "record" => (
            "Look up prior turns and verbatim history: search, read, or query.".to_owned(),
            schema_of::<crate::record::RecordRequest>(),
        ),
        "compute" => (
            compute_description(),
            schema_of::<crate::compute::ComputeRequest>(),
        ),
        _ => return None,
    };
    let tool = Tool::new(name.to_owned(), description, schema).annotate(
        ToolAnnotations::new()
            .read_only(!matches!(name, "course_map" | "turn" | "compute"))
            .destructive(false),
    );
    Some(match output_schema(name) {
        Some(output) => tool.with_raw_output_schema(output),
        None => tool,
    })
}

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
    let mut properties: JsonObject = output_fields(name)?
        .iter()
        .map(|(field, kind)| {
            let kind = match kind.strip_suffix('?') {
                Some(kind) => json!([kind, "null"]),
                None => json!(kind),
            };
            ((*field).to_owned(), json!({"type": kind}))
        })
        .collect();
    properties.insert("other".to_owned(), json!({"type": "object"}));
    Some(object(json!({
        "type": "object",
        "additionalProperties": false,
        "properties": properties,
    })))
}

fn fits(kind: &str, value: &Value) -> bool {
    match value {
        Value::Null => kind.ends_with('?'),
        Value::Bool(_) => kind == "boolean",
        Value::Number(number) => kind == "integer?" && !number.is_f64(),
        Value::String(_) => kind == "string",
        Value::Array(_) => kind == "array",
        Value::Object(_) => kind == "object",
    }
}

pub(crate) fn structured(name: &str, value: &Value) -> Option<Value> {
    let fields = output_fields(name)?;
    let (mut kept, other): (JsonObject, JsonObject) = value
        .as_object()?
        .clone()
        .into_iter()
        .partition(|(key, value)| {
            fields
                .iter()
                .any(|(field, kind)| field == key && fits(kind, value))
        });
    if !other.is_empty() {
        kept.insert("other".to_owned(), Value::Object(other));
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

fn object(value: Value) -> Arc<JsonObject> {
    match value {
        Value::Object(fields) => Arc::new(fields),
        _ => unreachable!("a tool's schema is an object"),
    }
}

fn schema_of<T: JsonSchema>() -> Arc<JsonObject> {
    let settings = schemars::generate::SchemaSettings::default().with(|settings| {
        settings.inline_subschemas = true;
    });
    let mut schema = settings
        .into_generator()
        .into_root_schema_for::<T>()
        .to_value();
    without_empty_defaults(&mut schema);
    object(schema)
}

#[cfg(test)]
mod tests;
