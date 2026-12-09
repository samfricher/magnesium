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
    assert!(posed.get("checked").is_none(), "{posed}");
    assert!(posed.get("second_marker").is_none(), "{posed}");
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
    assert_eq!(passed["checked"][0]["symbolic_verdict"], "pass", "{passed}");
    assert_eq!(passed["checked"][0]["expected"], "(x + 1)**2", "{passed}");
    assert_eq!(passed["checked"][0]["answer"], passed["answer"], "{passed}");
    assert!(passed.get("recheck").is_none(), "{passed}");
    assert!(passed.get("second_marker").is_none(), "{passed}");
    stop(&e, "p2", "Right. What is 3/6 in lowest terms?");

    prompt(&e, "p3", "2/5");
    let clashed = turn(
        &e,
        json!({"message": "answer", "answers": [answer("right", Some("2/5"))],
               "reply": {"explained": [], "task": task("cutoff.q1", "Give the mean of 1, 2 and 4 to two places.", "Rational(7, 3)")}}),
    );
    assert_eq!(
        clashed["checked"][0]["symbolic_verdict"], "fail",
        "{clashed}"
    );
    assert_eq!(clashed["checked"][0]["expected"], "1/2", "{clashed}");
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
    assert_eq!(prose["checked"][0]["symbolic_verdict"], "error", "{prose}");
    assert!(
        prose["checked"][0]["note"].as_str().is_some_and(
            |note| note.contains("mark it yourself") && note.contains("no mark against")
        ),
        "{prose}"
    );
    assert!(prose.get("recheck").is_none(), "{prose}");
    assert!(prose.get("second_marker").is_none(), "{prose}");
    stop(&e, "p4", "Finish it: 7/3 to two places.");

    prompt(&e, "p5", "2.33");
    let rounded = turn(
        &e,
        json!({"message": "answer", "answers": [answer("wrong", Some("2.33"))]}),
    );
    assert_eq!(
        rounded["checked"][0]["symbolic_verdict"], "pass",
        "{rounded}"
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
    for key in ["checked", "recheck", "second", "second_marker"] {
        assert!(plain.get(key).is_none(), "{key}: {plain}");
    }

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
fn a_disputed_mark_hands_a_second_marker_only_the_question_the_key_and_the_learners_own_words() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    let checks = sympy(&e);
    prompt(&e, "p1", "/magnesium:learn expanding brackets");
    let mut posed = json!({"ref": "expand.q1", "items": ["mean"], "posed": "as_source", "text": "Expand (x+1)^2."});
    if checks {
        posed["check_expr"] = json!("(x+1)**2");
    }
    turn(
        &e,
        json!({"message": "talk", "reply": {"explained": ["mean"], "task": posed}}),
    );
    stop(&e, "p1", "TUTOR-EXPLAINED-FOIL-FIRST. Expand (x+1)^2.");

    let working = "I multiplied it out: x*x + x + x - 1, so x^2+2x-1";
    prompt(&e, "p2", working);
    let marked = turn(
        &e,
        json!({"message": "answer", "answers": [answer("wrong", Some("x^2+2x-1"))]}),
    );
    assert!(
        marked.get("second_marker").is_none(),
        "one marked answer is not a paper: {marked}"
    );
    let id = marked["answer"].as_str().unwrap().to_owned();
    stop(&e, "p2", "TUTOR-SAID-THE-LAST-TERM-IS-PLUS-ONE.");

    prompt(&e, "p3", "No, I think my answer was right, you misread it");
    let disputed = turn(
        &e,
        json!({"message": "talk", "dispute": [{"item": "mean"}]}),
    );
    let second = &disputed["second_marker"];
    assert_eq!(second["agent"], "magnesium:second-marker", "{disputed}");
    assert!(
        second["note"]
            .as_str()
            .is_some_and(|note| note.contains("nothing added") && note.contains("second")),
        "{disputed}"
    );
    let packets = second["packets"]
        .as_array()
        .unwrap_or_else(|| panic!("{disputed}"));
    assert_eq!(packets.len(), 1, "{disputed}");
    let packet = &packets[0];
    let mut keys: Vec<&str> = packet
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(keys, ["questions", "submission"]);
    assert_eq!(packet["submission"], working);
    let question = &packet["questions"][0];
    let mut wanted = json!({"answer": id, "ref": "expand.q1", "question": "Expand (x+1)^2."});
    if checks {
        wanted["expected"] = json!("(x + 1)**2");
        wanted["symbolic_verdict"] = json!("fail");
    }
    assert_eq!(*question, wanted);
    let sent = packet.to_string();
    for absent in [
        "TUTOR", "misread", "mark", "wrong", "note", "mean", "learn", "outcome",
    ] {
        assert!(
            !sent.contains(absent),
            "{absent} reached the second marker: {sent}"
        );
    }

    let alone = turn(
        &e,
        json!({"second": [{"answer": id, "verdict": "wrong", "reason": "the constant term is +1, the submission has -1"}]}),
    );
    assert!(
        alone["second"][0]
            .as_str()
            .is_some_and(|line| line.contains("also finds it wrong")),
        "{alone}"
    );
    assert!(alone.get("recheck").is_none(), "{alone}");
    assert!(
        alone.get("turn").is_none(),
        "a second marking alone records no turn: {alone}"
    );
    turn(
        &e,
        json!({"second": [{"answer": id, "verdict": "wrong", "reason": "the constant term is +1, the submission has -1"}]}),
    );
    let (opinions, beside): (i64, i64) = record(&e)
        .query_row(
            "SELECT count(*), count(o.dispute_no) FROM second_opinions o JOIN disputes d ON d.dispute_no = o.dispute_no AND d.answer_no = o.answer_no",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((opinions, beside), (1, 1), "kept once, next to its dispute");

    let differs = turn(
        &e,
        json!({"second": [{"answer": id, "verdict": "right", "reason": "reads the last term as +1"}]}),
    );
    let recheck = differs["recheck"]
        .as_str()
        .unwrap_or_else(|| panic!("{differs}"));
    assert!(
        recheck.contains("marked wrong, second marker right") && recheck.contains("send correct"),
        "{recheck}"
    );
    assert_eq!(
        outcomes(&e)
            .iter()
            .filter(|(_, mark, _)| mark == "wrong")
            .count(),
        1,
        "the second marker's verdict changes no mark"
    );
    let reason = format!(
        "Key disputed: the key expands (x+1)^2 as x^2+1 and drops the middle term 2x. {}",
        "The submission also has -1 for the constant term. "
            .repeat(6)
            .trim_end()
    );
    assert!(reason.chars().count() > 300 && reason.len() <= 600);
    let key = turn(
        &e,
        json!({"second": [{"answer": id, "verdict": "wrong", "reason": reason}]}),
    );
    assert!(
        key["second"][0]
            .as_str()
            .is_some_and(|line| line.contains("also finds it wrong") && line.contains(&reason)),
        "a disputed key's reason reaches the tutor whole: {key}"
    );
    let recheck = key["recheck"].as_str().unwrap_or_else(|| panic!("{key}"));
    assert!(
        recheck.contains("the second marker disputes the key")
            && recheck.contains("work that step yourself before you trust the key")
            && !recheck.contains("marked wrong"),
        "{recheck}"
    );
    assert_eq!(recheck.lines().count(), 1, "{recheck}");
    let unknown = turn(
        &e,
        json!({"second": [{"answer": "a999", "verdict": "right", "reason": "x"}]}),
    );
    assert!(
        unknown["warnings"].to_string().contains("no such answer"),
        "{unknown}"
    );
    let db = record(&e);
    for sql in [
        "DELETE FROM second_opinions",
        "UPDATE second_opinions SET reason = ''",
    ] {
        assert!(db.execute(sql, []).is_err(), "{sql}");
    }
    assert_eq!(count(&e, "SELECT count(*) FROM turns"), 3);
}

#[test]
fn a_marked_paper_goes_to_the_second_marker_and_ordinary_turns_never_do() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    let checks = sympy(&e);
    prompt(&e, "p1", "/magnesium:learn give me the mock");
    let mut first = json!({"ref": "m1", "items": ["mean"], "text": "Find the mean of 1 and 0.", "key": "TUTOR-KEY-ONE: (1+0)/2 = 1/2."});
    if checks {
        first["check_expr"] = json!("Rational(1, 2)");
    }
    let opened = turn(
        &e,
        json!({"message": "talk", "opening": [first,
            {"ref": "m2", "items": ["median"], "text": "Say why the median resists outliers.", "key": "TUTOR-KEY-TWO: it depends on rank, not size."}],
            "reply": {"explained": [], "task": {"ref": "mock", "items": ["mean", "median"], "posed": "new_setting"}}}),
    );
    assert!(opened.get("second_marker").is_none(), "{opened}");
    stop(&e, "p1", "TUTOR-POSED-THE-PAPER. Q m1 and Q m2.");

    let paper = "m1: 0.5\nm2: because only the middle one counts";
    prompt(&e, "p2", paper);
    let mut one = json!({"ref": "m1", "items": [{"item": "mean", "mark": "right"}], "help": "none", "source": "closed"});
    if checks {
        one["expr"] = json!("0.5");
    }
    let marked = turn(
        &e,
        json!({"message": "answer", "answers": [one,
            {"ref": "m2", "items": [{"item": "median", "mark": "partly", "note": "TUTOR-NOTE: no mention of rank"}], "help": "none", "source": "closed"}]}),
    );
    let packets = marked["second_marker"]["packets"]
        .as_array()
        .unwrap_or_else(|| panic!("{marked}"));
    assert_eq!(
        packets.len(),
        1,
        "one learner message, one packet: {marked}"
    );
    assert_eq!(packets[0]["submission"], paper);
    let questions = packets[0]["questions"].as_array().unwrap();
    assert_eq!(questions.len(), 2, "{marked}");
    assert_eq!(questions[0]["question"], "Find the mean of 1 and 0.");
    assert_eq!(questions[0]["key"], "TUTOR-KEY-ONE: (1+0)/2 = 1/2.");
    assert_eq!(
        questions[1]["key"],
        "TUTOR-KEY-TWO: it depends on rank, not size."
    );
    if checks {
        assert_eq!(questions[0]["symbolic_verdict"], "pass", "{marked}");
        assert_eq!(questions[0]["expected"], "1/2", "{marked}");
    }
    assert!(questions[1].get("symbolic_verdict").is_none(), "{marked}");
    let sent = packets[0].to_string();
    for absent in [
        "TUTOR-POSED",
        "TUTOR-NOTE",
        "partly",
        "mark",
        "give me the mock",
    ] {
        assert!(
            !sent.contains(absent),
            "{absent} reached the second marker: {sent}"
        );
    }
    stop(&e, "p2", "Both marked.");

    prompt(
        &e,
        "p3",
        "I sat the real quiz today, got Q1 right and Q2 wrong",
    );
    let today = chrono::Local::now().date_naive().to_string();
    let reported = turn(
        &e,
        json!({"message": "answer", "answers": [
            {"ref": "q1", "kind": "test", "test": "Quiz 1", "sat_on": today, "items": [{"item": "mode", "mark": "right"}], "help": "none"},
            {"ref": "q2", "kind": "test", "test": "Quiz 1", "sat_on": today, "items": [{"item": "mode", "mark": "wrong", "note": "forgot ties"}], "help": "none"}]}),
    );
    assert!(
        reported.get("second_marker").is_none(),
        "a paper with no question, key or check on the record gives the second marker nothing to mark: {reported}"
    );
}

