use crate::support::{TestEnvironment, clock, run_hook_off, v2};
use rusqlite::Connection;
use serde_json::{Value, json};

const THREAD: &str = "map";
const LESSON: &str = "plan-lesson";
const MINUTE_MS: i64 = 60 * 1000;

fn map(e: &TestEnvironment, request: Value) -> Value {
    v2::tool(e, "claude", THREAD, "course_map", request)
}

fn say(e: &TestEnvironment, id: &str, text: &str) {
    let input = json!({"session_id": LESSON, "cwd": e.workspace, "hook_event_name": "UserPromptSubmit", "prompt": text, "prompt_id": id});
    let output = run_hook_off(e, "user-prompt-submit", input);
    assert!(output.status.success(), "{output:?}");
}

fn turn(e: &TestEnvironment, request: Value) -> Value {
    v2::tool(e, "claude", LESSON, "turn", request)
}

fn turn_in_the_window(e: &TestEnvironment, request: Value) -> Value {
    let output = v2::tool_output_with(
        e,
        "claude",
        LESSON,
        "turn",
        request,
        &[("MAGNESIUM_SURFACE", "window")],
    );
    assert!(output.status.success(), "{output:?}");
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(value.get("error").is_none(), "{value}");
    value
}

fn replied(e: &TestEnvironment, id: &str, said: &str) {
    let input = json!({"session_id": LESSON, "cwd": e.workspace, "hook_event_name": "Stop", "prompt_id": id, "stop_hook_active": false, "last_assistant_message": said});
    let output = run_hook_off(e, "stop", input);
    assert!(output.status.success(), "{output:?}");
}

