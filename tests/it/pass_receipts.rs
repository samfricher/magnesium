use crate::support::{TestEnvironment, lessons};
use serde_json::Value;

fn printed(e: &TestEnvironment, args: &[&str]) -> Value {
    let output = e.command().args(args).arg("--json").output().unwrap();
    assert!(output.status.success(), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn a_pass_after_a_miss_on_an_earlier_day_carries_its_receipt_to_the_pages() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    crate::support::v2::init(&e);
    lessons::map(
        &e,
        "m",
        "Midterm",
        &[("b", "sign of b"), ("exp", "integral of e^{x}")],
    );
    lessons::answered_before(&e, "task.b", 3, "wrong", "missed");
    lessons::study(&e, 1, &[("task.b", "right"), ("task.exp", "right")]);
    let listed = printed(&e, &["attempts"]);
    let receipts: Vec<&str> = listed["attempts"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|row| row["receipt"].as_str())
        .collect();
    assert_eq!(receipts.len(), 1, "{listed}");
    let said = receipts[0];
    assert!(said.contains("Not right on "), "{said}");
    assert!(
        said.contains("It held through the 3 days since you last answered it."),
        "{said}"
    );
}
