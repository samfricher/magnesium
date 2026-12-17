use crate::support::mcp::{McpClient, fits_output_schema};
use crate::support::{TestEnvironment, run_hook_off, v2};
use rusqlite::Connection;
use serde_json::{Value, json};

const THREAD: &str = "lesson";

fn prompt(e: &TestEnvironment, id: &str, text: &str) {
    let input = json!({"session_id": THREAD, "cwd": e.workspace, "hook_event_name": "UserPromptSubmit", "prompt": text, "prompt_id": id});
    let output = run_hook_off(e, "user-prompt-submit", input);
    assert!(output.status.success(), "{output:?}");
}

fn turn(e: &TestEnvironment, request: Value) -> Value {
    let result = v2::tool(e, "claude", THREAD, "turn", request.clone());
    if std::env::var_os("MAGNESIUM_SHOW_TURNS").is_some() {
        let mut shown = result.clone();
        if let Some(fields) = shown.as_object_mut() {
            fields.remove("guidance");
            fields.remove("state");
        }
        eprintln!("REQUEST {request}\nRESULT {shown}\n");
    }
    result
}

fn refused(e: &TestEnvironment, request: Value) -> String {
    let output = v2::tool_output(e, "claude", THREAD, "turn", request);
    String::from_utf8_lossy(&output.stdout).to_string() + &String::from_utf8_lossy(&output.stderr)
}

fn stop(e: &TestEnvironment, id: &str, said: &str) {
    let input = json!({"session_id": THREAD, "cwd": e.workspace, "hook_event_name": "Stop", "prompt_id": id, "stop_hook_active": false, "last_assistant_message": said});
    let output = run_hook_off(e, "stop", input);
    assert!(output.status.success(), "{output:?}");
}

fn record(e: &TestEnvironment) -> Connection {
    Connection::open(e.workspace.join(".magnesium/record.sqlite")).unwrap()
}

fn count(e: &TestEnvironment, sql: &str) -> i64 {
    record(e).query_row(sql, [], |r| r.get(0)).unwrap()
}

fn sympy(e: &TestEnvironment) -> bool {
    let found = v2::tool(
        e,
        "claude",
        THREAD,
        "compute",
        json!({"code": "import sympy\nprint('here')\n"}),
    );
    found["ok"] == true
}

fn answer(mark: &str, expr: Option<&str>) -> Value {
    let mut answer = json!({"items": [{"item": "mean", "mark": mark, "note": "TUTOR-NOTE-ON-THE-MISS"}], "help": "none", "source": "closed"});
    if mark == "right" {
        answer["items"][0].as_object_mut().unwrap().remove("note");
    }
    if let Some(expr) = expr {
        answer["expr"] = json!(expr);
    }
    answer
}

fn task(reference: &str, text: &str, check_expr: &str) -> Value {
    json!({"ref": reference, "items": ["mean"], "posed": "as_source", "text": text, "check_expr": check_expr})
}