fn lines(value: &Value) -> String {
    value
        .as_array()
        .map(|lines| {
            lines
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default()
}

fn ids(list: &Value, key: &str) -> Vec<String> {
    list.as_array()
        .map(|rows| {
            rows.iter()
                .filter_map(|row| row[key].as_str())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

fn estimators(e: &TestEnvironment, minutes: u32, tasks: &[&str]) -> Value {
    map(
        e,
        json!({"action": "write", "target": "m",
               "facts": {"label": "Midterm", "at": "2999-01-02 09:00"},
               "items": [
                   {"kind": "idea", "title": "Bias of an estimator", "ref": "bias"},
                   {"kind": "idea", "title": "Variance of an estimator", "ref": "variance"},
                   {"kind": "idea", "title": "Mean squared error", "ref": "mse"},
                   {"kind": "idea", "title": "Consistency", "ref": "consistency"},
                   {"kind": "task", "title": "MSE of a shrunk mean, from its bias and variance", "ref": "d1"},
                   {"kind": "task", "title": "Bias of a shifted mean", "ref": "d2"},
                   {"kind": "task", "title": "Variance of a scaled mean", "ref": "d3"},
                   {"kind": "task", "title": "Is the shrunk mean consistent", "ref": "d4"}],
               "links": [
                   {"item": "task.d1", "uses": ["outline.bias", "outline.variance", "outline.mse"]},
                   {"item": "task.d2", "uses": ["outline.bias"]},
                   {"item": "task.d3", "uses": ["outline.variance"]},
                   {"item": "task.d4", "uses": ["outline.consistency"]}],
               "scope": [
                   {"ref": "outline.bias", "state": "in"},
                   {"ref": "outline.variance", "state": "in"},
                   {"ref": "outline.mse", "state": "in"},
                   {"ref": "outline.consistency", "state": "in"}],
               "blocks": [{"title": "Estimators", "tasks": tasks, "minutes": minutes, "opens_with": "test"}]}),
    )
}

fn schedule(e: &TestEnvironment, minutes: u32, tasks: &[&str]) -> Value {
    map(
        e,
        json!({"action": "write", "target": "m",
               "blocks": [{"title": "Estimators", "tasks": tasks, "minutes": minutes, "opens_with": "test"}]}),
    )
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
        read["files_with_only_headings"]["files"],
        json!(["Materials/lecture-08.md"]),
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
fn a_plan_is_timed_by_its_questions_and_names_the_ones_with_only_a_title() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    let written = map(
        &e,
        json!({"action": "write", "target": "m",
               "facts": {"label": "Midterm", "at": "2999-01-02 09:00", "hours": 2, "hours_said": "two hours"},
               "items": [{"kind": "task", "title": "drill", "ref": "d1"},
                         {"kind": "question", "title": "Last year's question 3", "ref": "q3"}],
               "blocks": [{"title": "Everything", "tasks": ["task.d1", "outline.q3"], "takes": [15, 30], "minutes": 100}]}),
    );
    assert!(written.get("error").is_none(), "{written}");
    let read = map(&e, json!({"action": "read", "target": "m"}));
    assert_eq!(read["time_check"]["planned_minutes"], 68, "{read}");
    assert_eq!(read["time_check"]["spare_minutes"], 52, "{read}");
    assert_eq!(read["schedule"][0]["takes"], json!([15, 30]), "{read}");
    assert_eq!(
        read["tasks_with_no_words"]["tasks"],
        json!([{"task": "outline.q3", "title": "Last year's question 3"}]),
        "{read}"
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

#[test]
fn a_listed_exercise_no_block_sets_is_not_a_gap_and_the_planner_may_write_its_own_problem() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    estimators(&e, 40, &["task.d1", "task.d4"]);
    map(
        &e,
        json!({"action": "write", "target": "m",
               "items": [
                   {"kind": "exercise", "title": "Find the bias of the sample maximum", "ref": "x1"},
                   {"kind": "exercise", "title": "Find the variance of a weighted mean", "ref": "x2"},
                   {"kind": "exercise", "title": "An exercise nobody linked to an idea", "ref": "x3"}],
               "links": [
                   {"item": "outline.x1", "uses": ["outline.bias"]},
                   {"item": "outline.x2", "uses": ["outline.variance"]}],
               "scope": [
                   {"ref": "outline.x1", "state": "in"},
                   {"ref": "outline.x2", "state": "in"},
                   {"ref": "outline.x3", "state": "in"}]}),
    );
    let read = map(&e, json!({"action": "read", "target": "m"}));
    assert!(
        read["time_check"].get("listed_not_set").is_none(),
        "the planner's own problem no longer waits on every listed exercise: {read}"
    );
    assert_eq!(
        ids(&read["asked_by_no_planned_task"], "id"),
        vec!["outline.x3"],
        "an exercise whose ideas the plan asks is spare; one linked to no idea is still named: {read}"
    );
    assert_eq!(read["coverage"]["asked_by_no_planned_task"], 1, "{read}");
    assert_eq!(read["listed_exercises"]["in_scope"], 3, "{read}");
    assert_eq!(read["listed_exercises"]["set"], 0, "{read}");
    assert_eq!(read["listed_exercises"]["in_reserve"], 2, "{read}");
    assert_eq!(
        read["listed_exercises"]["no_use_links"],
        json!(["outline.x3"]),
        "{read}"
    );
    let plan = std::fs::read_to_string(e.workspace.join("Study/m/plan.md")).unwrap();
    assert!(
        plan.contains("| in reserve: a spare problem for what it uses | never asked |"),
        "{plan}"
    );
}

fn shares(read: &Value) -> Vec<(String, f64)> {
    read["sections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            (
                row["id"].as_str().unwrap().to_owned(),
                row["share_percent"].as_f64().unwrap(),
            )
        })
        .collect()
}

#[test]
fn a_sections_share_keeps_a_floor_and_follows_the_listed_exercises() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    estimators(&e, 40, &["task.d1"]);
    let read = map(&e, json!({"action": "read", "target": "m"}));
    assert_eq!(
        shares(&read),
        vec![
            ("outline.bias".to_owned(), 25.0),
            ("outline.variance".to_owned(), 25.0),
            ("outline.mse".to_owned(), 25.0),
            ("outline.consistency".to_owned(), 25.0)
        ],
        "with no listed exercise and no past paper, the material's own size is the share: {read}"
    );
    map(
        &e,
        json!({"action": "write", "target": "m",
               "items": [
                   {"kind": "exercise", "title": "Find the bias of the sample maximum", "ref": "x1"},
                   {"kind": "exercise", "title": "Find the bias of a trimmed mean", "ref": "x2"}],
               "links": [
                   {"item": "outline.x1", "uses": ["outline.bias"]},
                   {"item": "outline.x2", "uses": ["outline.bias"]}],
               "scope": [{"ref": "outline.x1", "state": "in"}, {"ref": "outline.x2", "state": "in"}]}),
    );
    let read = map(&e, json!({"action": "read", "target": "m"}));
    assert_eq!(
        shares(&read),
        vec![
            ("outline.bias".to_owned(), 75.0),
            ("outline.variance".to_owned(), 8.3),
            ("outline.mse".to_owned(), 8.3),
            ("outline.consistency".to_owned(), 8.3)
        ],
        "a third is shared by every section in scope and the rest follows the listed exercises: {read}"
    );
}

#[test]
fn a_past_papers_marks_move_a_sections_share_and_never_take_one_to_zero() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    estimators(&e, 40, &["task.d1"]);
    let written = v2::tool_output(
        &e,
        "claude",
        THREAD,
        "course_map",
        json!({"action": "write", "target": "m",
               "items": [
                   {"kind": "exercise", "title": "Find the bias of the sample maximum", "ref": "x1"},
                   {"kind": "question", "title": "Old test, question 1: variance of a pooled estimator", "ref": "q1", "marks": 6},
                   {"kind": "question", "title": "Old test, question 2: bias of a ratio", "ref": "q2", "marks": 2}],
               "links": [
                   {"item": "outline.x1", "uses": ["outline.bias"]},
                   {"item": "outline.q1", "uses": ["outline.variance"]},
                   {"item": "outline.q2", "uses": ["outline.bias"]}],
               "scope": [{"ref": "outline.x1", "state": "in"}]}),
    );
    let said = String::from_utf8_lossy(&written.stdout).to_string()
        + &String::from_utf8_lossy(&written.stderr);
    assert!(
        written.status.success() && !said.contains("\"error\""),
        "the map takes the marks a past paper gave a question: {said}"
    );
    let read = map(&e, json!({"action": "read", "target": "m"}));
    let rows = read["sections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            (
                row["id"].as_str().unwrap().to_owned(),
                row["paper_marks"].as_f64().unwrap(),
                row["share_percent"].as_f64().unwrap(),
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        rows,
        vec![
            ("outline.bias".to_owned(), 2.0, 50.0),
            ("outline.variance".to_owned(), 6.0, 33.3),
            ("outline.mse".to_owned(), 0.0, 8.3),
            ("outline.consistency".to_owned(), 0.0, 8.3)
        ],
        "{read}"
    );
}

#[test]
fn after_a_pass_on_a_sections_top_task_the_next_sitting_names_the_tasks_it_skips() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    estimators(&e, 40, &["task.d1", "task.d2", "task.d3", "task.d4"]);

    say(&e, "p1", "/magnesium:learn the midterm");
    let first = turn(
        &e,
        json!({"message": "talk", "target": "m",
               "reply": {"explained": [], "task": {"ref": "task.d1", "items": ["outline.bias", "outline.variance", "outline.mse"], "posed": "as_source"}}}),
    );
    let opening = lines(&first["state"]);
    assert!(
        opening.contains("(1) new: task.d1 (MSE of a shrunk mean, from its bias and variance)")
            && !opening.contains("Block 1's tasks left"),
        "the sitting's first turn gives one order: {opening}"
    );
    assert!(!opening.contains("Skipped on evidence"), "{opening}");
    replied(
        &e,
        "p1",
        "Here is the section's largest problem: find the MSE of the shrunk mean.",
    );

    say(
        &e,
        "p2",
        "bias is -mu/(n+1), variance is n sigma^2/(n+1)^2, so the MSE is their sum. sure",
    );
    let answered = turn(
        &e,
        json!({"message": "answer", "answers": [{"items": [
                   {"item": "outline.bias", "mark": "right"},
                   {"item": "outline.variance", "mark": "right"},
                   {"item": "outline.mse", "mark": "right"}],
               "help": "none", "confidence": "sure", "source": "closed"}]}),
    );
    let recorded = lines(&answered["recorded"]);
    assert_eq!(recorded.matches("a pass").count(), 3, "{answered}");
    let plan = answered["skipped"].as_str().unwrap_or_default();
    assert!(
        plan.contains("task.d2") && plan.contains("task.d3") && !plan.contains("task.d4"),
        "the turn that earned the passes says which planned tasks they make unnecessary: {answered}"
    );
    replied(&e, "p2", "Right, all three.");

    say(&e, "p3", "done for now");
    turn(&e, json!({"message": "talk", "end_sitting": true}));
    replied(&e, "p3", "Good place to stop.");

    say(&e, "p4", "/magnesium:learn");
    let next = turn(&e, json!({"message": "talk"}));
    let state = lines(&next["state"]);
    let skipped = state
        .lines()
        .find(|line| line.starts_with("Skipped on evidence"))
        .unwrap_or_else(|| panic!("the next sitting names no skipped task: {state}"));
    assert!(
        skipped.contains("task.d2 (Bias of a shifted mean)")
            && skipped.contains("task.d3 (Variance of a scaled mean)"),
        "{skipped}"
    );
    assert!(
        !skipped.contains("task.d1") && !skipped.contains("task.d4"),
        "a task he did is done, not skipped, and a task with an item not yet passed stays: {skipped}"
    );
    assert!(
        state.contains("new: task.d4 (Is the shrunk mean consistent)"),
        "{state}"
    );
    let read = map(&e, json!({"action": "read", "target": "m"}));
    assert_eq!(
        ids(&read["skipped_on_evidence"]["tasks"], "task"),
        vec!["task.d2", "task.d3"],
        "{read}"
    );
    replied(
        &e,
        "p4",
        "Welcome back. What is the variance of 2 times the mean?",
    );

    say(&e, "p5", "4 sigma squared over n squared");
    turn(
        &e,
        json!({"message": "answer", "answers": [{"items": [{"item": "outline.variance", "mark": "wrong"}],
               "posed": "as_source", "help": "none", "confidence": "sure", "source": "closed"}]}),
    );
    let read = map(&e, json!({"action": "read", "target": "m"}));
    assert_eq!(
        ids(&read["skipped_on_evidence"]["tasks"], "task"),
        vec!["task.d2"],
        "a later miss on an item brings its task back: {read}"
    );
}

#[test]
fn the_planning_guidance_lists_every_form_before_a_task_and_never_cuts_one_as_the_same_method() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    let loaded = v2::tool(
        &e,
        "claude",
        THREAD,
        "context",
        json!({"action": "instructions", "host": "claude", "stage": "planning"}),
    );
    let text = loaded["text"].as_str().unwrap();
    for gone in [
        "only once every listed exercise in scope is set, carried, or cut by name",
        "every exercise the instructor listed is set",
        "listed_not_set must be absent",
        "question (one short concrete question) when the record shows nothing",
        "fewest highest-reach problems",
        "redundant low-reach tasks",
        "in instructor order",
    ] {
        assert!(!text.contains(gone), "still says: {gone}");
    }
    for kept in [
        "Try every form once before repeating any.",
        "\"Same method\" is no reason to cut.",
        "New numbers are never a form.",
        "the case run backwards",
        "the wrong picture newcomers usually hold",
        "`opens_with: \"worked\"`",
        "Place or cut everything in `left_out`.",
        "every cut unconfirmed",
    ] {
        assert!(text.contains(kept), "does not say: {kept}\n{text}");
    }
}

