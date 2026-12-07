use super::*;
#[test]
fn read_tool_schemas_advertise_their_actual_scoped_actions() {
    fn actions(node: &Value, result: &mut std::collections::BTreeSet<String>) {
        let action = &node["properties"]["action"];
        if let Some(value) = action["const"].as_str() {
            result.insert(value.into());
        }
        if let Some(values) = action["enum"].as_array() {
            for value in values {
                result.insert(value.as_str().unwrap().into());
            }
        }
        for key in ["anyOf", "oneOf"] {
            if let Some(branches) = node[key].as_array() {
                for branch in branches {
                    actions(branch, result);
                }
            }
        }
    }
    for (name, expected) in [
        ("context", vec!["instructions"]),
        (
            "memory",
            vec![
                "search",
                "browse",
                "topics",
                "read",
                "history",
                "observations",
                "reviews",
                "pending_work",
            ],
        ),
    ] {
        let tool = get_tool(name).unwrap();
        let mut actual = std::collections::BTreeSet::new();
        actions(&Value::Object((*tool.input_schema).clone()), &mut actual);
        assert_eq!(
            actual,
            expected.into_iter().map(String::from).collect(),
            "{name}"
        );
    }
}

#[test]
fn the_memory_tool_keeps_its_typed_read_actions_for_callers() {
    fn action<'a>(schema: &'a Value, name: &str) -> Option<&'a Value> {
        if schema["properties"]["action"]["const"] == name {
            return Some(schema);
        }
        match schema {
            Value::Object(object) => object.values().find_map(|child| action(child, name)),
            Value::Array(array) => array.iter().find_map(|child| action(child, name)),
            _ => None,
        }
    }
    let tool = get_tool("memory").unwrap();
    let schema = Value::Object((*tool.input_schema).clone());
    let read = action(&schema, "read").unwrap();
    let search = action(&schema, "search").unwrap();
    let observations = action(&schema, "observations").unwrap();
    assert_eq!(read["properties"]["refs"]["maxItems"], 32);
    assert_eq!(search["properties"]["intents"]["maxItems"], 4);
    assert_eq!(search["properties"]["literal_terms"]["maxItems"], 4);
    for key in ["observation_id", "event_id", "cursor"] {
        assert!(observations["properties"].get(key).is_some(), "{key}");
    }
    let reviews = action(&schema, "reviews").unwrap();
    for field in ["memory_id", "limit", "cursor", "max_bytes"] {
        assert!(reviews["properties"].get(field).is_some(), "{field}");
    }
    assert!(action(&schema, "prepare").is_none());
}

#[test]
fn generated_schemas_keep_structured_memory_edits_and_protocol_identity() {
    let tool = get_tool("learning_step").unwrap();
    let serialized = serde_json::to_string(&tool.input_schema).unwrap();
    for expected in [
        "learner-model/v2",
        "current_basis",
        "change_basis",
        "reported_events",
    ] {
        assert!(serialized.contains(expected), "missing {expected}");
    }
    for removed in [
        "complete_captured",
        "attestation_id",
        "criterion_id",
        "verified_correct",
        "schema_version",
    ] {
        assert!(!serialized.contains(removed), "retired {removed}");
    }
}

#[test]
fn generated_write_schema_advertises_only_valid_basis_and_closed_choices() {
    let tool = get_tool("learning_step").unwrap();
    let root = Value::Object((*tool.input_schema).clone());
    let update = root["anyOf"]
        .as_array()
        .unwrap()
        .iter()
        .find(|branch| branch["properties"]["action"]["enum"] == serde_json::json!(["update"]))
        .unwrap();
    let properties = &update["properties"];
    let observation = &properties["observations"]["items"]["properties"];
    assert_eq!(
        observation["kind"]["enum"],
        serde_json::json!([
            "learner_work",
            "learner_question",
            "self_report",
            "correction",
            "teaching_response",
            "external_check"
        ])
    );
    assert_eq!(
        observation["events"]["items"]["properties"]["role"]["enum"],
        serde_json::json!([
            "learner_response",
            "task_context",
            "assistance",
            "teaching_context",
            "check_result",
            "correction_context"
        ])
    );
    assert_eq!(
        properties["reported_events"]["items"]["properties"]["speaker"]["enum"],
        serde_json::json!(["learner", "tutor", "tool", "source"])
    );
    assert_eq!(
        properties["event_dispositions"]["items"]["properties"]["outcome"]["enum"],
        serde_json::json!(["processed", "no_change"])
    );
    for branch in properties["memory_edits"]["items"]["oneOf"]
        .as_array()
        .unwrap()
    {
        let edit = &branch["properties"];
        let operation = edit["operation"]["const"].as_str().unwrap();
        if operation == "revise" {
            assert_eq!(
                edit["change_kind"]["enum"],
                serde_json::json!(["new_observation", "reinterpretation", "editorial"])
            );
        }
        if matches!(operation, "create" | "revise") {
            let current = &edit["record"]["properties"]["current_basis"];
            let choices = current["items"]["oneOf"].as_array().unwrap();
            assert_eq!(choices.len(), 2);
            assert_eq!(
                choices[0]["required"],
                serde_json::json!(["observation_id"])
            );
            assert_eq!(
                choices[1]["required"],
                serde_json::json!(["new_observation"])
            );
            assert_eq!(current["minItems"], 1);
            assert_eq!(current["maxItems"], 8);
            assert_eq!(
                edit["change_basis"]["items"]["oneOf"][2]["required"],
                serde_json::json!(["event_id"])
            );
        }
    }
    let review_update = properties["review_updates"]["items"]["oneOf"]
        .as_array()
        .unwrap()
        .iter()
        .find(|branch| branch["properties"]["operation"]["const"] == "update")
        .unwrap();
    assert_eq!(
        review_update["properties"]["status"]["enum"],
        serde_json::json!(["suggested", "done", "dismissed"])
    );
}

