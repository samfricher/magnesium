use crate::support::lessons::{self, study};
use crate::support::{TestEnvironment, v2};
use serde_json::Value;

fn files(e: &TestEnvironment) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(e.workspace.join(".magnesium"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn metrics_reads_the_record_and_the_map_and_changes_neither() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    let none = e.command().arg("metrics").output().unwrap();
    assert!(none.status.success(), "{none:?}");
    assert_eq!(
        String::from_utf8_lossy(&none.stdout).trim(),
        "No record of answers yet."
    );

    lessons::map(
        &e,
        "m",
        "Midterm",
        &[("d1", "roots of a quadratic"), ("d2", "sign of b")],
    );
    study(&e, 1, &[("task.d1", "right"), ("task.d2", "wrong")]);
    let before = files(&e);

    let output = e.command().args(["metrics", "--json"]).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let found: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(found["record"], "found", "{found}");
    let calibration = &found["calibration"];
    assert_eq!(calibration["answers"], 2, "{found}");
    assert_eq!(calibration["levels"][0]["said"], "sure", "{found}");
    assert_eq!(calibration["levels"][0]["right"], 1, "{found}");
    assert_eq!(calibration["brier"], 0.3611, "{found}");
    assert_eq!(calibration["overconfidence"], 0.3333, "{found}");
    assert!(
        calibration["by_knowledge_type"]["no knowledge type"]["answers"] == 2,
        "{found}"
    );
    assert_eq!(found["full_solutions"]["tasks"], 2, "{found}");
    assert_eq!(found["full_solutions"]["unasked"], 0, "{found}");
    assert_eq!(found["return_cadence"]["days"], 1, "{found}");
    assert_eq!(found["return_cadence"]["days_since_last"], 0, "{found}");
    assert_eq!(
        found["forecast"]["log_loss_standard"],
        Value::Null,
        "{found}"
    );

    let text = e.command().arg("metrics").output().unwrap();
    let text = String::from_utf8_lossy(&text.stdout).into_owned();
    assert!(
        text.contains("All: 2 answers (sure 1 of 2 right). Brier 0.361"),
        "{text}"
    );
    assert!(
        text.contains("Full solution before an attempt, unasked: 0 of 2 tasks"),
        "{text}"
    );
    assert_eq!(
        files(&e),
        before,
        "metrics leaves the folder as it found it"
    );
}