fn a_block_past_twice_its_minutes_with_a_task_open() -> TestEnvironment {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    estimators(&e, 10, &["task.d1", "task.d2", "task.d3", "task.d4"]);
    {
        let conn = Connection::open(e.workspace.join(".magnesium/map.sqlite")).unwrap();
        let _ = conn.execute(
            "UPDATE schedules SET written_ms = written_ms - ?1",
            [60 * MINUTE_MS],
        );
    }

    say(&e, "p1", "/magnesium:learn the midterm");
    let first = turn(&e, json!({"message": "talk", "target": "m"}));
    assert!(first.get("planning").is_none(), "{first}");
    replied(&e, "p1", "Here is the section's largest problem.");

    let started = chrono::Local::now().timestamp_millis() - 25 * MINUTE_MS;
    let day = clock::study_day_of(started).to_string();
    {
        let conn = Connection::open(e.workspace.join(".magnesium/record.sqlite")).unwrap();
        let thread = format!("claude:magnesium-h1:claude:{LESSON}");
        conn.execute(
            "INSERT INTO turns(turn_id, thread, target, at_ms, day, message, record_json) VALUES('set-earlier', ?3, 'm', ?1, ?2, 'talk', '{}')",
            rusqlite::params![started, day, thread],
        )
        .unwrap();
        let turn_no = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO tasks(turn_no, thread, ref, posed) VALUES(?1, ?2, 'task.d1', 'as_source')",
            rusqlite::params![turn_no, thread],
        )
        .unwrap();
        let task_no = conn.last_insert_rowid();
        for item in ["outline.bias", "outline.variance", "outline.mse"] {
            conn.execute(
                "INSERT INTO task_items(task_no, item) VALUES(?1, ?2)",
                rusqlite::params![task_no, item],
            )
            .unwrap();
        }
    }
    e
}