fn outcomes(e: &TestEnvironment) -> Vec<(String, String, String)> {
    let db = record(e);
    let mut statement = db
        .prepare("SELECT a.answer_id, i.mark, i.outcome FROM answer_items i JOIN answers a ON a.answer_no = i.answer_no ORDER BY i.rowid")
        .unwrap();
    statement
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

#[test]
fn a_check_written_with_a_task_gives_a_verdict_on_the_answer_and_never_changes_the_mark() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    if !sympy(&e) {
        return;
    }
    prompt(&e, "p1", "/magnesium:learn expanding brackets");
    let broken = refused(
        &e,
        json!({"message": "talk", "reply": {"explained": [], "task": task("expand.q1", "Expand (x+1)^2.", "(x+1")}}),
    );
    assert!(
        broken.contains("the check on task expand.q1 was refused")
            && broken.contains("nothing of this turn was recorded")
            && broken.contains("check_expr did not evaluate")
            && broken.contains("not the learner"),
        "{broken}"
    );
    assert_eq!(count(&e, "SELECT count(*) FROM turns"), 0);
    let both = refused(
        &e,
        json!({"message": "talk", "reply": {"explained": [], "task": {"ref": "expand.q1", "items": ["mean"], "posed": "as_source", "check_expr": "1", "check_script": "expected = '1'"}}}),
    );
    assert!(
        both.contains("check_expr or check_script, not both"),
        "{both}"
    );

    let posed = turn(
        &e,
        json!({"message": "talk", "reply": {"explained": ["mean"], "task": task("expand.q1", "Expand (x+1)^2.", "(x+1)**2")}}),
    );
    assert!(posed.get("recheck").is_none(), "{posed}");
    stop(&e, "p1", "Expand (x+1)^2.");
    let (kind, source, expected, words): (String, String, String, String) = record(&e)
        .query_row(
            "SELECT c.kind, c.source, c.expected, w.text FROM checks c JOIN tasks k ON k.task_no = c.task_no
               JOIN task_words w ON w.task_no = k.task_no WHERE k.ref = 'expand.q1'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap();
    assert_eq!(
        (
            kind.as_str(),
            source.as_str(),
            expected.as_str(),
            words.as_str()
        ),
        ("expr", "(x+1)**2", "(x + 1)**2", "Expand (x+1)^2.")
    );

    prompt(&e, "p2", "x^2+2x+1");
    let passed = turn(
        &e,
        json!({"message": "answer", "answers": [answer("right", Some("x^2+2x+1"))],
               "reply": {"explained": [], "task": task("half.q1", "What is 3/6 in lowest terms?", "Rational(1, 2)")}}),
    );
    assert!(passed.get("recheck").is_none(), "{passed}");
    stop(&e, "p2", "Right. What is 3/6 in lowest terms?");

    prompt(&e, "p3", "2/5");
    let clashed = turn(
        &e,
        json!({"message": "answer", "answers": [answer("right", Some("2/5"))],
               "reply": {"explained": [], "task": task("cutoff.q1", "Give the mean of 1, 2 and 4 to two places.", "Rational(7, 3)")}}),
    );
    let recheck = clashed["recheck"]
        .as_str()
        .unwrap_or_else(|| panic!("{clashed}"));
    assert!(
        recheck.contains("marked right")
            && recheck.contains("does not equal the pre-committed check (expected 1/2)")
            && recheck.contains("Re-read the learner's working")
            && recheck.contains("send correct"),
        "{recheck}"
    );
    assert_eq!(recheck.lines().count(), 1, "{recheck}");
    assert!(
        clashed["recorded"][0]
            .as_str()
            .is_some_and(|line| line.contains("mean right")),
        "the verdict did not change what was recorded: {clashed}"
    );
    let wrong_id = clashed["answer"].as_str().unwrap().to_owned();
    let before = outcomes(&e);
    assert_eq!(before.len(), 2);
    assert_eq!(before[0].1, "right");
    assert_eq!(
        (before[1].1.as_str(), before[1].2.as_str()),
        (before[0].1.as_str(), before[0].2.as_str()),
        "a failing verdict leaves the mark and the outcome as the tutor gave them"
    );

    let corrected = turn(
        &e,
        json!({"correct": [{"answer": wrong_id, "item": "mean", "mark": "wrong", "note": "did not reduce 3/6"}]}),
    );
    assert_eq!(corrected["turn"], clashed["turn"], "{corrected}");
    assert!(
        corrected["corrected"].to_string().contains("wrong"),
        "{corrected}"
    );
    assert!(corrected.get("recheck").is_none(), "{corrected}");
    stop(
        &e,
        "p3",
        "I marked that too fast: 3/6 is 1/2. Give the mean of 1, 2 and 4 to two places.",
    );

    prompt(
        &e,
        "p4",
        "it is a bit over two, I did not finish the division",
    );
    let prose = turn(
        &e,
        json!({"message": "answer", "answers": [answer("partly", Some("a bit over two"))],
               "reply": {"explained": [], "task": task("cutoff.q2", "Give the mean of 1, 2 and 4 to two places.", "Rational(7, 3)")}}),
    );
    assert!(prose.get("recheck").is_none(), "{prose}");
    stop(&e, "p4", "Finish it: 7/3 to two places.");

    prompt(&e, "p5", "2.33");
    let rounded = turn(
        &e,
        json!({"message": "answer", "answers": [answer("wrong", Some("2.33"))]}),
    );
    let recheck = rounded["recheck"]
        .as_str()
        .unwrap_or_else(|| panic!("{rounded}"));
    assert!(
        recheck.contains("marked wrong") && recheck.contains("equals the pre-committed check"),
        "{recheck}"
    );
    assert!(
        rounded["recorded"][0]
            .as_str()
            .is_some_and(|line| line.contains("mean wrong")),
        "a passing verdict does not turn a wrong mark into a pass: {rounded}"
    );
    stop(&e, "p5", "That is right after all.");

    prompt(&e, "p6", "ok what next");
    let plain = turn(&e, json!({"message": "talk"}));
    assert!(plain.get("recheck").is_none(), "{plain}");

    let db = record(&e);
    let verdicts: Vec<(String, String)> = db
        .prepare("SELECT given, verdict FROM answer_checks ORDER BY answer_no")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(
        verdicts,
        [
            ("x^2+2x+1".to_owned(), "pass".to_owned()),
            ("2/5".to_owned(), "fail".to_owned()),
            ("a bit over two".to_owned(), "error".to_owned()),
            ("2.33".to_owned(), "pass".to_owned()),
        ]
    );
    for table in ["task_words", "checks", "answer_checks"] {
        for sql in [
            format!("DELETE FROM {table}"),
            format!("UPDATE {table} SET at_ms = 0"),
        ] {
            assert!(db.execute(&sql, []).is_err(), "{sql}");
        }
    }
}

#[test]
fn a_disputed_mark_goes_back_to_the_tutor_alone_and_old_second_markings_stay_readable() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    prompt(&e, "p1", "/magnesium:learn expanding brackets");
    turn(
        &e,
        json!({"message": "talk", "reply": {"explained": ["mean"], "task": {"ref": "expand.q1", "items": ["mean"], "posed": "as_source", "text": "Expand (x+1)^2."}}}),
    );
    stop(&e, "p1", "Expand (x+1)^2.");
    prompt(&e, "p2", "x^2+2x-1");
    let marked = turn(
        &e,
        json!({"message": "answer", "answers": [answer("wrong", None)]}),
    );
    let id = marked["answer"].as_str().unwrap().to_owned();
    stop(&e, "p2", "Check the last term.");
    prompt(&e, "p3", "No, I think my answer was right");
    let disputed = turn(
        &e,
        json!({"message": "talk", "dispute": [{"item": "mean"}]}),
    );
    assert!(
        disputed["disputed"]["marks"][0]
            .as_str()
            .is_some_and(|line| line.contains(&id) && line.contains("marked wrong")),
        "{disputed}"
    );
    assert_eq!(count(&e, "SELECT count(*) FROM disputes"), 1);
    let gone = refused(
        &e,
        json!({"second": [{"answer": id, "verdict": "right", "reason": "x"}]}),
    );
    assert!(gone.contains("second"), "{gone}");

    let db = record(&e);
    db.execute(
        "INSERT INTO second_opinions(answer_no, dispute_no, verdict, reason, at_ms) VALUES(1, 1, 'wrong', 'the constant term', 1)",
        [],
    )
    .unwrap();
    let read = v2::tool(
        &e,
        "claude",
        THREAD,
        "record",
        json!({"action": "query", "sql": "SELECT verdict, reason FROM second_opinions"}),
    );
    assert_eq!(
        read["rows"][0],
        json!(["wrong", "the constant term"]),
        "{read}"
    );
    for sql in [
        "DELETE FROM second_opinions",
        "UPDATE second_opinions SET reason = ''",
    ] {
        assert!(db.execute(sql, []).is_err(), "{sql}");
    }
}

