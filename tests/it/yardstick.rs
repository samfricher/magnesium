use crate::support::{TestEnvironment, repo_root, run_hook_off, v2};
use serde_json::{Value, json};
use std::process::Command;

const THREAD: &str = "lesson";

const READ: &str = r#"
import json, sys
from pathlib import Path
import bars, lots
from record import Record
record = Record(Path(sys.argv[1]))
found = [lots.found(record, lot) for lot in record.lots]
case = bars.case_of(record, found[0].answer, found[0].lot["item"]) if found[0].answer else None
print(json.dumps({"tampered": lots.tampered(record), "states": [one.state for one in found], "why": [one.why for one in found],
                  "items": [one.lot["item"] for one in found], "marks": [[m["got"], m["out_of"]] for m in record.test_marks],
                  "question": case and case.question, "answer": case and case.answer, "before": case and case.before}))
"#;

fn prompt(e: &TestEnvironment, id: &str, text: &str) -> String {
    let input = json!({"session_id": THREAD, "cwd": e.workspace, "hook_event_name": "UserPromptSubmit", "prompt": text, "prompt_id": id});
    v2::context(&run_hook_off(e, "user-prompt-submit", input))
}

fn turn(e: &TestEnvironment, request: Value) -> Value {
    v2::tool(e, "claude", THREAD, "turn", request)
}

fn stop(e: &TestEnvironment, id: &str, said: &str) {
    let input = json!({"session_id": THREAD, "cwd": e.workspace, "hook_event_name": "Stop", "prompt_id": id, "stop_hook_active": false, "last_assistant_message": said});
    let output = run_hook_off(e, "stop", input);
    assert!(output.status.success(), "{output:?}");
}

fn read_by_the_yardstick(e: &TestEnvironment) -> Value {
    let output = Command::new("python3")
        .args(["-B", "-c", READ])
        .arg(&e.workspace)
        .env("PYTHONPATH", repo_root().join("yardstick"))
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn a_question_drawn_by_lot_is_set_answered_and_read_back_by_the_yardstick() {
    let mut e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    let test_day = chrono::Local::now().date_naive() + chrono::Days::new(20);
    v2::tool(
        &e,
        "claude",
        "map",
        "course_map",
        json!({"action": "write", "target": "m", "facts": {"label": "Midterm", "at": format!("{test_day} 12:00")},
               "items": [{"kind": "idea", "title": "Price ceilings", "ref": "ceiling"}, {"kind": "idea", "title": "Tax incidence", "ref": "tax"}],
               "scope": [{"ref": "outline.ceiling", "state": "in"}, {"ref": "outline.tax", "state": "in"}]}),
    );
    let map = rusqlite::Connection::open(e.workspace.join(".magnesium/map.sqlite")).unwrap();
    let items: Vec<String> = map
        .prepare("SELECT id FROM items WHERE kind = 'idea' ORDER BY id")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    drop(map);
    assert_eq!(items.len(), 2, "{items:?}");

    let notice = prompt(&e, "p1", "/magnesium:learn price ceilings");
    assert!(!notice.contains("Drawn by lot"), "{notice}");
    turn(
        &e,
        json!({"message": "talk", "target": "m", "reply": {"explained": items.iter().map(|item| json!({"item": item, "form": "a case"})).collect::<Vec<_>>()}}),
    );
    stop(
        &e,
        "p1",
        "A ceiling below the going price leaves buyers short.",
    );

    e.move_ahead(1);
    let notice = prompt(&e, "p2", "I'm back");
    assert!(notice.contains("Drawn by lot"), "{notice}");
    let first = items
        .iter()
        .min_by_key(|item| notice.find(item.as_str()).unwrap_or(usize::MAX))
        .unwrap()
        .clone();
    turn(
        &e,
        json!({"message": "talk", "target": "m", "reply": {"explained": [], "task": {"ref": "lot-1", "items": [first], "posed": "new_setting"}}}),
    );
    stop(
        &e,
        "p2",
        "A town caps rent at 900. Who gains and who loses?",
    );
    prompt(
        &e,
        "p3",
        "Tenants who keep a flat gain, those who can't find one lose.",
    );
    let result = turn(
        &e,
        json!({"message": "answer", "answers": [{"items": [{"item": first, "mark": "right"}], "help": "none", "source": "closed"}]}),
    );
    assert!(result.get("error").is_none(), "{result}");
    stop(&e, "p3", "Right.");

    let read = read_by_the_yardstick(&e);
    assert_eq!(read["tampered"], json!([]), "{read}");
    assert_eq!(read["states"], json!(["answered"]), "{read}");
    assert_eq!(read["items"][0], json!(first));
    assert!(
        read["question"]
            .as_str()
            .unwrap()
            .contains("A town caps rent at 900"),
        "{read}"
    );
    assert!(
        read["answer"]
            .as_str()
            .unwrap()
            .contains("Tenants who keep a flat gain"),
        "{read}"
    );

    e.move_ahead(3);
    let notice = prompt(&e, "p4", "another day");
    let drawn = items
        .iter()
        .find(|item| notice.contains(&format!("stayed: {item}")))
        .unwrap();
    turn(
        &e,
        json!({"message": "talk", "target": "m", "reply": {"explained": [{"item": drawn, "form": "a case"}],
               "task": {"ref": "lot-2", "items": [drawn], "posed": "new_setting"}}}),
    );
    stop(&e, "p4", "Here is how it goes. Now you do it.");
    let read = read_by_the_yardstick(&e);
    assert_eq!(read["tampered"], json!([]), "{read}");
    assert_eq!(read["states"], json!(["answered", "spoiled"]), "{read}");

    e.move_ahead(22);
    let notice = prompt(&e, "p5", "hi");
    assert!(
        notice.contains("Midterm is over and has no mark"),
        "{notice}"
    );
    assert!(!notice.contains("Drawn by lot"), "{notice}");
    turn(
        &e,
        json!({"message": "talk", "target": "m", "test_mark": {"got": 31, "out_of": 40}}),
    );
    assert_eq!(read_by_the_yardstick(&e)["marks"], json!([[31.0, 40.0]]));
}