fn closes_the_open_task() -> Value {
    json!({"message": "answer",
           "answers": [{"items": [{"item": "outline.variance", "mark": "right"}], "help": "hint", "source": "closed"}],
           "reply": {"explained": []}})
}

#[test]
fn the_window_plans_a_long_block_again_quietly_once_no_task_is_open() {
    let e = a_block_past_twice_its_minutes_with_a_task_open();
    say(&e, "p2", "I am still stuck on the variance");
    let stuck = turn_in_the_window(
        &e,
        json!({"message": "question", "reply": {"explained": ["outline.variance"]}}),
    );
    assert!(
        stuck.get("planning").is_none(),
        "a task is open, so the plan waits: {stuck}"
    );
    replied(&e, "p2", "Look at the scale factor first.");

    say(&e, "p2b", "the variance scales by the square, so 4 over n");
    let closed = turn_in_the_window(&e, closes_the_open_task());
    let planning = &closed["planning"];
    assert_eq!(
        (&planning["target"], &planning["by"]),
        (&json!("m"), &json!("runtime")),
        "twenty-five minutes on a ten-minute block starts a planning run the learner did not ask for: {closed}"
    );
    let brief = planning["brief"].as_str().unwrap();
    assert!(
        brief.contains("block 1, Estimators, was planned for 10 minutes and has taken about 25"),
        "{brief}"
    );
    assert!(
        brief.contains("Nobody asked for it")
            && brief.contains("goes in a cut's reason")
            && brief.contains("Leave a cut they already agreed to as it stands"),
        "{brief}"
    );
    assert!(brief.len() <= 4000, "{} bytes", brief.len());
    let started = planning["started_by"].as_str().unwrap();
    assert!(
        started.contains("the plan for what is left is being written again")
            && started.contains("say nothing of it unless they ask"),
        "{started}"
    );
    let note = planning["note"].as_str().unwrap();
    assert!(
        note.contains("no report comes to you") && !note.contains("planner agent"),
        "{note}"
    );
    replied(&e, "p2b", "Yes.");

    say(&e, "p3", "ok");
    let again = turn_in_the_window(&e, json!({"message": "talk"}));
    assert!(
        again.get("planning").is_none(),
        "one planning run a sitting, not one a message: {again}"
    );
    replied(&e, "p3", "Go on.");

    schedule(&e, 10, &["task.d1", "task.d4"]);
    say(&e, "p4", "ok");
    let replanned = turn_in_the_window(&e, json!({"message": "talk"}));
    assert!(
        replanned.get("planning").is_none(),
        "a schedule written again starts its blocks' minutes again: {replanned}"
    );
}