#[test]
fn turn_and_compute_answer_with_a_structured_result_that_is_the_result_itself() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    prompt(&e, "p1", "/magnesium:learn means");
    let mut client = McpClient::spawn_claude(&e, &[("CLAUDE_CODE_SESSION_ID", THREAD)]);
    client.initialize();
    let listed = client.request(2, "tools/list", json!({}));
    let tools = listed["result"]["tools"].as_array().unwrap();
    let declaring: Vec<&str> = tools
        .iter()
        .filter(|tool| tool.get("outputSchema").is_some())
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    assert_eq!(declaring, ["turn", "compute"]);
    let size = serde_json::to_string(tools).unwrap().len();
    assert!(size < 26_000, "tools/list is {size} bytes");

    for (id, name, arguments) in [
        (3, "turn", json!({"message": "talk"})),
        (4, "compute", json!({"code": "print(6 * 7)"})),
    ] {
        let response = client.request(
            id,
            "tools/call",
            json!({"name": name, "arguments": arguments}),
        );
        let result = &response["result"];
        assert_ne!(result["isError"], true, "{response}");
        let text: Value =
            serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(result["structuredContent"], text, "{name}");
        let schema = tools
            .iter()
            .find(|tool| tool["name"] == name)
            .map(|tool| &tool["outputSchema"])
            .unwrap();
        fits_output_schema(schema, &text).unwrap_or_else(|why| panic!("{name}: {why}"));
        assert!(text.get("other").is_none(), "{name}: {text}");
    }

    let refused = client.request(
        5,
        "tools/call",
        json!({"name": "compute", "arguments": {"code": ""}}),
    );
    assert_eq!(refused["result"]["isError"], true, "{refused}");
    assert!(
        refused["result"].get("structuredContent").is_none(),
        "{refused}"
    );
    let plain = client.request(
        6,
        "tools/call",
        json!({"name": "context", "arguments": {"action": "instructions", "host": "claude", "stage": "lesson"}}),
    );
    assert_ne!(plain["result"]["isError"], true, "{plain}");
    assert!(
        plain["result"].get("structuredContent").is_none(),
        "{plain}"
    );
    drop(client);
}

