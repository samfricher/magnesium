use crate::support::{TestEnvironment, clock, run_hook_in_window_with, v2};
use rusqlite::Connection;
use serde_json::{Value, json};

const LESSON: &str = "first-conversation";
const SECOND: &str = "second-conversation";
const THIRD: &str = "third-conversation";
const WINDOW: [(&str, &str); 2] = [("MAGNESIUM_SURFACE", "window"), ("MAGNESIUM_SESSION", "on")];
const FROM_A_NEW_ONE: &str = "This lesson goes on from an earlier conversation";
const TALK: &str = "(This is not an answer to the task, so please don't mark it.)";

struct Chat<'a> {
    e: &'a TestEnvironment,
    id: &'a str,
}

impl Chat<'_> {
    fn variables(&self) -> Vec<(&str, &str)> {
        let mut variables = WINDOW.to_vec();
        if self.id != LESSON {
            variables.push(("MAGNESIUM_LESSON", LESSON));
        }
        variables
    }

    fn started(&self) -> String {
        let output = run_hook_in_window_with(
            self.e,
            "session-start",
            json!({"session_id": self.id, "cwd": self.e.workspace, "hook_event_name": "SessionStart", "source": "startup"}),
            &self.variables(),
        );
        assert!(output.status.success(), "{output:?}");
        v2::context(&output)
    }

    fn says(&self, id: &str, text: &str) -> String {
        let output = run_hook_in_window_with(
            self.e,
            "user-prompt-submit",
            json!({"session_id": self.id, "cwd": self.e.workspace, "hook_event_name": "UserPromptSubmit", "prompt": text, "prompt_id": id}),
            &self.variables(),
        );
        assert!(output.status.success(), "{output:?}");
        v2::context(&output)
    }

    fn turn(&self, request: Value) -> Value {
        let output = v2::tool_output_with(
            self.e,
            "claude",
            self.id,
            "turn",
            request,
            &self.variables(),
        );
        assert!(output.status.success(), "{output:?}");
        serde_json::from_slice(&output.stdout).unwrap()
    }

    fn replied(&self, id: &str, text: &str) {
        let output = run_hook_in_window_with(
            self.e,
            "stop",
            json!({"session_id": self.id, "cwd": self.e.workspace, "hook_event_name": "Stop", "prompt_id": id, "stop_hook_active": false, "last_assistant_message": text}),
            &self.variables(),
        );
        assert!(output.status.success(), "{output:?}");
    }
}

fn course(e: &TestEnvironment) {
    v2::init(e);
    v2::tool(
        e,
        "claude",
        "map",
        "course_map",
        json!({"action": "write", "target": "m", "facts": {"label": "Midterm", "at": "2999-01-02 09:00"},
               "items": [{"kind": "task", "title": "drill one", "ref": "d1"}, {"kind": "task", "title": "drill two", "ref": "d2"}]}),
    );
}

fn nights_pass(e: &TestEnvironment, days: u64) {
    let control = e.workspace.join(".magnesium");
    let record = Connection::open(control.join("record.sqlite")).unwrap();
    let triggers: Vec<(String, String)> = record
        .prepare("SELECT name, sql FROM sqlite_master WHERE type = 'trigger'")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    for (name, _) in &triggers {
        record
            .execute(&format!("DROP TRIGGER \"{name}\""), [])
            .unwrap();
    }
    let dated: Vec<(String, String)> = record
        .prepare(
            "SELECT m.name, c.name FROM sqlite_master m JOIN pragma_table_info(m.name) c
              WHERE m.type = 'table' AND c.name IN ('at_ms', 'day')",
        )
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    for (table, column) in &dated {
        if column == "at_ms" {
            clock::move_column(&record, table, column, days);
        } else {
            record
                .execute(
                    &format!(
                        "UPDATE {table} SET day = date(day, '-{days} days') WHERE day IS NOT NULL"
                    ),
                    [],
                )
                .unwrap();
        }
    }
    for (_, sql) in &triggers {
        record.execute_batch(sql).unwrap();
    }
    let log = Connection::open(control.join("state.sqlite")).unwrap();
    clock::move_column(&log, "learning_events", "captured_at_ms", days);
}