#[test]
fn a_terminal_lesson_starts_no_planning_run_of_its_own_before_the_sitting_ends() {
    let e = a_block_past_twice_its_minutes_with_a_task_open();
    say(&e, "p2", "the variance scales by the square, so 4 over n");
    let closed = turn(&e, closes_the_open_task());
    assert!(
        closed.get("planning").is_none(),
        "there its report wakes the tutor, in the middle of whatever is open by then: {closed}"
    );
    replied(&e, "p2", "Yes.");
    say(&e, "p3", "I have to stop here");
    let ended = turn(&e, json!({"message": "talk", "end_sitting": true}));
    assert_eq!(ended["planning"]["by"], "runtime", "{ended}");
    let note = ended["planning"]["note"].as_str().unwrap();
    assert!(
        note.contains("Start the magnesium:planner agent with this brief")
            && note.contains("answer in one line and ask nothing"),
        "{note}"
    );
}

#[test]
fn a_page_magnesium_writes_itself_is_never_a_cut_to_ask_the_learner_about() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    estimators(&e, 30, &["task.d1", "task.d2"]);
    let written = map(
        &e,
        json!({"action": "write", "target": "m",
               "files": [{"path": "Study/m/plan.md"}],
               "scope": [
                   {"ref": "Study/m/plan.md", "state": "cut", "reason": "the generated plan page"},
                   {"ref": "outline.consistency", "state": "cut", "reason": "Consistency: no past test has asked it"}]}),
    );
    assert_eq!(written["coverage"]["unconfirmed_cuts"], 1, "{written}");
    say(&e, "p1", "/magnesium:learn the midterm");
    let first = turn(&e, json!({"message": "talk", "target": "m"}));
    let state = lines(&first["state"]);
    assert!(
        state.contains("has not agreed to it: Consistency: no past test has asked it.")
            && !state.contains("generated plan page"),
        "{first}"
    );
}

