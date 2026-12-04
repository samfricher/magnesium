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
pub(crate) const REPLY_TOOL: &str = "reply";
pub(crate) const TERMINAL_TOOLS: [&str; 2] = ["turn", "record"];
pub(crate) const WINDOW_ONLY: [&str; 1] = ["memory"];
pub(crate) const CALLABLE_OPERATIONS: [&str; 8] = [
    "context",
    "memory",
    "learning_step",
    "search_sources",
    "sources",
    "course_map",
    "turn",
    "record",
];
pub(crate) const SURFACE_ENV: &str = "MAGNESIUM_SURFACE";
pub(crate) fn window_surface() -> bool {
    std::env::var(SURFACE_ENV).is_ok_and(|surface| surface == "window")
}
pub(crate) fn tool_definitions() -> Vec<Tool> {
    tool_definitions_for(window_surface())
}
pub(crate) fn tool_definitions_for(window: bool) -> Vec<Tool> {
    CANONICAL_OPERATIONS
        .iter()
        .copied()
        .filter(|name| window || !WINDOW_ONLY.contains(name))
        .chain(TERMINAL_TOOLS.iter().copied().filter(|_| !window))
        .chain(window.then_some(REPLY_TOOL))
        .filter_map(|name| tool_for(name, window))
        .collect()
}
pub(crate) fn get_tool(name: &str) -> Option<Tool> {
    tool_for(name, window_surface())
}
fn tool_for(name: &str, window: bool) -> Option<Tool> {
    let (description, schema) = match name {
        REPLY_TOOL if window => (
            "Show your reply to the learner. In this session the learner sees only what this tool sends, as you write it. Record the answer's observation and attempt first; then put the whole reply, task included, in text, as you would write it in chat. When a memory edit or a checkpoint is due, set save_after and send them in one learning_step after this call; otherwise the turn ends here. A reply that sets a task, or sets a new one, makes a checkpoint due: its pending_task has this call's event_id as proposal_event_ref and the task's words, copied exactly from text, as conditions. So write a task that stands alone: its words restate every number, name and condition the answer needs, and quote any part of the learner's answer they ask about, since the learner may have only those words in front of them. Write no other text. One call per turn.",
            generated_schema::<crate::adapter::ReplyRequest>(),
        ),
        "context" => (
            "Load Magnesium's teaching instructions, or read the learner's current state. It takes one of two shapes. An instruction load is {\"action\":\"instructions\",\"host\":\"claude\",\"stage\":<stage>}, where stage is orient_and_probe, plan_and_route, teach_and_practice, interpret_and_repair, review_and_transfer, consolidate_and_resume, papers, papers_loop or planning (the planning run's guidance, served without the teaching rules); add \"operation\": state_and_evidence, source_use or tool_recipes to load that contract. A learner-state read is {\"schema\":\"learner-model/v2\",\"action\": status, prepare, session_choices or pending_events, ...}, with no host or stage. prepare returns the current memory descriptions for a goal; status gives the current session revision a checkpoint needs. A session start or resume through learning_step already returns prepare for its goal, so call prepare yourself only for another goal or after a compaction. Reading changes nothing: it does not resume, bind, assess or process a session.",
            generated_schema::<crate::adapter::ContextRequest>(),
        ),
        "memory" => (
            "Search, browse, read or inspect current learner memories and explicitly historical supporting work. Search is {\"schema\":\"learner-model/v2\",\"action\":\"search\",\"goal\":\"<topic>\",\"original_query\":\"<learner's words>\"}; read is {\"schema\":\"learner-model/v2\",\"action\":\"read\",\"refs\":[{\"kind\":\"current_memory\"|\"observation\"|\"event\",\"id\":\"<id>\"}]}; browse is {\"schema\":\"learner-model/v2\",\"action\":\"browse\"} with an optional topic. The other actions are topics, history, reviews, observations and pending_work. Action reviews pages suggested reviews with current memory and needs_reconsideration notices; accepts memory_id, limit, cursor and max_bytes. A search result can leave state_text out, so read a memory before relying on its description. An empty search does not mean there is no history: rephrase, use the learner's literal words, or browse. Reading never assesses or processes work.",
            generated_schema::<crate::learner::read::MemoryRequest>(),
        ),
        "learning_step" => (
            "Record observations and descriptive memories atomically. Load context instructions operation tool_recipes for complete write examples. Every update carries request_id, an ID you make up that is new to this study folder. A lesson starts with {\"schema\":\"learner-model/v2\",\"action\":\"update\",\"request_id\":\"start-<last 8 characters of the ticket>\",\"session\":{\"operation\":\"start\",\"client_ref\":\"lesson\",\"goal\":\"<the learner's goal>\"},\"native_capture\":{\"ticket\":\"<the ticket in the notice>\",\"text\":\"<the learner's exact message>\"}}. Observations use description and events:[{event_id,role}]. Memory create/revise nests the complete description in record and supplies change_basis separately. Evidence references are objects, never strings. record.current_basis selects 1–8 observations, not the full history. Explicit preferences use self_report. Event dispositions accept only event_id/outcome; image provenance belongs in metadata.attachments/source_refs. A checkpoint requires session:{operation:use,session_id,expected_revision}, or an explicit session.start/resume. Read context.status for the current session revision; preserve the checkpoint when correcting a rejected request. When the learner says they are stopping for now (for today, they have to go, that is enough), send {\"schema\":\"learner-model/v2\",\"action\":\"end_sitting\"} once, before your reply, and follow its note: that reply sets no task. When the learner asks for just the quick checks that are due and nothing else, send {\"schema\":\"learner-model/v2\",\"action\":\"just_checks\"} once, before your reply, and follow its note.",
            generated_schema::<crate::adapter::LearningStepRequest>(),
        ),
        "search_sources" => (
            "Search the course material in this study folder for a passage, by plain words. Each result names a file and an anchor (a page or a line range) to read in full with the sources tool. Use it before teaching from or citing course material. It keeps to the folder's privacy rules: a file left out for a word in its name, and a PDF with no text layer, are not searched, so an empty result does not show that the material lacks the topic; rephrase in the material's own words, or narrow path_prefix to one folder.",
            generated_schema::<crate::adapter::SearchRequest>(),
        ),
        "sources" => (
            "Read the original text at a source anchor that search_sources returned. action inspect returns the text for path, anchor_kind (page or line), anchor_start and optional anchor_end, cut at 64 KB with truncated set when it was cut; action status returns the anchor's coverage and extraction limits without the text; action sections returns the file's section titles with the anchor each one covers, read from the file's own headings, outline or page layout, so a whole file's structure is known without reading it; a file not indexed yet says so, with how much of the folder is. Pass the content_sha256 the search result gave to make sure the file has not changed since. Parsed text can miss what a page image shows, such as layout, notation, plots or code indentation: when that matters to the point, Read the page itself.",
            generated_schema::<crate::adapter::SourcesRequest>(),
        ),
        "course_map" => (
            "The course map: every item the material sets apart (a slide section, a listed exercise, a past-paper question, a section of a reading), the use links between them, and, for a test or goal, its scope, schedule, carried ideas and cuts. inventory lists the folder's files and which need reading by eye; add_files puts files on the map with the sections the runtime reads from their headings; write adds items, links, facts, scope, blocks, carried ideas and traces in one atomic call; read states coverage for a target (items never asked, items no planned task asks), or one file or item; reach counts, for each candidate, the items outside it that it or the items inside it link to as used, and how many of those were never asked, have no blank-page pass, or are due. Item ids come back from add_files and write; use them exactly. After a write the runtime rewrites Study/<target>/map.md and plan.md; never edit those files by hand.",
            generated_schema::<crate::course_map::CourseMapRequest>(),
        ),
        "turn" if !window => (
            "Record this turn, once per learner message, before you reply. Say what the learner's message was (message); when it answers a task, its answer in answers: each item it touches with your mark and a short note on what was missed, the help given before it, the learner's sureness, whether the source was open, and the test it came from when it is a real test mark. A paper returned whole, or a real test's marks, gives one entry per question, each with its ref, its own marks, help and sureness. Then say what your reply will do (reply): the items it explains, hints at or works, and the task it sets, with its items. The runtime keeps the learner's words exactly, decides whether each answer is a pass, and returns what the record holds for the items touched: read it before you reply. Send learner_text, their message exactly, only when no hook captured it. When you mark the answer or decide what the reply does after the call, send turn again with the answers or the reply, before you write the reply: they are added to the same message. A second marking, from the marker agent, is sent alone as second_mark. The first call in a conversation also returns guidance: how to teach in this lesson. Follow it for the rest of the conversation.",
            generated_schema::<crate::record::TurnRequest>(),
        ),
        "record" if !window => (
            "Look up what happened before, in the learner's own words and yours. search finds messages and notes by words (all of them must appear); read gives a run of messages from an event id, or the latest; query runs one read-only SQL SELECT over the record (tables turns, touches, tasks, task_items, answers, answer_items, second_marks, notes, choices, wishes under record., and learning_events for the verbatim log). Use it when the facts turn gives you are not enough: what they said about a topic, how an earlier answer went, what was set last time.",
            generated_schema::<crate::record::RecordRequest>(),
        ),
        _ => return None,
    };
    let description = if name == "learning_step" {
        format!(
            "{description} Native capture may accompany explicit session.{}. Existing turn_ref is context only; selected_unbound_event_ids explicitly associates prior pending work. Complete-captured can preserve an identical existing pending_task or clear it.",
            crate::learner::SessionEdit::CAPTURE_OPERATIONS.join(" or session.")
        )
    } else {
        description.to_owned()
    };
    let tool = Tool::new(name.to_owned(), description, schema).annotate(
        ToolAnnotations::new()
            .read_only(!matches!(
                name,
                "learning_step" | "course_map" | "turn" | REPLY_TOOL
            ))
            .destructive(false),
    );
    Some(tool)
}
pub(crate) fn generated_schema<T: JsonSchema>() -> Arc<JsonObject> {
    let settings = schemars::generate::SchemaSettings::default().with(|settings| {
        settings.inline_subschemas = true;
    });
    let value = serde_json::to_value(settings.into_generator().into_root_schema_for::<T>())
        .expect("serializing a generated Magnesium MCP schema cannot fail");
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
