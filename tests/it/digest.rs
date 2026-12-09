use crate::support::{TestEnvironment, v2};
use serde_json::{Value, json};
use std::fs;
use std::path::Path;

const THREAD: &str = "digest";

fn digest(e: &TestEnvironment) -> Value {
    let output = e.command().arg("digest").output().unwrap();
    assert!(output.status.success(), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

fn update(e: &TestEnvironment, request: Value) -> Value {
    let receipt = v2::tool(e, "claude", THREAD, "learning_step", request);
    assert_eq!(receipt["update_status"], "committed", "{receipt}");
    receipt
}

fn seed_lesson(e: &TestEnvironment) {
    let started = v2::start(e, "claude", THREAD);
    let session = started["references"]["session"].as_str().unwrap();
    let captured = update(
        e,
        json!({"schema":"learner-model/v2","action":"update","request_id":"capture",
        "session":{"operation":"use","session_id":session,"expected_revision":1},
        "reported_events":[{"external_event_key":"work","speaker":"learner","kind":"message",
            "text":"In 2x² + 7x + 3, b = 7.","occurred_at_ms":1}]}),
    );
    let event = &captured["captured_event_ids"][0];
    let reviews = [
        ("now", "Name b in a new quadratic", Some(0_i64)),
        ("undated", "Explain the sign of b", None),
        (
            "later",
            "Use b in the discriminant",
            Some(32_503_680_000_000_i64),
        ),
    ]
    .map(|(name, purpose, due)| {
        json!({"operation":"create","client_ref":name,"memory_id":"memory","purpose":purpose,
            "reason":"Spaced retrieval.","due_at_ms":due})
    });
    update(
        e,
        json!({"schema":"learner-model/v2","action":"update","request_id":"lesson",
        "session":{"operation":"use","session_id":session,"expected_revision":2},
        "observations":[{"client_ref":"work","kind":"learner_work",
            "description":"Identified b in one example.",
            "events":[{"event_id":event,"role":"learner_response"}]}],
        "memory_edits":[{"operation":"create","client_ref":"memory",
            "record":{"title":"Coefficient roles","scope":"Algebra","summary":"Correct on one example.",
                "state_text":"Transfer untested.","current_basis":[{"new_observation":"work"}]},
            "reason":"Keep local evidence.","change_basis":[{"new_observation":"work"}]}],
        "review_updates":reviews,
        "event_dispositions":[{"event_id":event,"outcome":"processed"}],
        "checkpoint":{"current_problem":"Midterm 1 Diagnostic marked",
            "working_diagnosis":"b correct once",
            "next_action":"Cold redo of the 2 open gaps, then sit Paper1-Easy",
            "memory_refs":[{"memory_id":"memory","revision":"after_edit"}],"pending_task":null}}),
    );
}

fn write_plan(root: &Path) {
    let dir = root.join("Study/midterm-1");
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("plan.md"),
        "# Midterm 1: study plan\n\n## 1. Facts\n\n| Item | Value |\n|---|---|\n| Target | Midterm 1 |\n| When | 2999-01-02 18:00 |\n\n## 6. Blocks\n\n| # | Block | Purpose |\n|---|---|---|\n| 1 | Diagnostic | find gaps |\n| 2 | Paper1-Easy | ramp |\n",
    )
    .unwrap();
    fs::write(
        dir.join("gap-log.md"),
        "# Gap log\n\n## Gaps\n\n| # | Date | Paper | Q | Passes | Next redo | Status |\n|---|---|---|---|---|---|---|\n\
         | 1 | 2000-01-01 | Diagnostic | Q2 | | 2999-01-01 | open |\n\
         | 2 | 2000-01-01 | Diagnostic | Q4 | 2000-01-02 pass | 2000-01-05 | 1 of 3 |\n\
         | 3 | 2000-01-01 | Diagnostic | Q5 | 2000-01-02 pass, 2000-01-05 pass | 2000-01-12 | 2 of 3 |\n\
         | 4 | 2000-01-01 | Diagnostic | Q6 | 2000-01-02 pass, 2000-01-05 pass, 2000-01-12 pass | | closed |\n\
         | 5 | 2000-01-01 | Diagnostic | Q7 | 2000-01-03 fail | | open |\n\n\
         ## Scores\n\n| Paper | Date | Score |\n|---|---|---|\n| Diagnostic | 2026-10-14 | 14/30 |\n",
    )
    .unwrap();
}

fn tree(root: &Path) -> Vec<(String, Vec<u8>)> {
    let mut files = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path);
            } else {
                files.push((path.display().to_string(), fs::read(&path).unwrap()));
            }
        }
    }
    files.sort();
    files
}

