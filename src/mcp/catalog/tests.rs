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
        ("record", vec!["search", "read", "query"]),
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
    for gone in ["learning_step", "memory", "reply"] {
        assert!(get_tool(gone).is_none(), "{gone}");
    }
    let serialized = serde_json::to_string(&tools).unwrap();
    assert!(
        serialized.len() < 26_000,
        "advertised tools/list payload grew to {} bytes",
        serialized.len()
    );
}

#[test]
fn turn_and_compute_declare_every_field_of_their_result_and_no_other_tool_declares_one() {
    let declared: Vec<String> = TOOLS
        .iter()
        .filter_map(|name| get_tool(name))
        .filter(|tool| tool.output_schema.is_some())
        .map(|tool| tool.name.to_string())
        .collect();
    assert_eq!(declared, ["turn", "compute"]);
    for name in ["turn", "compute"] {
        let schema = Value::Object((*get_tool(name).unwrap().output_schema.unwrap()).clone());
        assert_eq!(schema["type"], "object", "{name}");
        assert_eq!(schema["additionalProperties"], false, "{name}");
        assert!(
            schema.get("required").is_none(),
            "{name}: every field is optional"
        );
        for (field, declared) in schema["properties"].as_object().unwrap() {
            let kinds = match &declared["type"] {
                Value::String(kind) => vec![kind.as_str()],
                Value::Array(kinds) => kinds.iter().filter_map(Value::as_str).collect(),
                other => panic!("{name}.{field} has no type: {other}"),
            };
            assert!(
                kinds.iter().all(|kind| {
                    [
                        "string", "array", "object", "boolean", "integer", "number", "null",
                    ]
                    .contains(kind)
                }),
                "{name}.{field}: {kinds:?}"
            );
        }
        assert_eq!(schema["properties"]["other"]["type"], "object", "{name}");
    }
    let turn = Value::Object((*get_tool("turn").unwrap().output_schema.unwrap()).clone());
    for field in [
        "turn",
        "recorded",
        "open_task",
        "recheck",
        "tell_learner",
        "hypercorrection",
        "foundation_risk",
    ] {
        assert!(turn["properties"].get(field).is_some(), "{field}");
    }
    let compute = Value::Object((*get_tool("compute").unwrap().output_schema.unwrap()).clone());
    assert_eq!(
        compute["properties"]["exit_code"]["type"],
        serde_json::json!(["integer", "null"])
    );
}

#[test]
fn a_structured_result_always_fits_its_schema_and_loses_nothing() {
    let whole = serde_json::json!({"turn": "t-1", "recorded": ["mean right"], "answers_only": true,
        "items": {"mean": "1 answer"}, "recheck": "a-1: marked right"});
    assert_eq!(structured("turn", &whole), Some(whole.clone()));
    let timed_out = serde_json::json!({"ok": false, "exit_code": null, "stdout": "", "stderr": "timed out",
        "timed_out": true, "truncated": false, "libraries": ["sympy"]});
    assert_eq!(structured("compute", &timed_out), Some(timed_out.clone()));

    let drifted = serde_json::json!({"turn": "t-1", "open_task": {"ref": "q1"}, "new_fact": [1, 2], "other": "x"});
    assert_eq!(
        structured("turn", &drifted),
        Some(serde_json::json!({"turn": "t-1",
            "other": {"open_task": {"ref": "q1"}, "new_fact": [1, 2], "other": "x"}}))
    );
    assert_eq!(
        structured("compute", &serde_json::json!("plain")),
        Some(serde_json::json!({"other": {"value": "plain"}}))
    );
    for name in [
        "context",
        "search_sources",
        "sources",
        "course_map",
        "record",
    ] {
        assert_eq!(structured(name, &whole), None, "{name}");
    }
}
