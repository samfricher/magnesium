use crate::support::{TestEnvironment, repo_root, run_hook_in_window, run_hook_off, v2};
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

fn with_transcript(e: &TestEnvironment, event: &str, id: &str, text: &str, lines: &[Value]) {
    let path = e.workspace.join("transcript.jsonl");
    let whole: Vec<String> = lines.iter().map(Value::to_string).collect();
    std::fs::write(&path, whole.join("\n")).unwrap();
    let mut input =
        json!({"session_id": THREAD, "cwd": e.workspace, "transcript_path": path, "prompt_id": id});
    let more = match event {
        "stop" => {
            json!({"hook_event_name": "Stop", "stop_hook_active": false, "last_assistant_message": text})
        }
        _ => json!({"hook_event_name": "UserPromptSubmit", "prompt": text}),
    };
    input
        .as_object_mut()
        .unwrap()
        .extend(more.as_object().unwrap().clone());
    let output = run_hook_off(e, event, input);
    assert!(output.status.success(), "{output:?}");
}

fn asides(e: &TestEnvironment) -> Vec<String> {
    rusqlite::Connection::open(e.workspace.join(".magnesium/record.sqlite"))
        .unwrap()
        .prepare("SELECT text FROM messages WHERE kind = 'aside' ORDER BY rowid")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

#[test]
fn help_in_a_question_box_a_reply_cut_short_or_a_second_ending_is_all_kept() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    prompt(&e, "p1", "/magnesium:learn price ceilings");
    turn(&e, json!({"message": "talk"}));
    let user = |id: &str| json!({"type": "user", "promptId": id, "message": {"content": "x"}});
    let words = |text: &str| json!({"type": "assistant", "message": {"content": [{"type": "text", "text": text}]}});
    let boxed = json!({"type": "assistant", "message": {"content": [{"type": "tool_use", "name": "AskUserQuestion",
        "input": {"questions": [{"question": "Who is short?", "options": [{"label": "Buyers", "description": "the price is too low"}]}]}}]}});
    let mut said = vec![user("p1"), boxed, words("Good.")];
    with_transcript(&e, "stop", "p1", "Good.", &said);
    assert_eq!(
        asides(&e),
        ["[A question box]\nWho is short?\n- Buyers: the price is too low"]
    );
    said.push(words("One more thing: count the unsold flats."));
    with_transcript(
        &e,
        "stop",
        "p1",
        "One more thing: count the unsold flats.",
        &said,
    );
    assert!(
        asides(&e)
            .iter()
            .any(|text| text.contains("count the unsold flats")),
        "{:?}",
        asides(&e)
    );
    said.push(user("p2"));
    with_transcript(&e, "user-prompt-submit", "p2", "why?", &said);
    let before = asides(&e).len();
    said.push(words("Because the first step is"));
    with_transcript(&e, "user-prompt-submit", "p3", "wait, let me try", &said);
    let kept = asides(&e);
    assert_eq!(kept.len(), before + 1, "{kept:?}");
    assert_eq!(kept.last().unwrap(), "Because the first step is");

    let notice = "<task-notification>the planner is done</task-notification>";
    said.extend([user("p3"), user("p4"), words("Look at who queues, and so")]);
    with_transcript(&e, "user-prompt-submit", "p5", notice, &said);
    let kept = asides(&e);
    assert_eq!(kept.len(), before + 2, "{kept:?}");
    assert_eq!(kept.last().unwrap(), "Look at who queues, and so");
    with_transcript(&e, "user-prompt-submit", "p6", "ok", &said);
    assert_eq!(asides(&e).len(), before + 2, "each is kept once");
}

#[test]
fn a_new_conversation_in_the_window_is_kept_from_its_first_message_once_a_course_is_under_way() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    let messages = || -> i64 {
        rusqlite::Connection::open(e.workspace.join(".magnesium/record.sqlite"))
            .and_then(|db| db.query_row("SELECT count(*) FROM messages", [], |r| r.get(0)))
            .unwrap_or(0)
    };
    let in_window = |thread: &str, id: &str| {
        let input = json!({"session_id": thread, "cwd": e.workspace, "hook_event_name": "UserPromptSubmit", "prompt": "explain rent caps", "prompt_id": id});
        v2::context(&run_hook_in_window(&e, "user-prompt-submit", input))
    };
    in_window("first", "q1");
    assert_eq!(messages(), 0, "nothing is kept before there is a course");
    prompt(&e, "p1", "/magnesium:learn price ceilings");
    turn(&e, json!({"message": "talk"}));
    let before = messages();
    let notice = in_window("second", "q2");
    assert!(notice.contains("A lesson is active"), "{notice}");
    assert_eq!(messages(), before + 1);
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
        notice.contains("Over, with no mark on the record: Midterm (m)"),
        "{notice}"
    );
    assert!(!notice.contains("Drawn by lot"), "{notice}");
    turn(
        &e,
        json!({"message": "talk", "target": "m", "test_mark": "m 31/40"}),
    );
    assert_eq!(read_by_the_yardstick(&e)["marks"], json!([[31.0, 40.0]]));
}