#[test]
fn every_surface_is_offered_the_same_tools() {
    let tools = tool_definitions();
    let names: Vec<String> = tools.iter().map(|tool| tool.name.to_string()).collect();
    assert_eq!(
        names,
        [
            "context",
            "search_sources",
            "sources",
            "course_map",
            "turn",
            "record",
            "compute"
        ]
        .map(String::from)
        .to_vec()
    );
    assert!(get_tool("learning_step").is_some());
    assert!(get_tool("memory").is_some());
    assert!(get_tool("reply").is_none());
    let serialized = serde_json::to_string(&tools).unwrap();
    assert!(
        serialized.len() < 26_000,
        "advertised tools/list payload grew to {} bytes",
        serialized.len()
    );
}

#[test]
fn the_id_an_update_needs_is_said_where_the_tutor_reads_it() {
    let tool = get_tool("learning_step").unwrap();
    let root = Value::Object((*tool.input_schema).clone());
    let mut needing = Vec::new();
    for branch in root["anyOf"].as_array().unwrap() {
        let required = branch["required"].as_array().unwrap();
        if required.iter().any(|field| field == "request_id") {
            let action = branch["properties"]["action"]["enum"][0].as_str().unwrap();
            let said = branch["properties"]["request_id"]["description"]
                .as_str()
                .unwrap_or_default();
            assert!(said.starts_with("Required."), "{action}: {said:?}");
            needing.push(action.to_owned());
        }
    }
    assert_eq!(needing, ["update"]);

    let description = tool.description.as_deref().unwrap();
    let at = description
        .find(r#"{"schema":"learner-model/v2","action":"update""#)
        .expect("the description shows a whole session start");
    let example = serde_json::Deserializer::from_str(&description[at..])
        .into_iter::<Value>()
        .next()
        .unwrap()
        .unwrap();
    let crate::adapter::LearningStepRequest::Update(start) =
        serde_json::from_value(example).unwrap()
    else {
        panic!("the example is not an update")
    };
    assert!(!start.request_id.is_empty());
    assert!(start.native_capture.is_some());
    assert!(matches!(
        start.session,
        Some(crate::learner::SessionEdit::Start(_))
    ));
}

#[test]
fn learning_step_schema_explains_planned_tasks_and_proposal_delivery_refs() {
    fn object_branch(node: &Value) -> &Value {
        if node["properties"].is_object() {
            return node;
        }
        node["anyOf"]
            .as_array()
            .unwrap()
            .iter()
            .find(|branch| branch["properties"].is_object())
            .unwrap()
    }
    let tool = get_tool("learning_step").unwrap();
    let schema = Value::Object((*tool.input_schema).clone());
    let update = schema["anyOf"]
        .as_array()
        .unwrap()
        .iter()
        .find(|branch| branch["properties"]["checkpoint"].is_object())
        .unwrap();
    let checkpoint = object_branch(&update["properties"]["checkpoint"]);
    let task_node = &checkpoint["properties"]["pending_task"];
    let task = object_branch(task_node);
    assert!(
        task_node["description"]
            .as_str()
            .unwrap_or_default()
            .contains("next_action")
    );
    assert!(
        checkpoint["properties"]["next_action"]["description"]
            .as_str()
            .unwrap_or_default()
            .contains("planned")
    );
    assert!(
        task["properties"]["proposal_event_ref"]["description"]
            .as_str()
            .unwrap_or_default()
            .contains("captured")
    );
    assert!(
        task["properties"]["observed_delivery_refs"]["description"]
            .as_str()
            .unwrap_or_default()
            .contains("observed")
    );
    assert_eq!(
        task["required"],
        serde_json::json!(["proposal_event_ref", "conditions"])
    );
    assert_eq!(task["additionalProperties"], false);
    assert_eq!(task["properties"].as_object().unwrap().len(), 5);
    assert_eq!(update["additionalProperties"], false);
    let advertised = serde_json::to_string(&tool).unwrap();
    for guidance in [
        "record.current_basis selects 1–8 observations",
        "Use self_report for an explicitly stated preference",
        "This is not an append-only history",
        "this object has no reason field",
        "not in a metadata.image_path field",
    ] {
        assert!(
            advertised.contains(guidance),
            "missing guidance: {guidance}"
        );
    }
    let session_variants = update["properties"]["session"]["anyOf"].as_array().unwrap();
    assert!(session_variants.iter().any(|v| v["type"] == "null"));
    let session = session_variants
        .iter()
        .find(|v| v["type"] != "null")
        .unwrap();
    for operation in session["oneOf"].as_array().unwrap() {
        assert_eq!(operation["type"], "object");
        assert_eq!(operation["additionalProperties"], false);
    }
    assert_eq!(
        update["properties"]["checkpoint"]["type"],
        serde_json::json!(["object", "null"])
    );
    assert_eq!(
        update["properties"]["checkpoint"]["additionalProperties"],
        false
    );
}