#[test]
fn a_record_from_before_checks_gains_their_tables_and_loses_nothing() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    prompt(&e, "p1", "/magnesium:learn means");
    turn(
        &e,
        json!({"message": "talk", "reply": {"explained": [], "task": {"ref": "mean.q1", "items": ["mean"], "posed": "as_source"}}}),
    );
    stop(&e, "p1", "Find the mean of 1 and 0.");
    {
        let db = record(&e);
        db.execute_batch(
            "DROP TABLE second_opinions; DROP TABLE answer_checks; DROP TABLE checks; DROP TABLE task_words;
             CREATE TABLE second_marks(answer_no INTEGER, item TEXT, mark TEXT);
             INSERT INTO second_marks VALUES(1, 'mean', 'right');
             UPDATE meta SET value = '4' WHERE key = 'version';",
        )
        .unwrap();
    }
    prompt(&e, "p2", "0.5");
    let mut next = json!({"ref": "mean.q2", "items": ["mean"], "posed": "as_source", "text": "Find the mean of 2 and 4."});
    if sympy(&e) {
        next["check_expr"] = json!("3");
    }
    turn(
        &e,
        json!({"message": "answer", "answers": [answer("right", None)], "reply": {"explained": [], "task": next}}),
    );
    let db = record(&e);
    let (version, turns, tasks, words, old): (String, i64, i64, i64, i64) = db
        .query_row(
            "SELECT (SELECT value FROM meta WHERE key = 'version'), (SELECT count(*) FROM turns),
                    (SELECT count(*) FROM tasks), (SELECT count(*) FROM task_words),
                    (SELECT count(*) FROM second_marks)",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .unwrap();
    assert_eq!(
        (version.as_str(), turns, tasks, words, old),
        ("10", 2, 2, 1, 1)
    );
    let strict: Vec<(String, bool)> = db
        .prepare("SELECT name, strict FROM pragma_table_list WHERE name IN ('task_words', 'checks', 'answer_checks', 'second_opinions') ORDER BY name")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(
        strict,
        [
            ("answer_checks".to_owned(), true),
            ("checks".to_owned(), true),
            ("second_opinions".to_owned(), true),
            ("task_words".to_owned(), true)
        ]
    );
}