fn answer_row(
    e: &TestEnvironment,
) -> Vec<(String, String, String, String, String, Option<String>)> {
    Connection::open(e.workspace.join(".magnesium/record.sqlite"))
        .unwrap()
        .prepare(
            "SELECT k.ref, i.item, i.mark, i.outcome, i.why, coalesce(a.source, '-') || ' ' || coalesce(a.confidence, '-') || ' ' || a.day || ' ' || t.thread
               FROM answers a JOIN answer_items i ON i.answer_no = a.answer_no
               JOIN turns t ON t.turn_no = a.turn_no LEFT JOIN tasks k ON k.task_no = a.task_no
              ORDER BY a.answer_no, i.item",
        )
        .unwrap()
        .query_map([], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
            ))
        })
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

fn set_before_the_break(e: &TestEnvironment) {
    let first = Chat { e, id: LESSON };
    first.says("p1", "/magnesium:learn the drills");
    let opened = first.turn(json!({"message": "talk",
        "opening": [{"ref": "task.d1", "items": ["task.d1"], "text": "Solve 2x + 1 = 7.", "key": "x = 3, by taking 1 and halving", "check_expr": "3"}],
        "reply": {"explained": [], "task": {"ref": "task.d1", "items": ["task.d1"], "posed": "as_source"}}}));
    assert!(opened["guidance"].is_string(), "{opened}");
    first.replied("p1", "Solve $2x + 1 = 7$. Show each step.");
    first.says("p2", "can I divide first?\n\n(Study window)");
    first.turn(json!({"message": "talk", "reply": {"explained": []}}));
    first.replied("p2", "You can, if you divide every term.");
}

#[test]
fn a_new_conversation_is_handed_the_open_task_its_key_and_what_was_said_since() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    course(&e);
    set_before_the_break(&e);
    nights_pass(&e, 1);

    let second = Chat { e: &e, id: SECOND };
    let start = second.started();
    assert!(start.contains("call turn once"), "{start}");
    assert!(
        start.contains("Where this lesson stands") && start.contains("Target: Midterm (m)"),
        "the tutor knows the plan before the first message: {start}"
    );
    assert!(
        !start.contains("load it with context") && !start.contains("Solve $2x"),
        "the open task's words come next to his message, not twice: {start}"
    );
    let handed = second.says(
        "p3",
        "x = 3\n\n(Study window)\nConfidence: sure\nSource: closed",
    );
    for part in [
        "call turn once",
        FROM_A_NEW_ONE,
        "no word about a new conversation",
        "The open task is task.d1 (task.d1), posed as the source poses it, set yesterday",
        "x = 3, by taking 1 and halving (its check expects 3)",
        "Solve $2x + 1 = 7$. Show each step.",
        "can I divide first?",
        "You can, if you divide every term.",
        "It was set yesterday.",
    ] {
        assert!(handed.contains(part), "{part:?} is missing: {handed}");
    }
    let order = |part: &str| handed.find(part).unwrap();
    assert!(
        order("by taking 1") < order("Solve $2x")
            && order("Solve $2x") < order("can I divide first?")
            && order("can I divide first?") < order("if you divide every term"),
        "{handed}"
    );
    assert!(
        !handed.contains("/magnesium:learn the drills") && !handed.contains("NOT ON THE RECORD"),
        "what came before the task was set is left in the log: {handed}"
    );
    assert!(
        !handed.contains("Confidence: sure"),
        "his new message is not repeated: {handed}"
    );

    let marked = second.turn(json!({"message": "answer",
        "answers": [{"items": [{"item": "task.d1", "mark": "right"}], "help": "none", "expr": "3"}],
        "reply": {"explained": [], "task": {"ref": "task.d2", "items": ["task.d2"], "posed": "as_source"}}}));
    assert!(
        marked["guidance"]
            .as_str()
            .is_some_and(|text| text.starts_with("# Lesson")),
        "{marked}"
    );
    assert!(
        marked.get("state").is_none(),
        "what the start said is not sent again: {marked}"
    );
    second.replied("p3", "Right. Solve $3x = 12$.");

    let next = second.says("p4", "x = 4\n\n(Study window)\nSource: closed");
    assert!(
        next.contains("call turn once") && !next.contains(FROM_A_NEW_ONE),
        "the hand-over comes once: {next}"
    );
    let again = second.turn(json!({"message": "answer",
        "answers": [{"items": [{"item": "task.d2", "mark": "right"}], "help": "none"}], "reply": {"explained": []}}));
    assert!(
        again.get("guidance").is_none() && again.get("state").is_none(),
        "{again}"
    );
}

