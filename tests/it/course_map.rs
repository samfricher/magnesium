use crate::support::{TestEnvironment, v2};
use serde_json::{Value, json};

const THREAD: &str = "map";

fn map(e: &TestEnvironment, request: Value) -> Value {
    v2::tool(e, "claude", THREAD, "course_map", request)
}

#[test]
fn a_file_with_no_headings_is_scoped_by_its_sectioned_copy_and_a_cut_names_what_it_takes_out() {
    let _one = crate::support::sources::source_test_guard();
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    let dir = e.workspace.join("Materials");
    std::fs::create_dir_all(&dir).unwrap();
    let marked = "# Lecture 8\n\n## Gated units\n\nA reset gate and an update gate.\n\n## Text generation\n\nSample one token at a time.\n";
    let plain = "lecture eight gated units a reset gate and an update gate text generation sample one token at a time\n";
    std::fs::write(dir.join("lecture-08.md"), marked).unwrap();
    std::fs::write(dir.join("lecture-08.txt"), plain).unwrap();
    crate::support::sources::prepare_text_fixture_separately(&e, "Materials/lecture-08.md", marked);
    crate::support::sources::prepare_text_fixture_separately(&e, "Materials/lecture-08.txt", plain);

    let written = map(
        &e,
        json!({"action": "write", "target": "m",
               "facts": {"label": "Midterm", "at": "2999-01-02 09:00"},
               "scope": [{"ref": "Materials/lecture-08.txt", "state": "in"}]}),
    );
    assert!(
        written["warnings"].as_array().unwrap().iter().any(|w| w
            .as_str()
            .unwrap()
            .contains("Materials/lecture-08.md is in scope in its place")),
        "{written}"
    );
    let read = map(&e, json!({"action": "read", "target": "m"}));
    assert_eq!(
        read["files"][0]["file"], "Materials/lecture-08.md",
        "{read}"
    );
    assert_eq!(read["hours_default"]["hours"], 12, "{read}");
    assert!(read.get("time_check").is_none(), "{read}");

    let tasks = (1..=6)
        .map(|n| json!({"kind": "task", "title": format!("drill {n}"), "ref": format!("d{n}")}))
        .collect::<Vec<_>>();
    map(
        &e,
        json!({"action": "write", "target": "m", "items": tasks,
               "facts": {"hours": 2, "hours_said": "two hours"},
               "blocks": [{"title": "Lecture 8", "tasks": ["task.d1", "task.d2", "task.d3", "task.d4", "task.d5", "task.d6"], "minutes": 30}],
               "scope": [{"ref": "Materials/lecture-08.md", "state": "cut", "reason": "no time for lecture 8"}]}),
    );
    let read = map(&e, json!({"action": "read", "target": "m"}));
    let group = &read["cuts_to_agree"]["groups"][0];
    assert_eq!(group["reason"], "no time for lecture 8", "{read}");
    assert_eq!(
        group["takes_out"][0], "Materials/lecture-08.md: Gated units; Text generation",
        "{read}"
    );
    assert!(read.get("hours_default").is_none(), "{read}");
    assert_eq!(read["time_check"]["hours_minutes"], 120, "{read}");
    assert_eq!(
        read["time_check"]["blocks_short"][0]["needs_about"], 64,
        "{read}"
    );
    assert_eq!(read["coverage"]["blocks_short_of_time"], 1, "{read}");
    let plan = std::fs::read_to_string(e.workspace.join("Study/m/plan.md")).unwrap();
    assert!(
        plan.contains("It takes out: Gated units; Text generation."),
        "{plan}"
    );
}

#[test]
fn with_no_hours_from_the_learner_the_plan_is_held_to_the_default() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    let written = map(
        &e,
        json!({"action": "write", "target": "m",
               "facts": {"label": "Midterm", "at": "2999-01-02 09:00"},
               "items": [{"kind": "task", "title": "drill", "ref": "d1"}],
               "blocks": [{"title": "Everything", "tasks": ["task.d1"], "minutes": 800}]}),
    );
    assert!(written.get("error").is_none(), "{written}");
    let read = map(&e, json!({"action": "read", "target": "m"}));
    assert_eq!(read["hours_default"]["hours"], 12, "{read}");
    assert_eq!(read["time_check"]["hours_minutes"], 720, "{read}");
    assert_eq!(read["time_check"]["over_by_minutes"], 80, "{read}");
    assert!(
        read["time_check"]["hours_from"]
            .as_str()
            .unwrap()
            .starts_with("hours_default"),
        "{read}"
    );
}