#[test]
fn every_drawn_question_reaches_the_tutor_however_much_the_learner_asked_for() {
    let mut e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    let test_day = chrono::Local::now().date_naive() + chrono::Days::new(20);
    let titles = [
        "Variance of a linear combination of two dependent variables",
        "Bias of the sample maximum as an estimator of the upper end",
        "Consistency of an estimator by Chebyshev's inequality",
        "Mean squared error split into bias and variance",
        "Confidence interval for a mean with unknown variance",
        "Likelihood ratio test for a normal mean",
    ];
    let (mut items, mut links, mut scope) = (Vec::new(), Vec::new(), Vec::new());
    for (n, title) in titles.iter().enumerate() {
        items.push(json!({"kind": "idea", "title": title, "ref": format!("idea-{n}")}));
        items.push(json!({"kind": "question", "title": format!("Midterm 2024, question {}: {title}, with the working shown", n + 1), "ref": format!("mt24-q{n}"), "marks": 6}));
        links.push(
            json!({"item": format!("outline.mt24-q{n}"), "uses": [format!("outline.idea-{n}")]}),
        );
        scope.push(json!({"ref": format!("outline.idea-{n}"), "state": "in"}));
    }
    v2::tool(
        &e,
        "claude",
        "map",
        "course_map",
        json!({"action": "write", "target": "m", "facts": {"label": "Midterm", "at": format!("{test_day} 12:00"), "hours": 40, "hours_said": "about two hours a day, forty in all"}, "items": items, "links": links, "scope": scope}),
    );
    let wishes = [
        "Always answer me in short sentences, and when you set a problem write it with the numbers on their own line so I can copy it. Give units every time and use metric only. When I get something wrong, tell me which line went wrong first.",
        "Never use the word simply, never tell me that something is easy, and never start a reply by saying what a good question it was. If I ask for the full solution, give the full solution with every step shown.",
    ];
    prompt(
        &e,
        "p1",
        &format!("/magnesium:learn estimators. {}", wishes.join(" ")),
    );
    turn(
        &e,
        json!({"message": "talk", "target": "m",
               "standing": wishes.map(|words| json!({"words": words})),
               "reply": {"explained": (0..6).map(|n| json!({"item": format!("outline.idea-{n}"), "form": "a case"})).collect::<Vec<_>>()}}),
    );
    stop(&e, "p1", "Here is how it goes.");
    e.move_ahead(1);
    let mut notice = prompt(&e, "p2", "I'm back");
    let lots: Vec<String> =
        rusqlite::Connection::open(e.workspace.join(".magnesium/record.sqlite"))
            .unwrap()
            .prepare("SELECT item FROM lots ORDER BY nth")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
    assert_eq!(lots.len(), 4);
    for (n, item) in lots.iter().enumerate() {
        assert!(notice.contains(&format!("stayed: {item}")), "{n}: {notice}");
        assert!(
            notice.contains("Always answer me") || notice.contains("Never use the word"),
            "{n}: {notice}"
        );
        let answers = if n == 0 {
            json!([])
        } else {
            json!([{"items": [{"item": lots[n - 1], "mark": "right"}], "help": "none", "source": "closed"}])
        };
        turn(
            &e,
            json!({"message": if n == 0 { "talk" } else { "answer" }, "target": "m", "answers": answers,
                   "reply": {"explained": [], "task": {"ref": format!("lot-{n}"), "items": [item], "posed": "new_setting"}}}),
        );
        stop(&e, &format!("p{}", n + 2), "A question.");
        notice = prompt(
            &e,
            &format!("p{}", n + 3),
            "My answer is 12, because the terms add.",
        );
    }
    assert!(!notice.contains("Drawn by lot"), "{notice}");
}