#[test]
fn what_the_start_said_comes_again_once_it_is_old_or_was_never_said() {
    for (hours, said_again) in [(None, true), (Some(0), false), (Some(2), true)] {
        let e = TestEnvironment::from_fixture("basic").unwrap();
        course(&e);
        set_before_the_break(&e);
        nights_pass(&e, 1);
        let second = Chat { e: &e, id: SECOND };
        if let Some(hours) = hours {
            second.started();
            let told = std::fs::read_dir(e.workspace.join(".magnesium/cache/carried-sessions"))
                .unwrap()
                .map(|entry| entry.unwrap().path())
                .find(|path| path.extension().is_some_and(|x| x == "told"))
                .unwrap();
            let text = std::fs::read_to_string(&told).unwrap();
            let (at, about) = text.split_once(' ').unwrap();
            let at = at.parse::<i64>().unwrap() - hours * 3_600_000;
            std::fs::write(&told, format!("{at} {about}")).unwrap();
        }
        second.says("p3", "x = 3\n\n(Study window)");
        let marked = second.turn(json!({"message": "answer",
            "answers": [{"items": [{"item": "task.d1", "mark": "right"}], "help": "none", "expr": "3"}],
            "reply": {"explained": []}}));
        assert_eq!(
            marked["state"].is_array(),
            said_again,
            "{hours:?}: {marked}"
        );
        assert!(marked["guidance"].is_string(), "{hours:?}: {marked}");
    }
}

#[test]
fn an_answer_after_the_break_is_marked_and_counted_as_the_old_conversation_would_have() {
    let rows = [LESSON, SECOND].map(|id| {
        let e = TestEnvironment::from_fixture("basic").unwrap();
        course(&e);
        set_before_the_break(&e);
        nights_pass(&e, 1);
        let chat = Chat { e: &e, id };
        chat.says("p3", "x = 4\n\n(Study window)\nConfidence: sure\nSource: closed");
        let marked = chat.turn(json!({"message": "answer",
            "answers": [{"items": [{"item": "task.d1", "mark": "right"}], "help": "none", "expr": "4"}],
            "reply": {"explained": []}}));
        assert!(
            marked["recheck"]
                .as_str()
                .is_some_and(|words| words.contains("expected 3")),
            "the key written with the task yesterday judges it: {marked}"
        );
        chat.says("p4", "I mean 3\n\n(Study window)\nSource: closed");
        (answer_row(&e), marked["items"].clone(), marked["recorded"].clone())
    });
    assert_eq!(rows[0], rows[1]);
    assert!(
        rows[0].0[0]
            .5
            .as_deref()
            .unwrap()
            .starts_with("closed sure")
    );
    assert!(
        rows[0].0[0].5.as_deref().unwrap().ends_with(LESSON),
        "{:?}",
        rows[0]
    );
}