#[test]
fn digest_reports_files_and_plans_and_nothing_an_earlier_version_kept_without_writing() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    seed_lesson(&e);
    write_plan(&e.workspace);
    fs::write(e.workspace.join("AGENTS.md"), "setup text").unwrap();
    let before = tree(&e.workspace);

    let value = digest(&e);

    assert_eq!(
        tree(&e.workspace),
        before,
        "magnesium digest changed the folder"
    );
    assert_eq!(value["active"], true);
    assert_eq!(
        value["files"],
        json!({"count":3,"listed":["Study/","Study/midterm-1/","lesson.md"],"truncated":false})
    );
    assert_eq!(
        value["record"],
        json!({"sessions": [], "checks": {"due": 0, "first": null}}),
        "the lesson, the note and the reviews an earlier version kept are not the record: {value}"
    );

    let plan = &value["plans"][0];
    assert_eq!(plan["target"], "midterm-1");
    assert_eq!(plan["title"], "Midterm 1");
    assert_eq!(plan["date"], "2999-01-02");
    assert!(plan["days_left"].as_i64().unwrap() > 1000);
    assert_eq!(plan["blocks"], json!(["Diagnostic", "Paper1-Easy"]));
    for gone in ["unfixed_gaps", "redos_due", "first_due", "gap_log_from"] {
        assert!(plan.get(gone).is_none(), "{gone}: {plan}");
    }
    assert!(
        plan.get("checks_due").is_none(),
        "a plan the course map does not hold has no checks: {plan}"
    );
    assert_eq!(plan["scores"][0]["score"], "14/30");
    assert_eq!(plan["planned_sessions_today"], json!([]));
    assert_eq!(plan["unreadable"], json!([]));
    assert_eq!(plan["session"], Value::Null);
}

#[test]
fn digest_reports_the_last_conversation_and_the_checks_due_from_the_record_without_writing() {
    use crate::support::lessons;
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    lessons::map(
        &e,
        "m",
        "Midterm",
        &[("d1", "roots of a factored quadratic"), ("d2", "sign of b")],
    );
    lessons::prompt(&e, "p0", "/magnesium:papers m");
    lessons::turn(&e, json!({"message": "talk", "target": "m"}));
    lessons::stop(&e, "p0", "Where shall we start?");
    lessons::answered_before(&e, "task.d2", 2, "wrong", "missed");
    let before = tree(&e.workspace);

    let value = digest(&e);

    assert_eq!(
        tree(&e.workspace),
        before,
        "magnesium digest changed the folder"
    );
    let session = &value["record"]["sessions"][0];
    assert_eq!(session["goal"], "Midterm", "{value}");
    assert_eq!(session["target"], "m", "{value}");
    assert_eq!(session["days_ago"], 0, "{value}");
    assert_eq!(session["has_pending_task"], false, "{value}");
    assert_eq!(
        value["record"]["checks"],
        json!({"due": 1, "first": {"item": "task.d2", "title": "sign of b", "more_due": 0}}),
        "{value}"
    );
    let plan = &value["plans"][0];
    assert_eq!(plan["target"], "m", "{plan}");
    assert_eq!(plan["checks_due"], 1, "{plan}");
    assert_eq!(plan["first_check"]["title"], "sign of b", "{plan}");
    assert_eq!(plan["session"]["goal"], "Midterm", "{plan}");
}

#[test]
fn digest_reads_the_scores_in_a_log_an_earlier_version_kept_and_counts_none_of_its_rows() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    let dir = e.workspace.join("Study/final");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("plan.md"), "# Final: study plan\n").unwrap();
    fs::write(
        dir.join("gap-log.md"),
        "# Gap log: final\n\n## Gaps\n\n| # | Date | Paper | Q | Passes | Next redo | Status |\n|---|---|---|---|---|---|---|\n\
         | 1 | 2000-01-01 | Diagnostic | Q2 | | 2000-01-02 | open |\n\
         | 2 | 2000-01-01 | Diagnostic | Q3 | 2000-01-02 | open |\n\
         | 3 | 2000-01-01 | Diagnostic | Q4 | | next Tuesday | open |\n\n\
         ## Scores\n\n| Paper | Date | Score |\n|---|---|---|\n| Diagnostic | 2000-01-01 | 9/20 |\n",
    )
    .unwrap();

    let plan = &digest(&e)["plans"][0];

    assert_eq!(plan["target"], "final");
    assert_eq!(
        plan["scores"],
        json!([{"paper": "Diagnostic", "date": "2000-01-01", "score": "9/20"}])
    );
    assert_eq!(plan["unreadable"], json!([]), "{plan}");
    for gone in ["unfixed_gaps", "redos_due", "first_due"] {
        assert!(plan.get(gone).is_none(), "{gone}: {plan}");
    }

    fs::write(dir.join("gap-log.md"), vec![b'x'; 300 * 1024]).unwrap();
    let plan = &digest(&e)["plans"][0];
    assert_eq!(plan["scores"], json!([]), "{plan}");
    assert_eq!(plan["unreadable"], json!([]), "{plan}");
}

