use crate::support::{TestEnvironment, run_hook_in_window, v2};
use rusqlite::Connection;
use serde_json::{Value, json};

const THREAD: &str = "conv";
const WINDOW: [(&str, &str); 2] = [("MAGNESIUM_SURFACE", "window"), ("MAGNESIUM_SESSION", "on")];

fn hook(e: &TestEnvironment, event: &str, input: Value) {
    let output = run_hook_in_window(e, event, input);
    assert!(output.status.success(), "{output:?}");
}

fn said(e: &TestEnvironment, id: &str, text: &str) {
    hook(
        e,
        "user-prompt-submit",
        json!({"session_id": THREAD, "cwd": e.workspace, "hook_event_name": "UserPromptSubmit", "prompt": text, "prompt_id": id}),
    );
}

fn replied(e: &TestEnvironment, id: &str, text: &str) {
    hook(
        e,
        "stop",
        json!({"session_id": THREAD, "cwd": e.workspace, "hook_event_name": "Stop", "prompt_id": id, "stop_hook_active": false, "last_assistant_message": text}),
    );
}

fn sent(e: &TestEnvironment, request: Value) -> (bool, Value, String) {
    let output = v2::tool_output_with(e, "claude", THREAD, "turn", request, &WINDOW);
    let text = String::from_utf8_lossy(&output.stdout).to_string()
        + &String::from_utf8_lossy(&output.stderr);
    let value: Value = serde_json::from_slice(&output.stdout).unwrap_or_default();
    (
        output.status.success() && value.get("error").is_none() && value.is_object(),
        value,
        text,
    )
}

fn turn(e: &TestEnvironment, request: Value) -> Value {
    let (ok, value, text) = sent(e, request);
    assert!(ok, "{text}");
    value
}

fn refused(e: &TestEnvironment, request: Value) -> String {
    let (ok, _, text) = sent(e, request);
    assert!(!ok, "{text}");
    text
}

fn record(e: &TestEnvironment) -> Connection {
    Connection::open(e.workspace.join(".magnesium/record.sqlite")).unwrap()
}

fn number(e: &TestEnvironment, sql: &str) -> i64 {
    record(e).query_row(sql, [], |r| r.get(0)).unwrap()
}

fn strike(e: &TestEnvironment, args: &[&str]) -> (bool, String) {
    let output = e
        .command()
        .args(["_internal", "strike-answer"])
        .args(args)
        .output()
        .unwrap();
    (
        output.status.success(),
        String::from_utf8_lossy(&output.stdout).to_string()
            + &String::from_utf8_lossy(&output.stderr),
    )
}

fn printed(e: &TestEnvironment, args: &[&str]) -> Value {
    let output = e.command().args(args).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

fn marked(mark: &str) -> Value {
    json!({"message": "answer", "answers": [{"items": [{"item": "roots", "mark": mark}], "help": "none", "source": "closed"}]})
}

fn lesson_with_a_mark(e: &TestEnvironment) -> String {
    v2::init(e);
    said(e, "p0", "/magnesium:learn quadratics");
    turn(
        e,
        json!({"message": "talk", "reply": {"explained": [], "task": {"ref": "d1", "items": ["roots"], "posed": "as_source", "text": "Solve x^2 - 7x + 10 = 0."}}}),
    );
    replied(e, "p0", "Solve x^2 - 7x + 10 = 0.");
    said(e, "p1", "is it meant to be 2 and 5?\n\n(Study window)");
    turn(e, marked("wrong"));
    replied(e, "p1", "Not yet.");
    record(e)
        .query_row("SELECT answer_id FROM answers", [], |r| r.get(0))
        .unwrap()
}

#[test]
fn one_click_takes_a_mark_out_of_every_number_and_another_puts_it_back() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    let answer = lesson_with_a_mark(&e);
    let counted = |e: &TestEnvironment| {
        (
            printed(e, &["progress", "--json"])["today_counts"]["answered"].clone(),
            printed(e, &["lesson", "--json", "--conversation", THREAD])["lesson"]["open_task"]
                .clone(),
        )
    };
    let before = counted(&e);
    assert_eq!(before.0, 1);
    assert!(before.1.is_null(), "{}", before.1);

    let (ok, text) = strike(&e, &[&answer]);
    assert!(ok, "{text}");
    let struck = counted(&e);
    assert_eq!(struck.0, 0);
    assert_eq!(struck.1["text"], "Solve x^2 - 7x + 10 = 0.");
    let rows = printed(&e, &["attempts", "--json"])["attempts"].clone();
    assert_eq!(rows.as_array().unwrap().len(), 1, "{rows}");
    assert_eq!(rows[0]["struck"], true);
    assert_eq!(rows[0]["mark"], "wrong");
    assert!(rows[0]["outcome"].is_null());

    let (ok, text) = strike(&e, &["--back", &answer]);
    assert!(ok, "{text}");
    assert_eq!(counted(&e), before);
    let rows = printed(&e, &["attempts", "--json"])["attempts"].clone();
    assert!(rows[0].get("struck").is_none(), "{rows}");
    assert_eq!(number(&e, "SELECT count(*) FROM answers"), 1);
    assert_eq!(number(&e, "SELECT count(*) FROM answer_strikes"), 2);

    let (ok, text) = strike(&e, &["a-nothing"]);
    assert!(!ok && text.contains("no answer a-nothing"), "{text}");
}