#[test]
fn an_answer_sent_and_never_marked_is_handed_over_and_counts_for_the_day_it_was_sent() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    course(&e);
    set_before_the_break(&e);
    let first = Chat { e: &e, id: LESSON };
    first.says(
        "p3",
        "x = 3, I took 1 off and halved\n\n(Study window)\nConfidence: sure\nSource: closed",
    );
    nights_pass(&e, 1);

    let second = Chat { e: &e, id: SECOND };
    let handed = second.says(
        "p4",
        &format!("{TALK}\n\ndid you get my answer?\n\n(Study window)"),
    );
    for part in [
        "confidence sure, source closed, NOT ON THE RECORD YET]\nx = 3, I took 1 off and halved",
        "was sent and never recorded",
    ] {
        assert!(handed.contains(part), "{part:?} is missing: {handed}");
    }
    assert!(!handed.contains("did you get my answer?"), "{handed}");
    second.turn(json!({"message": "answer",
        "answers": [{"items": [{"item": "task.d1", "mark": "right"}], "help": "none"}], "reply": {"explained": []}}));
    let rows = answer_row(&e);
    assert_eq!(rows.len(), 1, "{rows:?}");
    let yesterday = clock::study_day_of(clock::study_days_ago(1));
    assert_eq!(
        rows[0].5.as_deref(),
        Some(format!("closed sure {yesterday} claude:magnesium-h1:claude:{LESSON}").as_str()),
        "{rows:?}"
    );
    assert_eq!(rows[0].3, "pass", "{rows:?}");
}

#[test]
fn with_no_task_open_only_the_end_of_the_last_reply_is_handed_over() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    course(&e);
    let first = Chat { e: &e, id: LESSON };
    first.says("p1", "/magnesium:learn the drills");
    first.turn(json!({"message": "talk", "reply": {"explained": []}}));
    first.replied(
        "p1",
        "A long lead-in. At ten tomorrow we start with drill one.",
    );
    first.says("p2", "good night");
    first.turn(json!({"message": "talk", "end_sitting": true, "reply": {"explained": []}}));
    first.replied(
        "p2",
        &format!("{}Sleep well, drill one is first.", "words ".repeat(400)),
    );

    let second = Chat { e: &e, id: SECOND };
    let handed = second.says("p3", "one more thing\n\n(Study window)");
    assert!(handed.contains("No task is open."), "{handed}");
    assert!(handed.contains("and closed that sitting"), "{handed}");
    assert!(
        handed.contains("Sleep well, drill one is first."),
        "{handed}"
    );
    assert!(
        !handed.contains("good night") && !handed.contains("At ten tomorrow"),
        "{handed}"
    );
    assert!(handed.len() < 2200, "{}: {handed}", handed.len());
}

#[test]
fn a_lesson_from_before_tasks_were_recorded_hands_over_its_last_reply_whole() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    course(&e);
    v2::start(&e, "claude", LESSON);
    let first = Chat { e: &e, id: LESSON };
    first.says("p1", "next one please");
    let task = format!(
        "{}**Task:** Solve $5x = 10$.{}",
        "Lead-in. ".repeat(60),
        " More of it.".repeat(80)
    );
    first.replied("p1", &task);
    let handed = Chat { e: &e, id: SECOND }.says("p2", "x = 2");
    assert!(
        handed.contains("one your last reply set may still be open"),
        "{handed}"
    );
    assert!(!handed.contains("No task is open"), "{handed}");
    assert!(handed.contains(&task), "{handed}");
}

#[test]
fn a_long_lesson_hands_over_the_newest_exchanges_and_says_where_the_rest_are() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    course(&e);
    set_before_the_break(&e);
    let first = Chat { e: &e, id: LESSON };
    for n in 0..12 {
        let id = format!("q{n}");
        first.says(
            &id,
            &format!("question number {n}, é {}", "why ".repeat(60)),
        );
        first.turn(json!({"message": "talk", "reply": {"explained": []}}));
        first.replied(
            &id,
            &format!("reply number {n} 𝛼 {}", "because ".repeat(200)),
        );
    }
    let second = Chat { e: &e, id: SECOND };
    let handed = second.says("z1", "x = 3");
    assert!(
        handed.encode_utf16().count() < 10_000,
        "Claude Code sets a hook's text aside past 10,000 characters: {}",
        handed.encode_utf16().count()
    );
    assert!(handed.contains("reply number 11"), "{handed}");
    assert!(!handed.contains("question number 0,"), "{handed}");
    assert!(handed.contains("Solve $2x + 1 = 7$."), "{handed}");
    let from = handed
        .split("left out for room: record read from ")
        .nth(1)
        .and_then(|rest| rest.split_whitespace().next())
        .unwrap_or_else(|| panic!("{handed}"));
    let read = v2::tool(
        &e,
        "claude",
        SECOND,
        "record",
        json!({"action": "read", "from": from, "count": 3}),
    );
    assert!(
        read["messages"][0]["text"]
            .as_str()
            .unwrap()
            .contains("can I divide first?"),
        "{read}"
    );
}