#[test]
fn a_name_used_again_in_a_sitting_is_not_judged_by_the_check_of_the_question_before_it() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    if !sympy(&e) {
        return;
    }
    let pose_as = |item: &str, posed: &str| json!({"explained": [], "task": {"ref": "Q1", "items": [item], "posed": posed}});
    let pose = |item: &str| pose_as(item, "as_source");
    let says = |item: &str, expr: &str| json!([{"items": [{"item": item, "mark": "right"}], "help": "none", "source": "closed", "expr": expr}]);
    prompt(&e, "p1", "/magnesium:learn two sheets");
    turn(
        &e,
        json!({"message": "talk",
            "opening": [{"ref": "Q1", "items": ["halving"], "text": "Solve 2x = 6.", "key": "x = 3", "check_expr": "3"}],
            "reply": pose("halving")}),
    );
    stop(&e, "p1", "Q1. Solve 2x = 6.");
    prompt(&e, "p2", "x = 4");
    let own = turn(
        &e,
        json!({"message": "answer", "answers": says("halving", "4"), "reply": pose("adding")}),
    );
    assert!(
        own["recheck"]
            .as_str()
            .is_some_and(|words| words.contains("expected 3")),
        "{own}"
    );
    stop(&e, "p2", "The next sheet. Q1. Solve x - 4 = 1.");
    prompt(&e, "p3", "x = 5");
    let other = turn(
        &e,
        json!({"message": "answer", "answers": says("adding", "5"), "reply": pose_as("halving", "new_setting")}),
    );
    assert!(
        other.get("recheck").is_none(),
        "no check was written for this question: {other}"
    );
    stop(&e, "p3", "Q1 again, in a new form. Solve x/2 = 7.");
    prompt(&e, "p4", "x = 14");
    let form = turn(
        &e,
        json!({"message": "answer", "answers": says("halving", "14"), "reply": {"explained": []}}),
    );
    assert!(form.get("recheck").is_none(), "nor for this form: {form}");
    assert_eq!(count(&e, "SELECT count(*) FROM answer_checks"), 1);
}

fn prompt_in(e: &TestEnvironment, thread: &str, id: &str, text: &str) {
    let input = json!({"session_id": thread, "cwd": e.workspace, "hook_event_name": "UserPromptSubmit", "prompt": text, "prompt_id": id});
    let output = run_hook_off(e, "user-prompt-submit", input);
    assert!(output.status.success(), "{output:?}");
}

fn stop_in(e: &TestEnvironment, thread: &str, id: &str, said: &str) {
    let input = json!({"session_id": thread, "cwd": e.workspace, "hook_event_name": "Stop", "prompt_id": id, "stop_hook_active": false, "last_assistant_message": said});
    let output = run_hook_off(e, "stop", input);
    assert!(output.status.success(), "{output:?}");
}