#[test]
fn a_plan_written_between_turns_reaches_the_next_one_with_the_cuts_to_ask_about() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    estimators(&e, 30, &["task.d1", "task.d2"]);
    say(&e, "p1", "/magnesium:learn the midterm");
    let first = turn(&e, json!({"message": "talk", "target": "m"}));
    assert!(first.get("plan_written").is_none(), "{first}");
    assert!(!lines(&first["state"]).contains("not agreed"), "{first}");
    replied(&e, "p1", "Here is the largest problem.");

    map(
        &e,
        json!({"action": "write", "target": "m",
               "scope": [{"ref": "outline.consistency", "state": "cut", "reason": "Consistency: no past test has asked it"}],
               "blocks": [{"title": "Estimators", "tasks": ["task.d3", "task.d1"], "minutes": 20, "opens_with": "test"}]}),
    );
    say(&e, "p2", "go on");
    let next = turn(
        &e,
        json!({"message": "talk",
               "reply": {"explained": [], "task": {"ref": "task.d3", "items": ["outline.variance"], "posed": "as_source"}}}),
    );
    let written = next["plan_written"].as_str().unwrap_or_default();
    assert!(
        written.contains("an open task is finished first")
            && written.contains("Next in line: new task.d1")
            && !written.contains("Block 1")
            && written.contains("has not agreed to it: Consistency: no past test has asked it.")
            && written.contains("With no task open, ask them about it once"),
        "{next}"
    );
    replied(&e, "p2", "What is the variance of a scaled mean?");

    say(&e, "p3", "a squared over n");
    let after = turn(&e, json!({"message": "talk"}));
    assert!(
        after.get("plan_written").is_none(),
        "said once, not on every turn: {after}"
    );
    replied(&e, "p3", "Yes.");
    say(&e, "p4", "stopping");
    turn(&e, json!({"message": "talk", "end_sitting": true}));
    replied(&e, "p4", "See you.");

    say(&e, "p5", "back again");
    let back = turn(&e, json!({"message": "talk"}));
    assert!(
        lines(&back["state"]).contains("has not agreed to it: Consistency"),
        "a cut nobody has answered for opens the next sitting too: {back}"
    );
    replied(&e, "p5", "Welcome back.");
    map(
        &e,
        json!({"action": "write", "target": "m", "scope": [{"ref": "outline.consistency", "state": "confirm"}]}),
    );
    say(&e, "p6", "stopping");
    turn(&e, json!({"message": "talk", "end_sitting": true}));
    replied(&e, "p6", "See you.");
    say(&e, "p7", "back again");
    let agreed = turn(&e, json!({"message": "talk"}));
    assert!(!lines(&agreed["state"]).contains("not agreed"), "{agreed}");
}

#[test]
fn a_block_at_twice_its_minutes_is_planned_again_when_the_sitting_ends_with_a_task_open() {
    let e = a_block_past_twice_its_minutes_with_a_task_open();
    say(&e, "p2", "I have to stop here");
    let ended = turn(&e, json!({"message": "talk", "end_sitting": true}));
    assert_eq!(ended["planning"]["target"], "m", "{ended}");
    let brief = ended["planning"]["brief"].as_str().unwrap();
    assert!(
        brief.contains("What changed since the plan was last written:")
            && brief.contains("block 1 25 of 10"),
        "{brief}"
    );
}