#[test]
fn a_third_conversation_is_handed_the_same_lesson_and_a_compaction_is_not_a_new_one() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    course(&e);
    set_before_the_break(&e);
    let second = Chat { e: &e, id: SECOND };
    second.says("p3", "go on");
    second.turn(json!({"message": "talk", "reply": {"explained": []}}));
    second.replied("p3", "Still the same one: take 1 from both sides.");
    let compacted = second.started();
    assert!(
        compacted.contains("load it with context") && compacted.contains("Solve $2x + 1 = 7$."),
        "a conversation already taught gets its state back: {compacted}"
    );
    let third = Chat { e: &e, id: THIRD };
    let handed = third.says("p4", "ok");
    assert!(
        handed.contains(FROM_A_NEW_ONE)
            && handed.contains("go on")
            && handed.contains("take 1 from both sides"),
        "{handed}"
    );
    let threads: i64 = Connection::open(e.workspace.join(".magnesium/record.sqlite"))
        .unwrap()
        .query_row("SELECT count(DISTINCT thread) FROM turns", [], |r| r.get(0))
        .unwrap();
    assert_eq!(threads, 1);
}

#[test]
fn the_engine_that_replies_before_it_records_gets_the_state_and_the_task_in_one_message() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    course(&e);
    set_before_the_break(&e);
    let output = run_hook_in_window_with(
        &e,
        "user-prompt-submit",
        json!({"session_id": SECOND, "cwd": e.workspace, "hook_event_name": "UserPromptSubmit", "prompt": "x = 3", "prompt_id": "p3"}),
        &[
            ("MAGNESIUM_LESSON", LESSON),
            ("MAGNESIUM_FACTS_BEFORE_REPLY", "1"),
        ],
    );
    assert!(output.status.success(), "{output:?}");
    let handed = v2::context(&output);
    assert!(handed.contains("Target: Midterm (m)"), "{handed}");
    assert!(
        handed.find("Target: Midterm").unwrap() < handed.find("The open task is").unwrap(),
        "{handed}"
    );
    assert_eq!(handed.matches("Solve $2x + 1 = 7$").count(), 1, "{handed}");
}

#[test]
fn a_lesson_named_outside_the_window_is_not_taken() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    course(&e);
    set_before_the_break(&e);
    let output = v2::tool_output_with(
        &e,
        "claude",
        "a-terminal",
        "turn",
        json!({"message": "talk", "learner_text": "hello", "reply": {"explained": []}}),
        &[("MAGNESIUM_LESSON", LESSON)],
    );
    assert!(output.status.success(), "{output:?}");
    let threads: Vec<String> = Connection::open(e.workspace.join(".magnesium/record.sqlite"))
        .unwrap()
        .prepare("SELECT DISTINCT thread FROM turns ORDER BY thread")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(threads.len(), 2, "{threads:?}");
}

#[test]
fn a_tutor_guided_by_the_window_is_not_sent_its_guidance_again_and_keeps_its_whole_state() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    course(&e);
    set_before_the_break(&e);
    let guided = [
        ("MAGNESIUM_SURFACE", "window"),
        ("MAGNESIUM_SESSION", "on"),
        ("MAGNESIUM_GUIDANCE", "system"),
        ("MAGNESIUM_LESSON", LESSON),
    ];
    let hook = |event: &str, input: Value| {
        let output = run_hook_in_window_with(&e, event, input, &guided);
        assert!(output.status.success(), "{output:?}");
        v2::context(&output)
    };
    hook(
        "user-prompt-submit",
        json!({"session_id": SECOND, "cwd": e.workspace, "hook_event_name": "UserPromptSubmit", "prompt": "x = 3", "prompt_id": "p3"}),
    );
    let output = v2::tool_output_with(
        &e,
        "claude",
        SECOND,
        "turn",
        json!({"message": "talk", "reply": {"explained": []}}),
        &guided,
    );
    assert!(output.status.success(), "{output:?}");
    let first: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(first.get("guidance").is_none(), "{first}");
    assert!(first["state"].is_array(), "{first}");

    let compacted = hook(
        "session-start",
        json!({"session_id": SECOND, "cwd": e.workspace, "hook_event_name": "SessionStart", "source": "compact"}),
    );
    assert!(
        compacted.contains("call turn once")
            && compacted.contains("Target: Midterm (m)")
            && compacted.contains("Solve $2x + 1 = 7$."),
        "{compacted}"
    );
    assert!(
        !compacted.contains("load it with context"),
        "the guidance is still there after a compaction: {compacted}"
    );
}