fn verdicts(e: &TestEnvironment) -> Vec<(String, String, Option<String>)> {
    record(e)
        .prepare("SELECT given, verdict, expected FROM answer_checks ORDER BY answer_no")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

fn says(item: &str, expr: &str) -> Value {
    json!([{"items": [{"item": item, "mark": "right"}], "help": "none", "source": "closed", "expr": expr}])
}

#[test]
fn an_answer_is_checked_when_the_same_call_writes_the_next_task_under_its_name() {
    for paper in [false, true] {
        let e = TestEnvironment::from_fixture("basic").unwrap();
        v2::init(&e);
        if !sympy(&e) {
            return;
        }
        let task = |sheet: &str| {
            let reference = if paper { sheet } else { "Q1" };
            json!({"explained": [], "task": {"ref": reference, "items": ["halving"], "posed": "as_source"}})
        };
        let opening = |text: &str, value: &str| json!([{"ref": "Q1", "items": ["halving"], "text": text, "key": format!("x = {value}"), "check_expr": value}]);
        prompt(&e, "p1", "/magnesium:learn halving");
        turn(
            &e,
            json!({"message": "talk", "opening": opening("Solve 2x = 6.", "3"), "reply": task("Sheet 1")}),
        );
        stop(&e, "p1", "Q1. Solve 2x = 6.");
        prompt(&e, "p2", "Q1: x = 4");
        let mut answer = says("halving", "4");
        answer[0]["ref"] = json!("Q1");
        let marked = turn(
            &e,
            json!({"message": "answer", "answers": answer,
                "opening": opening("Solve 3x = 15.", "5"), "reply": task("Sheet 2")}),
        );
        assert!(
            marked["recheck"]
                .as_str()
                .is_some_and(|words| words.contains("expected 3")),
            "paper {paper}: {marked}"
        );
        assert_eq!(
            verdicts(&e),
            [("4".to_owned(), "fail".to_owned(), Some("3".to_owned()))],
            "paper {paper}"
        );
    }
}

#[test]
fn a_lesson_answer_is_checked_by_its_own_lesson_check_not_by_a_newer_one_of_the_same_name() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    if !sympy(&e) {
        return;
    }
    prompt_in(&e, "one", "o1", "/magnesium:learn halving");
    v2::tool(
        &e,
        "claude",
        "one",
        "turn",
        json!({"message": "talk",
            "opening": [{"ref": "Q1", "items": ["halving"], "text": "Solve 2x = 6.", "key": "x = 3", "check_expr": "3"}],
            "reply": {"explained": [], "task": {"ref": "Q1", "items": ["halving"], "posed": "as_source"}}}),
    );
    stop_in(&e, "one", "o1", "Q1. Solve 2x = 6.");
    prompt_in(&e, "two", "t1", "/magnesium:learn halving again");
    v2::tool(
        &e,
        "claude",
        "two",
        "turn",
        json!({"message": "talk",
            "opening": [{"ref": "Q1", "items": ["halving"], "text": "Solve 2x = 10.", "key": "x = 5", "check_expr": "5"}],
            "reply": {"explained": [], "task": {"ref": "Q1", "items": ["halving"], "posed": "as_source"}}}),
    );
    stop_in(&e, "two", "t1", "Q1. Solve 2x = 10.");
    prompt_in(&e, "one", "o2", "x = 3");
    let marked = v2::tool(
        &e,
        "claude",
        "one",
        "turn",
        json!({"message": "answer", "answers": says("halving", "3")}),
    );
    assert!(marked.get("recheck").is_none(), "{marked}");
    assert_eq!(
        verdicts(&e),
        [("3".to_owned(), "pass".to_owned(), Some("3".to_owned()))]
    );
}

#[test]
fn an_opening_check_asked_two_tasks_later_is_still_the_check_for_its_answer() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    if !sympy(&e) {
        return;
    }
    let pose = |reference: &str, item: &str| json!({"explained": [], "task": {"ref": reference, "items": [item], "posed": "as_source"}});
    prompt(&e, "p1", "/magnesium:learn three checks");
    turn(
        &e,
        json!({"message": "talk",
            "opening": [
                {"ref": "Q1", "items": ["halving"], "text": "Solve 2x = 6.", "key": "x = 3", "check_expr": "3"},
                {"ref": "Q2", "items": ["adding"], "text": "Solve x - 4 = 1.", "key": "x = 5", "check_expr": "5"},
                {"ref": "Q3", "items": ["halving"], "text": "Solve 2x = 14.", "key": "x = 7", "check_expr": "7"}],
            "reply": pose("Q1", "halving")}),
    );
    stop(&e, "p1", "Q1. Solve 2x = 6.");
    prompt(&e, "p2", "x = 3");
    turn(
        &e,
        json!({"message": "answer", "answers": says("halving", "3"), "reply": pose("Q2", "adding")}),
    );
    stop(&e, "p2", "Q2. Solve x - 4 = 1.");
    prompt(&e, "p3", "x = 5");
    turn(
        &e,
        json!({"message": "answer", "answers": says("adding", "5"), "reply": pose("Q3", "halving")}),
    );
    stop(&e, "p3", "Q3. Solve 2x = 14.");
    prompt(&e, "p4", "x = 6");
    let marked = turn(
        &e,
        json!({"message": "answer", "answers": says("halving", "6")}),
    );
    assert!(
        marked["recheck"]
            .as_str()
            .is_some_and(|words| words.contains("expected 7")),
        "{marked}"
    );
    assert_eq!(
        verdicts(&e),
        [
            ("3".to_owned(), "pass".to_owned(), Some("3".to_owned())),
            ("5".to_owned(), "pass".to_owned(), Some("5".to_owned())),
            ("6".to_owned(), "fail".to_owned(), Some("7".to_owned())),
        ]
    );
}