#[test]
fn digest_reads_the_plan_the_course_map_writes() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    let written = v2::tool(
        &e,
        "claude",
        "plan",
        "course_map",
        json!({
            "action": "write",
            "target": "final",
            "facts": {
                "label": "Final exam",
                "at": "2999-01-02 09:00",
                "sessions": ["If it is 07:30, then I do the due cold redos at my desk."]
            },
            "items": [{"kind": "task", "title": "Section A test", "ref": "a1"}],
            "blocks": [{"title": "Section A", "tasks": ["task.a1"], "minutes": 40, "opens_with": "test"}]
        }),
    );
    assert_eq!(
        written["pages"],
        json!(["Study/final/map.md", "Study/final/plan.md"]),
        "{written}"
    );

    let value = digest(&e);

    let plan = &value["plans"][0];
    assert_eq!(plan["title"], "Final exam", "{value}");
    assert_eq!(plan["date"], "2999-01-02");
    assert_eq!(plan["blocks"], json!(["Section A"]));
    assert_eq!(plan["unreadable"], json!([]));
    assert_eq!(plan["planned_sessions_today"], json!(["07:30"]));
}

#[test]
fn digest_of_a_new_study_folder_is_empty_and_outside_one_is_inactive() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    let outside = digest(&e);
    assert_eq!(
        outside,
        json!({"active":false,"reason":"workspace_not_initialized","window_features":6})
    );
    assert!(!e.workspace.join(crate::support::CONTROL_DIR).exists());

    v2::init(&e);
    let value = digest(&e);
    assert_eq!(value["plans"], json!([]));
    assert_eq!(value["record"]["sessions"], json!([]));
    assert_eq!(value["record"]["checks"], json!({"due": 0, "first": null}));
    assert_eq!(value["files"]["listed"], json!(["lesson.md"]));
}

fn record_copies(control: &Path) -> usize {
    fs::read_dir(control.join("backups"))
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .filter(|entry| {
                    entry
                        .file_name()
                        .to_string_lossy()
                        .starts_with("state-schema-")
                })
                .count()
        })
        .unwrap_or(0)
}

#[test]
fn digest_of_a_folder_an_earlier_version_set_up_asks_for_an_upgrade_and_changes_nothing() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    let control = e.workspace.join(crate::support::CONTROL_DIR);
    let store = control.join("state.sqlite");
    let id: String = rusqlite::Connection::open(&store)
        .unwrap()
        .query_row("SELECT workspace_id FROM workspace_meta", [], |r| r.get(0))
        .unwrap();
    fs::remove_file(&store).unwrap();
    let old = rusqlite::Connection::open(&store).unwrap();
    old.execute_batch(include_str!("../fixtures/learner_model/schema-2.sql"))
        .unwrap();
    old.execute(
        "INSERT INTO workspace_meta(singleton,workspace_id,storage_family,schema_version,created_at_ms)
           VALUES(1,?1,'learner-model/v2',2,1000)",
        [&id],
    )
    .unwrap();
    drop(old);
    let before = fs::read(&store).unwrap();

    let value = digest(&e);
    assert_eq!(value["active"], true, "{value}");
    assert_eq!(value["upgrade_needed"], true, "{value}");
    assert!(value.get("plans").is_none(), "{value}");
    assert_eq!(fs::read(&store).unwrap(), before, "the record is as it was");
    assert_eq!(record_copies(&control), 0, "no copy was made");

    let output = e
        .command()
        .args(["init", "--upgrade-instructions", "--json"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(record_copies(&control), 1);
    let value = digest(&e);
    assert!(value.get("upgrade_needed").is_none(), "{value}");
    assert_eq!(value["record"]["sessions"], json!([]));

    let pointer = control.join("instructions/active.json");
    let current = fs::read(&pointer).unwrap();
    fs::write(
        &pointer,
        format!(
            "{{\"bundle_version\":2,\"bundle_hash\":\"{}\"}}",
            "a".repeat(64)
        ),
    )
    .unwrap();
    assert_eq!(digest(&e)["upgrade_needed"], true);
    fs::write(&pointer, current).unwrap();
    assert!(digest(&e).get("upgrade_needed").is_none());
}

#[test]
fn digest_counts_the_problems_on_file_and_says_nothing_of_them_when_there_are_none() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    assert!(digest(&e).get("problems").is_none());
    let file = e
        .workspace
        .join(crate::support::CONTROL_DIR)
        .join("problems.jsonl");
    let kept = concat!(
        "{\"at_ms\":1,\"from\":\"tutor\",\"problem\":\"week4.pdf could not be read\"}\n",
        "{\"at_ms\":2,\"from\":\"planner\",\"problem\":\"inventory listed no files\"}\n",
    );
    fs::write(&file, kept).unwrap();
    let problems = &digest(&e)["problems"];
    assert_eq!(problems["count"], 2, "{problems}");
    assert!(
        problems["file"]
            .as_str()
            .unwrap()
            .ends_with("problems.jsonl"),
        "{problems}"
    );
    assert_eq!(fs::read_to_string(&file).unwrap(), kept);
}