#[test]
fn an_earlier_answer_marked_in_the_second_call_of_a_turn_keeps_its_own_day_and_sureness() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    course(&e);
    set_before_the_break(&e);
    let first = Chat { e: &e, id: LESSON };
    first.says(
        "p3",
        "x = 3, I took 1 off and halved\n\n(Study window)\nConfidence: sure\nSource: closed",
    );
    nights_pass(&e, 1);
    let second = Chat { e: &e, id: SECOND };
    second.says(
        "p4",
        &format!("{TALK}\n\ndid you get my answer?\n\n(Study window)"),
    );
    let read = second.turn(json!({"message": "talk"}));
    assert!(read["reply"].is_string(), "{read}");
    let marked = second.turn(json!({"message": "answer",
        "answers": [{"items": [{"item": "task.d1", "mark": "right"}], "help": "none"}],
        "noticed": [{"item": "task.d2", "saw": "used", "words": "took the 1 off before halving"}], "reply": {"explained": []}}));
    assert_eq!(marked["turn"], read["turn"], "one message, one turn");
    let record = Connection::open(e.workspace.join(".magnesium/record.sqlite")).unwrap();
    let seen: i64 = record
        .query_row(
            "SELECT a.at_ms - n.at_ms FROM noticed n JOIN answers a ON a.turn_no = n.turn_no WHERE n.item = 'task.d2'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(seen, 0, "a step is dated by the answer it was seen in");
    let yesterday = clock::study_day_of(clock::study_days_ago(1));
    assert_eq!(
        answer_row(&e)[0].5.as_deref(),
        Some(format!("closed sure {yesterday} claude:magnesium-h1:claude:{LESSON}").as_str()),
    );
    second.replied("p4", "Yes, and it is right.");
    let next = Chat { e: &e, id: THIRD }.says("p5", "go on\n\n(Study window)");
    assert!(
        next.contains(FROM_A_NEW_ONE) && !next.contains("NOT ON THE RECORD"),
        "the turn covered both messages: {next}"
    );
}

#[test]
fn a_message_one_turn_covered_is_not_taken_up_by_a_later_one() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    course(&e);
    set_before_the_break(&e);
    let chat = Chat { e: &e, id: LESSON };
    chat.says(
        "p3",
        "x = 3?\n\n(Study window)\nConfidence: sure\nSource: open",
    );
    chat.says("p4", "wait, let me do it again\n\n(Study window)");
    let first = chat.turn(json!({"message": "talk"}));
    let second = chat.turn(json!({"message": "talk", "reply": {"explained": []}}));
    assert_eq!(first["turn"], second["turn"]);
    chat.replied("p4", "Take your time.");
    chat.says("p5", "x = 4\n\n(Study window)\nConfidence: guess");
    let marked = chat.turn(json!({"message": "answer",
        "answers": [{"items": [{"item": "task.d1", "mark": "wrong"}], "help": "none"}], "reply": {"explained": []}}));
    assert_ne!(marked["turn"], first["turn"]);
    let again = chat.turn(json!({"message": "answer",
        "answers": [{"items": [{"item": "task.d1", "mark": "wrong"}], "help": "none"}], "reply": {"explained": []}}));
    assert!(
        again["replayed"].is_string(),
        "nothing waits, so the same call again is known: {again}"
    );
    let rows = answer_row(&e);
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert!(
        rows[0].5.as_deref().unwrap().starts_with("- guess"),
        "{rows:?}"
    );
}
