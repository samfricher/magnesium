use super::*;

#[test]
fn a_field_a_structured_result_does_not_declare_is_still_shown() {
    let result =
        json!({"turn": "t-1", "open_task": {"ref": "q1"}, "new_fact": [1, 2], "other": "x"});
    let shown = json!({"turn": "t-1", "other": {"open_task": {"ref": "q1"}, "new_fact": [1, 2], "other": "x"}});
    assert_eq!(structured("turn", &result), Some(shown));
    assert_eq!(structured("record", &json!({"rows": []})), None);
}