#[test]
fn a_task_posed_before_tasks_named_their_checks_is_still_checked_against_its_own() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    if !sympy(&e) {
        return;
    }
    prompt(&e, "p1", "/magnesium:learn halving");
    turn(
        &e,
        json!({"message": "talk",
            "opening": [{"ref": "Q1", "items": ["halving"], "text": "Solve 2x = 6.", "key": "x = 3", "check_expr": "3"}],
            "reply": {"explained": [], "task": {"ref": "Q1", "items": ["halving"], "posed": "as_source"}}}),
    );
    stop(&e, "p1", "Q1. Solve 2x = 6.");
    record(&e)
        .execute_batch(
            "DROP TABLE task_openings; UPDATE meta SET value = '8' WHERE key = 'version';",
        )
        .unwrap();
    prompt(&e, "p2", "x = 4");
    let marked = turn(
        &e,
        json!({"message": "answer", "answers": says("halving", "4"),
            "opening": [{"ref": "Q1", "items": ["halving"], "text": "Solve 3x = 15.", "key": "x = 5", "check_expr": "5"}],
            "reply": {"explained": [], "task": {"ref": "Q1", "items": ["halving"], "posed": "new_setting"}}}),
    );
    assert!(
        marked["recheck"]
            .as_str()
            .is_some_and(|words| words.contains("expected 3")),
        "{marked}"
    );
    assert_eq!(
        count(
            &e,
            "SELECT CAST(value AS INTEGER) FROM meta WHERE key = 'version'"
        ),
        10
    );
}

#[test]
fn a_task_open_when_the_older_store_is_moved_in_is_still_checked_against_its_own() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    if !sympy(&e) {
        return;
    }
    prompt(&e, "p1", "/magnesium:learn halving");
    turn(
        &e,
        json!({"message": "talk",
            "opening": [{"ref": "Q1", "items": ["halving"], "text": "Solve 2x = 6.", "key": "x = 3", "check_expr": "3"}],
            "reply": {"explained": [], "task": {"ref": "Q1", "items": ["halving"], "posed": "as_source"}}}),
    );
    stop(&e, "p1", "Q1. Solve 2x = 6.");
    record(&e)
        .execute_batch(
            "DROP TABLE task_openings; UPDATE meta SET value = '8' WHERE key = 'version';",
        )
        .unwrap();
    crate::support::old_store::message(&e, "old-1", "learner", "what does halving mean?");
    crate::support::old_store::message(&e, "old-2", "tutor", "Dividing by two.");
    prompt(&e, "p2", "x = 4");
    assert!(!crate::support::old_store::path(&e).exists());
    assert_eq!(crate::support::old_store::kept(&e).len(), 1);
    assert_eq!(
        count(
            &e,
            "SELECT count(*) FROM messages WHERE event_id IN ('e-old-1', 'e-old-2')"
        ),
        2
    );
    let marked = turn(
        &e,
        json!({"message": "answer", "answers": says("halving", "4")}),
    );
    assert!(
        marked["recheck"]
            .as_str()
            .is_some_and(|words| words.contains("expected 3")),
        "{marked}"
    );
    assert_eq!(
        verdicts(&e),
        [("4".to_owned(), "fail".to_owned(), Some("3".to_owned()))]
    );
    assert_eq!(
        count(
            &e,
            "SELECT CAST(value AS INTEGER) FROM meta WHERE key = 'version'"
        ),
        10
    );
}

