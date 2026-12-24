use crate::support::lesson::{Lesson, marked, with};
use crate::support::mcp::{McpClient, fits_output_schema};
use serde_json::{Value, json};

fn opening(reference: &str, item: &str, value: &str) -> Value {
    json!({"ref": reference, "items": [item], "text": format!("Find {value}."), "key": value, "check_expr": value})
}

fn pose(reference: &str, item: &str) -> Value {
    json!({"explained": [], "task": {"ref": reference, "items": [item], "posed": "as_source"}})
}

fn says(item: &str, mark: &str, expr: &str) -> Value {
    with(marked(item, mark), json!({"expr": expr}))
}

fn expected(told: &Value) -> Option<&str> {
    let line = told["recheck"].as_str()?;
    let after = line.split("(expected ").nth(1)?;
    Some(&after[..after.find(')')?])
}

#[test]
fn a_check_questions_a_mark_it_disagrees_with_and_never_changes_it() {
    let l = Lesson::new();
    l.says("/magnesium:learn brackets");
    let task = |expr: &str| json!({"explained": [], "task": with(pose("q", "mean")["task"].clone(), json!({"check_expr": expr}))});
    let refused = l.refused(json!({"message": "talk", "reply": task("(x+1")}));
    assert!(
        refused.contains("nothing of this turn was recorded"),
        "{refused}"
    );
    assert_eq!(l.rows("SELECT count(*) FROM turns")[0][0], 0);
    for (mark, given, questioned) in [
        ("right", "x^2+2x+1", false),
        ("right", "x^2+1", true),
        ("wrong", "x^2+2x+1", true),
        ("wrong", "x^2+1", false),
        ("partly", "x squared and a bit", false),
    ] {
        l.teaches(task("(x+1)**2"));
        l.replies("Expand (x+1)^2.");
        l.says(given);
        let told = l.answers(says("mean", mark, given));
        assert_eq!(
            told["recheck"].is_string(),
            questioned,
            "{mark} {given}: {told}"
        );
        let kept = l.rows("SELECT mark FROM marks ORDER BY answer_no DESC LIMIT 1");
        assert_eq!(kept[0][0], mark);
        l.replies("Noted.");
        l.says("again");
    }
}

#[test]
fn an_answer_is_held_to_the_check_of_its_own_question_whatever_else_shares_its_name() {
    let l = Lesson::new();
    l.says("/magnesium:learn halving");
    let sheet = [
        opening("Q1", "halving", "3"),
        opening("Q2", "adding", "5"),
        opening("Q3", "halving", "7"),
    ];
    l.turn(json!({"message": "talk", "opening": sheet, "reply": pose("Q1", "halving")}));
    l.replies("Q1.");
    let other = Lesson::beside(&l, "other");
    other.says("/magnesium:learn halving again");
    other.turn(json!({"message": "talk", "opening": [opening("Q1", "halving", "9")], "reply": pose("Q1", "halving")}));
    other.replies("Q1.");
    l.says("x = 4");
    let answers = |item: &str| json!([says(item, "right", "4")]);
    let told = l.turn(
        json!({"message": "answer", "answers": answers("halving"), "reply": pose("Q2", "adding")}),
    );
    assert_eq!(expected(&told), Some("3"), "not the other lesson's: {told}");
    l.replies("Q2.");
    l.says("x = 4");
    let told = l.turn(
        json!({"message": "answer", "answers": answers("adding"), "reply": pose("Q3", "halving")}),
    );
    assert_eq!(expected(&told), Some("5"), "{told}");
    l.replies("Q3.");
    l.says("x = 4");
    let next = [opening("Q3", "halving", "8")];
    let told = l.turn(json!({"message": "answer", "answers": answers("halving"), "opening": next, "reply": pose("Q3", "halving")}));
    assert_eq!(
        expected(&told),
        Some("7"),
        "not the next task's under the same name: {told}"
    );
    l.replies("Q3 again.");
    l.says("x = 4, and the other is 1");
    let paper = [
        with(says("halving", "right", "4"), json!({"ref": "Q3"})),
        with(
            marked("adding", "right"),
            json!({"ref": "P2", "posed": "as_source"}),
        ),
    ];
    let step =
        json!([{"item": "dividing", "saw": "used", "words": "divided both", "in_answer": "Q3"}]);
    let told = l.turn(json!({"message": "answer", "answers": paper, "noticed": step, "reply": pose("Q4", "adding")}));
    assert_eq!(expected(&told), Some("8"), "{told}");
    let seen_in =
        l.rows("SELECT a.ref FROM observations o JOIN answers a ON a.answer_no = o.answer_no");
    assert_eq!(seen_in, [[json!("Q3")]]);
}

#[test]
fn what_turn_and_compute_answer_fits_the_shape_they_declare() {
    let l = Lesson::new();
    l.says("/magnesium:learn means");
    let mut client = McpClient::spawn_claude(&l.e, &[("CLAUDE_CODE_SESSION_ID", "lesson")]);
    client.initialize();
    let listed = client.request(2, "tools/list", json!({}))["result"]["tools"].take();
    let tools = listed.as_array().unwrap();
    let declares: Vec<&Value> = tools
        .iter()
        .filter(|tool| !tool["outputSchema"].is_null())
        .collect();
    assert_eq!(declares.len(), 2, "turn and compute");
    let task = json!({"ref": "q", "items": ["mean"], "posed": "as_source"});
    let turn = json!({"message": "talk", "reply": {"explained": ["mode"], "task": task}});
    for (tool, arguments) in declares
        .into_iter()
        .zip([turn, json!({"code": "print(6 * 7)"})])
    {
        let called = client.request(
            3,
            "tools/call",
            json!({"name": tool["name"], "arguments": arguments}),
        );
        let text = called["result"]["content"][0]["text"].as_str().unwrap();
        let told: Value = serde_json::from_str(text).unwrap();
        assert_eq!(called["result"]["structuredContent"], told);
        fits_output_schema(&tool["outputSchema"], &told).unwrap();
    }
}