#[test]
fn a_paper_posed_as_one_task_gives_the_second_marker_the_whole_task_for_each_question() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    prompt(&e, "p1", "/magnesium:learn give me the mock");
    let whole = "Q1. Find the mean of 1 and 0. Q2. Say why the median resists outliers.";
    turn(
        &e,
        json!({"message": "talk", "reply": {"explained": [], "task": {"ref": "mock", "items": ["mean", "median"],
            "posed": "new_setting", "text": whole}}}),
    );
    stop(&e, "p1", "TUTOR-POSED-THE-PAPER.");

    let paper = "Q1: 0.5\nQ2: because only the middle one counts";
    prompt(&e, "p2", paper);
    let marked = turn(
        &e,
        json!({"message": "answer", "answers": [
            {"ref": "Q1", "items": [{"item": "mean", "mark": "right"}], "help": "none", "source": "closed"},
            {"ref": "Q2", "items": [{"item": "median", "mark": "partly", "note": "TUTOR-NOTE: no mention of rank"}], "help": "none", "source": "closed"}]}),
    );
    let packets = marked["second_marker"]["packets"]
        .as_array()
        .unwrap_or_else(|| panic!("{marked}"));
    assert_eq!(packets.len(), 1, "{marked}");
    assert_eq!(packets[0]["submission"], paper);
    let questions = packets[0]["questions"].as_array().unwrap();
    assert_eq!(
        questions
            .iter()
            .map(|q| (q["ref"].as_str().unwrap(), q["question"].as_str().unwrap()))
            .collect::<Vec<_>>(),
        [("Q1", whole), ("Q2", whole)],
        "{marked}"
    );
    let sent = packets[0].to_string();
    for absent in ["TUTOR-POSED", "TUTOR-NOTE", "partly", "mark"] {
        assert!(
            !sent.contains(absent),
            "{absent} reached the second marker: {sent}"
        );
    }
}