#[test]
fn answers_under_a_name_the_map_never_had_count_for_the_item_they_are_moved_to() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    say(&e, "p1", "/magnesium:learn the midterm");
    turn(
        &e,
        json!({"message": "answer", "target": "m",
               "answers": [{"items": [{"item": "estimator-bias", "mark": "right"}], "ref": "warm-up", "posed": "as_source", "help": "none", "source": "closed"}]}),
    );
    replied(&e, "p1", "Right.");
    let written = estimators(&e, 40, &["task.d1", "task.d2"]);
    assert!(written.get("error").is_none(), "{written}");
    say(&e, "p2", "yes, the shift goes to zero");
    turn(
        &e,
        json!({"message": "answer",
               "answers": [{"items": [{"item": "outline.consistency", "mark": "right"}], "ref": "shifted-mean", "posed": "as_source", "help": "none", "source": "closed"}]}),
    );
    replied(&e, "p2", "Right.");
    let record = |item: &str| {
        map(&e, json!({"action": "read", "item": item}))["record"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    assert_eq!(record("outline.bias"), "never asked");

    let wrong = v2::tool_output(
        &e,
        "claude",
        THREAD,
        "course_map",
        json!({"action": "write", "move_items": {"a-name-nobody-used": "outline.bias"}}),
    );
    let said = String::from_utf8_lossy(&wrong.stdout).to_string()
        + &String::from_utf8_lossy(&wrong.stderr);
    assert!(
        said.contains("was never on the map and the record has no answers on it"),
        "{said}"
    );

    let moved = map(
        &e,
        json!({"action": "write", "target": "m",
               "move_items": {"estimator-bias": "outline.bias", "shifted-mean": "task.d2"}}),
    );
    assert!(moved.get("error").is_none(), "{moved}");
    let item = map(&e, json!({"action": "read", "item": "outline.bias"}));
    assert_ne!(item["record"], "never asked", "{moved}\n{item}");
    let read = map(&e, json!({"action": "read", "target": "m"}));
    assert_eq!(read["coverage"]["never_asked"], 2, "{read}");
    let closed = map(
        &e,
        json!({"action": "write", "target": "m", "blocks_done": [{"n": 1, "done": "2026-12-01"}]}),
    );
    assert_eq!(
        ids(&closed["rolled_forward"]["tasks"], "task"),
        vec!["task.d1"],
        "the task answered under another name is answered, the other moves on: {closed}"
    );
}

#[test]
fn a_read_for_a_file_gives_each_items_kind_of_knowledge() {
    let _one = crate::support::sources::source_test_guard();
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    let dir = e.workspace.join("Materials");
    std::fs::create_dir_all(&dir).unwrap();
    let text = "# Lecture 8\n\n## Gated units\n\nA reset gate and an update gate.\n\n## Text generation\n\nSample one token at a time.\n";
    std::fs::write(dir.join("lecture-08.md"), text).unwrap();
    crate::support::sources::prepare_text_fixture_separately(&e, "Materials/lecture-08.md", text);
    map(
        &e,
        json!({"action": "write", "target": "m",
               "facts": {"label": "Midterm", "at": "2999-01-02 09:00"},
               "scope": [{"ref": "Materials/lecture-08.md", "state": "in"}]}),
    );
    let before = map(
        &e,
        json!({"action": "read", "file": "Materials/lecture-08.md"}),
    );
    let gated = before["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["title"] == "Gated units")
        .unwrap_or_else(|| panic!("{before}"))["id"]
        .as_str()
        .unwrap()
        .to_owned();
    map(
        &e,
        json!({"action": "write", "items": [{"id": gated, "knowledge_type": "causal"}]}),
    );
    let read = map(
        &e,
        json!({"action": "read", "file": "Materials/lecture-08.md"}),
    );
    let item = read["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["id"] == gated.as_str())
        .unwrap();
    assert_eq!(item["knowledge_type"], "causal", "{read}");
}

#[test]
fn a_search_of_the_record_says_what_changed_on_the_map_since_and_the_map_reads_as_of_a_time() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    map(
        &e,
        json!({"action": "write", "target": "m",
               "facts": {"label": "Midterm", "at": "2999-01-02 09:00"}}),
    );
    std::thread::sleep(std::time::Duration::from_millis(20));
    say(
        &e,
        "p1",
        "/magnesium:learn my midterm is on the second of January",
    );
    let between = chrono::Local::now();
    std::thread::sleep(std::time::Duration::from_millis(20));
    let read = map(&e, json!({"action": "read", "target": "m"}));
    assert!(read.get("earlier_values").is_none(), "{read}");
    map(
        &e,
        json!({"action": "write", "target": "m", "facts": {"at": "2999-01-09 09:00"}}),
    );

    let found = v2::tool(
        &e,
        "claude",
        LESSON,
        "record",
        json!({"action": "search", "words": "midterm second January"}),
    );
    let changed = found["changed_since_the_oldest_hit"]
        .as_array()
        .unwrap_or_else(|| panic!("{found}"));
    assert_eq!(changed.len(), 1, "{found}");
    assert_eq!(changed[0]["target"], "m", "{found}");
    assert_eq!(changed[0]["fact"], "at", "{found}");
    assert_eq!(changed[0]["was"], "2999-01-02 09:00", "{found}");
    assert_eq!(changed[0]["now"], "2999-01-09 09:00", "{found}");

    let read = map(&e, json!({"action": "read", "target": "m"}));
    assert_eq!(
        read["earlier_values"][0]["was"], "2999-01-02 09:00",
        "{read}"
    );

    let then = e
        .command()
        .args(["map", "--json", "--as-of", &between.to_rfc3339()])
        .output()
        .unwrap();
    assert!(then.status.success(), "{then:?}");
    let then: Value = serde_json::from_slice(&then.stdout).unwrap();
    let date = |value: &Value| -> Vec<String> {
        value["facts"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|fact| fact["fact"] == "at")
            .map(|fact| fact["value"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(date(&then), vec!["2999-01-02 09:00"], "{then}");
    let later = (chrono::Local::now() + chrono::Duration::seconds(5)).to_rfc3339();
    let now = e
        .command()
        .args(["map", "--json", "--as-of", &later])
        .output()
        .unwrap();
    let now: Value = serde_json::from_slice(&now.stdout).unwrap();
    assert_eq!(date(&now), vec!["2999-01-09 09:00"], "{now}");
    assert!(
        now["facts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|fact| fact["fact"] == "rollover_hour" && fact["value"] == "4"),
        "{now}"
    );

    let text = e
        .command()
        .args(["map", "--as-of", &between.to_rfc3339()])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&text.stdout).into_owned();
    assert!(text.contains("m at: 2999-01-02 09:00 (from "), "{text}");
    assert!(text.contains(", changed "), "{text}");
    let bad = e
        .command()
        .args(["map", "--as-of", "tuesday"])
        .output()
        .unwrap();
    assert!(!bad.status.success(), "{bad:?}");
}

#[test]
fn a_source_search_gives_the_map_items_the_planner_summed_up_and_none_from_an_ignored_file() {
    let _one = crate::support::sources::source_test_guard();
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    let dir = e.workspace.join("Materials");
    std::fs::create_dir_all(&dir).unwrap();
    let text = "# Estimating spread\n\n## Bessel's correction\n\nThe unbiased estimator uses a denominator one smaller than the count.\n";
    std::fs::write(dir.join("spread.md"), text).unwrap();
    crate::support::sources::prepare_text_fixture_separately(&e, "Materials/spread.md", text);
    map(
        &e,
        json!({"action": "write", "target": "m",
               "facts": {"label": "Midterm", "at": "2999-01-02 09:00"},
               "scope": [{"ref": "Materials/spread.md", "state": "in"}]}),
    );
    let read = map(&e, json!({"action": "read", "file": "Materials/spread.md"}));
    let section = read["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["title"] == "Bessel's correction")
        .unwrap_or_else(|| panic!("{read}"))["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let query = json!({"query": "why divide sample variance by n-1", "path_prefix": "Materials"});
    let before = v2::tool(&e, "claude", THREAD, "search_sources", query.clone());
    assert!(before.get("on_the_map").is_none(), "{before}");
    assert_eq!(before["hits"], json!([]), "{before}");

    map(
        &e,
        json!({"action": "write", "items": [{"id": section,
               "note": "why the sample variance divides by n − 1 rather than n"}]}),
    );
    let found = v2::tool(&e, "claude", THREAD, "search_sources", query.clone());
    assert_eq!(found["hits"], json!([]), "{found}");
    let on_the_map = found["on_the_map"]
        .as_array()
        .unwrap_or_else(|| panic!("{found}"));
    assert_eq!(on_the_map.len(), 1, "{found}");
    assert_eq!(on_the_map[0]["item"], section.as_str(), "{found}");
    assert_eq!(on_the_map[0]["path"], "Materials/spread.md", "{found}");
    assert_eq!(on_the_map[0]["anchor_kind"], "line", "{found}");
    assert_eq!(on_the_map[0]["anchor_start"], 3, "{found}");
    let elsewhere = v2::tool(
        &e,
        "claude",
        THREAD,
        "search_sources",
        json!({"query": "why divide sample variance by n-1", "path_prefix": "Study"}),
    );
    assert!(elsewhere.get("on_the_map").is_none(), "{elsewhere}");

    std::fs::write(
        e.workspace
            .join(crate::support::CONTROL_DIR)
            .join("magnesiumignore"),
        "Materials/spread.md\n",
    )
    .unwrap();
    let ignored = v2::tool(&e, "claude", THREAD, "search_sources", query);
    assert!(ignored.get("on_the_map").is_none(), "{ignored}");
    assert!(
        !ignored.to_string().contains("sample variance divides"),
        "{ignored}"
    );
}
