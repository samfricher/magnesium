use crate::support::{TestEnvironment, lessons, old_store, v2};
use serde_json::{Value, json};

const TALK_LEAD: &str = "(This is not an answer to the task, so please don't mark it.)";
const TASK: &str = "**Task.** Solve x² − 7x + 10 = 0.";

fn lesson(e: &TestEnvironment, args: &[&str]) -> Value {
    let output = e
        .command()
        .args(["lesson", "--json"])
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    serde_json::from_slice::<Value>(&output.stdout).unwrap()["lesson"].clone()
}

fn lesson_with_a_task(e: &TestEnvironment) {
    v2::init(e);
    lessons::map(e, "m", "Quadratics", &[("roots", "roots of a quadratic")]);
    lessons::prompt(e, "p-1", "/magnesium:learn quadratics");
    lessons::turn(
        e,
        json!({"message": "talk", "target": "m",
               "reply": {"explained": [], "task": {"ref": "task.roots", "items": ["task.roots"], "posed": "as_source"}}}),
    );
    lessons::stop(e, "p-1", &format!("Let's begin.\n\n{TASK}"));
}

#[test]
fn talk_is_kept_without_the_windows_line_and_leaves_the_task_open() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    lesson_with_a_task(&e);
    lessons::prompt(
        &e,
        "p-2",
        &format!("{TALK_LEAD}\n\nwhy do we factorise first?"),
    );
    let kept = v2::rows(
        &e,
        "SELECT text, json_extract(metadata, '$.intent') FROM messages ORDER BY message_no DESC LIMIT 1",
    );
    assert_eq!(
        kept,
        [["why do we factorise first?", "talk"]
            .map(str::to_owned)
            .to_vec()]
    );
    lessons::turn(&e, json!({"message": "question"}));
    assert_eq!(v2::count(&e, "answers"), 0);
    let here = ["--conversation", lessons::THREAD];
    assert_eq!(
        lesson(&e, &here)["open_task"]["text"],
        format!("Let's begin.\n\n{TASK}")
    );

    lessons::prompt(&e, "p-3", "x = 2 or x = 5");
    lessons::turn(
        &e,
        json!({"message": "answer", "answers": [{"items": [{"item": "task.roots", "mark": "right"}], "help": "none"}]}),
    );
    assert_eq!(v2::count(&e, "answers"), 1);
    assert!(lesson(&e, &here)["open_task"].is_null());
}

#[test]
fn the_lesson_command_prints_the_goal_and_the_open_task_and_writes_nothing() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    assert!(lesson(&e, &[]).is_null(), "no lesson yet");
    lesson_with_a_task(&e);
    let before = std::fs::read(e.workspace.join(".magnesium/record.sqlite")).unwrap();

    let printed = lesson(&e, &["--conversation", lessons::THREAD]);
    assert_eq!(printed["goal"], "m", "{printed}");
    assert_eq!(printed["open_task"]["kind"], "task");
    assert!(
        printed["open_task"]["text"]
            .as_str()
            .unwrap()
            .ends_with(TASK)
    );
    assert!(printed["open_task"]["posed_at_ms"].as_i64().is_some());
    assert_eq!(printed["open_task"]["whole_reply"], true);
    assert_eq!(lesson(&e, &[]), printed);
    assert!(lesson(&e, &["--conversation", "other"]).is_null());

    let text = e.command().arg("lesson").output().unwrap();
    let text = String::from_utf8(text.stdout).unwrap();
    assert!(
        text.starts_with("m\n") && text.contains("Open task:\n"),
        "{text}"
    );
    assert_eq!(
        std::fs::read(e.workspace.join(".magnesium/record.sqlite")).unwrap(),
        before,
        "the command changed the record"
    );
}

#[test]
fn a_lesson_an_earlier_version_opened_keeps_its_goal_and_goes_on_with_turn() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    old_store::message(&e, "o1", "learner", "what is b?");
    old_store::message(&e, "o2", "tutor", "b is the coefficient of x.");
    let shown = lesson(&e, &["--conversation", "old"]);
    assert_eq!(shown["goal"], "Learn coefficient roles");
    assert!(shown["last_day"].is_string(), "{shown}");
    assert!(shown["days_ago"].is_number(), "{shown}");
    let notice = v2::context(&v2::prompt(&e, "claude", "old", Some("n1"), "and c?"));
    assert!(notice.contains("call turn once"), "{notice}");
    v2::tool(&e, "claude", "old", "turn", json!({"message": "question"}));
    assert_eq!(
        v2::rows(
            &e,
            "SELECT m.text, m.origin FROM turns t JOIN messages m ON m.event_id = t.learner_event"
        ),
        [["and c?", "host_observed"].map(str::to_owned).to_vec()]
    );
}