#[test]
fn two_opening_checks_answered_in_one_message_are_not_a_paper() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    prompt(&e, "p1", "/magnesium:learn checks first");
    turn(
        &e,
        json!({"message": "talk", "opening": [
            {"ref": "c1", "items": ["mean"], "text": "Find the mean of 1 and 0.", "key": "1/2."},
            {"ref": "c2", "items": ["median"], "text": "Find the median of 1, 2 and 9.", "key": "2."}],
            "reply": {"explained": [], "task": {"ref": "c1", "items": ["mean"], "posed": "as_source"}}}),
    );
    stop(&e, "p1", "First check: find the mean of 1 and 0.");
    prompt(&e, "p2", "c1: 0.5, and the median of 1, 2 and 9 is 2");
    let marked = turn(
        &e,
        json!({"message": "answer", "answers": [
            {"ref": "c1", "items": [{"item": "mean", "mark": "right"}], "help": "none", "source": "closed"},
            {"ref": "c2", "items": [{"item": "median", "mark": "right"}], "help": "none", "source": "closed", "posed": "as_source"}]}),
    );
    assert!(
        marked.get("second_marker").is_none(),
        "due checks answered together are not a paper: {marked}"
    );
    assert!(marked.get("recorded").is_some(), "{marked}");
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
        ("6", 2, 2, 1, 1)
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