#[test]
fn an_answer_is_checked_by_its_own_task_and_a_step_seen_in_it_is_read_in_that_answer() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    if !sympy(&e) {
        return;
    }
    let opening = |text: &str, value: &str| json!([{"ref": "Q1", "items": ["halving"], "text": text, "key": format!("x = {value}"), "check_expr": value}]);
    let pose =
        json!({"explained": [], "task": {"ref": "Q1", "items": ["halving"], "posed": "as_source"}});
    prompt(&e, "p1", "/magnesium:learn halving");
    turn(
        &e,
        json!({"message": "talk", "opening": opening("Solve 2x = 6.", "3"), "reply": pose}),
    );
    stop(&e, "p1", "Q1. Solve 2x = 6.");
    prompt(&e, "p2", "Q1: I divided by 2 and got x = 4. P2: 7");
    let marked = turn(
        &e,
        json!({"message": "answer",
            "answers": [
                {"ref": "Q1", "items": [{"item": "halving", "mark": "right"}], "help": "none", "source": "closed", "expr": "4"},
                {"ref": "P2", "items": [{"item": "adding", "mark": "right"}], "help": "none", "source": "closed", "posed": "as_source"}],
            "noticed": [{"item": "dividing", "saw": "used", "words": "divided both sides by 2", "in_answer": "Q1"}],
            "opening": opening("Solve 3x = 15.", "5"), "reply": pose}),
    );
    assert!(
        marked["recheck"]
            .as_str()
            .is_some_and(|words| words.contains("expected 3")),
        "{marked}"
    );
    let seen_in: Option<String> = record(&e)
        .query_row(
            "SELECT a.ref FROM observations o JOIN answers a ON a.answer_no = o.answer_no WHERE o.item = 'dividing'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(seen_in.as_deref(), Some("Q1"), "{marked}");
}

#[test]
fn an_answer_checked_by_its_own_task_is_kept_when_a_remark_beside_it_names_an_idea_off_the_map() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    if !sympy(&e) {
        return;
    }
    let map = |request: Value| v2::tool(&e, "claude", "map", "course_map", request);
    map(json!({"action": "add_files", "files": [{"path": "lesson.md"}]}));
    map(json!({"action": "write", "target": "m",
               "facts": {"label": "Midterm", "at": "2999-01-02 09:00"},
               "items": [{"kind": "idea", "title": "Halving", "ref": "halving"},
                         {"kind": "idea", "title": "Doubling", "ref": "doubling"}],
               "scope": [{"ref": "outline.halving", "state": "in"},
                         {"ref": "outline.doubling", "state": "in"}]}));
    let opening = |text: &str, value: &str| json!([{"ref": "Q1", "items": ["outline.halving"], "text": text, "key": format!("x = {value}"), "check_expr": value}]);
    let pose = json!({"explained": [], "task": {"ref": "Q1", "items": ["outline.halving"], "posed": "as_source"}});
    prompt(&e, "p1", "/magnesium:learn halving");
    turn(
        &e,
        json!({"message": "talk", "opening": opening("Solve 2x = 6.", "3"), "reply": pose}),
    );
    stop(&e, "p1", "Q1. Solve 2x = 6.");
    prompt(&e, "p2", "x = 4, isn't halving just doubling backwards?");
    let marked = turn(
        &e,
        json!({"message": "answer",
            "answers": [{"ref": "Q1", "items": [{"item": "outline.halving", "mark": "right"}], "help": "none", "source": "closed", "expr": "4"}],
            "noticed": [{"item": "halving-vs-doubling", "saw": "gap", "words": "takes halving for doubling backwards"}],
            "opening": opening("Solve 3x = 15.", "5"), "reply": pose}),
    );
    assert!(
        marked["recheck"]
            .as_str()
            .is_some_and(|words| words.contains("expected 3")),
        "{marked}"
    );
    assert_eq!(
        verdicts(&e),
        [("4".to_owned(), "fail".to_owned(), Some("3".to_owned()))]
    );
    assert_eq!(
        count(
            &e,
            "SELECT count(*) FROM answer_items WHERE item = 'outline.halving' AND mark = 'right'"
        ),
        1
    );
    assert_eq!(
        count(
            &e,
            "SELECT count(*) FROM task_openings WHERE task_no = 1 AND opening_no = 1"
        ),
        1
    );
    assert_eq!(count(&e, "SELECT count(*) FROM observations"), 0);
    let warnings = marked["warnings"].to_string();
    assert!(
        warnings.contains("halving-vs-doubling") && warnings.contains("not on the course map"),
        "{marked}"
    );
}
