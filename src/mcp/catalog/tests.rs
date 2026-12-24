use super::*;

#[test]
fn a_structured_result_always_fits_its_schema_and_loses_nothing() {
    for (tool, result, shown) in [
        (
            "turn",
            json!({"turn": "t-1", "recorded": ["mean right"], "answers_only": true, "items": {"mean": "1 answer"}}),
            None,
        ),
        (
            "compute",
            json!({"ok": false, "exit_code": null, "timed_out": true, "libraries": ["sympy"]}),
            None,
        ),
        (
            "turn",
            json!({"turn": "t-1", "open_task": {"ref": "q1"}, "new_fact": [1, 2], "other": "x"}),
            Some(
                json!({"turn": "t-1", "other": {"open_task": {"ref": "q1"}, "new_fact": [1, 2], "other": "x"}}),
            ),
        ),
    ] {
        let wanted = shown.unwrap_or(result.clone());
        assert_eq!(structured(tool, &result), Some(wanted));
    }
    assert_eq!(structured("record", &json!({"rows": []})), None);
}