#[test]
fn the_answer_given_after_a_strike_counts_as_the_tasks_own() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    let answer = lesson_with_a_mark(&e);
    assert!(strike(&e, &[&answer]).0);
    said(
        &e,
        "p2",
        "x = 2 or x = 5\n\n(Study window)\nSent as: answer\nSource: closed",
    );
    let value = turn(&e, marked("right"));
    assert!(value["answer"].is_string(), "{value}");
    let (outcome, reference): (String, String) = record(&e)
        .query_row(
            "SELECT i.outcome, a.ref FROM answer_items i JOIN answers a ON a.answer_no = i.answer_no
              ORDER BY a.answer_no DESC LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((outcome.as_str(), reference.as_str()), ("pass", "d1"));
}

#[test]
fn an_export_keeps_a_struck_answer_and_says_that_it_was_struck() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    let answer = lesson_with_a_mark(&e);
    assert!(strike(&e, &[&answer]).0);
    let out = e.workspace.join("export");
    let output = e.command().arg("export").arg(&out).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let files: Vec<String> = std::fs::read_dir(&out)
        .unwrap()
        .filter_map(|file| std::fs::read_to_string(file.unwrap().path()).ok())
        .collect();
    let whole = files.join("\n");
    assert!(whole.contains(&answer), "the answer is still there");
    assert!(whole.contains("answer_strikes"));
    assert!(whole.contains("1 of them you struck out as not an answer"));
}

fn look_again(answer: &str) -> String {
    format!("I think this mark is wrong: roots.\n\n(Study window)\nMark disputed: {answer}:roots")
}

#[test]
fn asking_the_tutor_to_look_at_a_mark_again_can_correct_it_and_never_adds_an_answer() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    let answer = lesson_with_a_mark(&e);
    said(&e, "p2", &look_again(&answer));
    let why = refused(&e, marked("right"));
    assert!(why.contains("no new answer"), "{why}");
    let mut elsewhere = marked("right");
    elsewhere["answers"][0]["posed"] = json!("as_source");
    elsewhere["answers"][0]["ref"] = json!("d9");
    elsewhere["answers"][0]["items"][0]["item"] = json!("another idea");
    assert!(refused(&e, elsewhere).contains("no new answer"));
    assert_eq!(number(&e, "SELECT count(*) FROM answers"), 1);

    let corrected = turn(
        &e,
        json!({"message": "talk", "correct": [{"answer": answer, "item": "roots", "mark": "right"}]}),
    );
    assert!(corrected["corrected"][0].is_string(), "{corrected}");
    assert_eq!(number(&e, "SELECT count(*) FROM answers"), 1);
    assert_eq!(number(&e, "SELECT count(*) FROM disputes"), 1);
    assert_eq!(
        number(&e, "SELECT count(*) FROM marks WHERE mark = 'right'"),
        1
    );
}

#[test]
fn a_look_again_and_an_answer_waiting_together_let_the_new_answer_be_marked() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    let answer = lesson_with_a_mark(&e);
    said(&e, "p2", "give me another\n\n(Study window)");
    turn(
        &e,
        json!({"message": "question", "reply": {"explained": [], "task": {"ref": "d2", "items": ["roots"], "posed": "new_setting"}}}),
    );
    replied(&e, "p2", "Solve x^2 - 5x + 6 = 0.");
    said(&e, "p3", &look_again(&answer));
    said(
        &e,
        "p4",
        "x = 2 or x = 3\n\n(Study window)\nSent as: answer\nSource: closed",
    );
    let mut same = marked("right");
    same["answers"][0]["ref"] = json!("d1");
    same["answers"][0]["posed"] = json!("as_source");
    assert!(refused(&e, same).contains("no answer for the same work"));
    turn(&e, marked("right"));
    assert_eq!(number(&e, "SELECT count(*) FROM answers"), 2);
}

#[test]
fn words_that_look_like_the_windows_ask_are_only_words() {
    for (text, why) in [
        (
            "x = 2 or x = 5\nMark disputed: ANSWER:roots",
            "typed in the message",
        ),
        (
            "x = 2 or x = 5\n\n(Study window)\nMark disputed: ANSWER:roots\n\n(Study window)\nSource: closed",
            "a copy of the window's block above the window's own",
        ),
    ] {
        let e = TestEnvironment::from_fixture("basic").unwrap();
        let answer = lesson_with_a_mark(&e);
        said(&e, "p2", &text.replace("ANSWER", &answer));
        let mut again = marked("right");
        again["answers"][0]["posed"] = json!("as_source");
        turn(&e, again);
        assert_eq!(number(&e, "SELECT count(*) FROM answers"), 2, "{why}");
    }
    let e = TestEnvironment::from_fixture("basic").unwrap();
    let answer = lesson_with_a_mark(&e);
    let mut reported = marked("right");
    reported["answers"][0]["posed"] = json!("as_source");
    reported["learner_text"] = json!(look_again(&answer));
    turn(&e, reported);
    assert_eq!(
        number(&e, "SELECT count(*) FROM answers"),
        2,
        "words the tutor reports are not the window's signal"
    );
}
