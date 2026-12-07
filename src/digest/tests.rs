use super::*;

const PLAN: &str = "# Midterm 1: study plan\n\n## 1. Facts\n\n| Item | Value |\n|---|---|\n| Target | Midterm 1 |\n| When | 2026-10-23 18:00 |\n| Length | <minutes> |\n\n## 6. Blocks\n\n| # | Block | Purpose |\n|---|---|---|\n| 1 | Diagnostic | find gaps |\n| 2 | Cold redo | close gaps |\n\n## 7. Must know cold\n\n- Km\n";
const GAPS: &str = "# Gap log\n\n## Gaps\n\n| # | Date | Paper | Status |\n|---|---|---|---|\n| 1 | 2026-10-14 | Diagnostic | open |\n| 2 | 2026-10-14 | Diagnostic | closed |\n| 3 | 2026-10-14 | Diagnostic | Open |\n\n## Scores\n\n| Paper | Date | Score | Time used |\n|---|---|---|---|\n| Diagnostic | 2026-10-14 | 14/30 | 40/45 min |\n| <PAPER> | <YYYY-MM-DD> | <score> | |\n";

#[test]
fn plan_digest_reads_facts_blocks_and_scores() {
    let today = NaiveDate::from_ymd_opt(2026, 10, 16).unwrap();
    let value = plan_digest("midterm-1", PLAN, GAPS, today, &[]);
    assert_eq!(value["title"], "Midterm 1");
    assert_eq!(value["date"], "2026-10-23");
    assert_eq!(value["days_left"], 7);
    assert_eq!(value["blocks"], json!(["Diagnostic", "Cold redo"]));
    assert!(value.get("unfixed_gaps").is_none() && value.get("redos_due").is_none());
    assert_eq!(
        value["scores"],
        json!([{"paper":"Diagnostic","date":"2026-10-14","score":"14/30"}])
    );
    assert_eq!(value["session"], Value::Null);
}

#[test]
fn reshaped_tables_are_read_by_header_name() {
    let plan = "## 1. Facts\n\n| Item | Value |\n|---|---|\n| When | Wed Oct 21, 12:30 |\n\n## 6. Blocks\n\n| # | Day | Block | Status |\n|---|---|---|---|\n| 1 | Fri 16 | Diagnostic | done |\n| 2 | Sat 17 | Cold redo | |\n";
    let gaps = "## Gaps\n\n| # | Date | Paper | Status | Notes |\n|---|---|---|---|---|\n| 1 | 2026-10-15 | Diagnostic | open | teach first |\n| 2 | 2026-10-15 | Diagnostic | closed | |\n\n## Scores\n\n| Date | Paper | Time used | Score |\n|---|---|---|---|\n| 2026-10-15 | Diagnostic | 44/45 min | 18/30 |\n";
    let today = NaiveDate::from_ymd_opt(2026, 10, 16).unwrap();
    let value = plan_digest("midterm-1", plan, gaps, today, &[]);
    assert_eq!(value["blocks"], json!(["Diagnostic", "Cold redo"]));
    assert_eq!(
        value["scores"],
        json!([{"paper":"Diagnostic","date":"2026-10-15","score":"18/30"}])
    );
    assert_eq!(value["when"], "Wed Oct 21, 12:30");
    assert_eq!(value["date"], Value::Null);
    assert_eq!(value["days_left"], Value::Null);
}

#[test]
fn a_plan_with_nothing_filled_in_gives_no_facts() {
    let today = NaiveDate::from_ymd_opt(2026, 10, 16).unwrap();
    let scores = "## Scores\n\n| Paper | Date | Score |\n|---|---|---|\n| <PAPER> | <YYYY-MM-DD> | <score>/<marks> |\n";
    let value = plan_digest("final", "", scores, today, &[]);
    assert_eq!(value["title"], Value::Null);
    assert_eq!(value["date"], Value::Null);
    assert_eq!(value["blocks"], json!([]));
    assert_eq!(value["scores"], json!([]));
    assert_eq!(value["planned_sessions_today"], json!([]));
    assert_eq!(value["unreadable"], json!([]));
}

#[test]
fn a_missing_sessions_section_leaves_the_rest_of_the_digest() {
    let today = NaiveDate::from_ymd_opt(2026, 10, 20).unwrap();
    let without = plan_digest("midterm-1", PLAN, GAPS, today, &[]);
    assert_eq!(without["planned_sessions_today"], json!([]));
    assert_eq!(without["unreadable"], json!([]));
}

#[test]
fn a_gaps_table_the_older_tutor_kept_is_neither_counted_nor_reported() {
    let today = NaiveDate::from_ymd_opt(2026, 10, 20).unwrap();
    let gaps = "## Gaps\n\n| # | Date | Paper | Next redo | Status |\n|---|---|---|---|---|\n| 1 | 2026-10-14 | Diagnostic |\n| 2 | 2026-10-14 | Diagnostic | 2026-10-15 | open |\n";
    let value = plan_digest("midterm-1", PLAN, gaps, today, &[]);
    assert_eq!(value["unreadable"], json!([]));
    for gone in ["unfixed_gaps", "redos_due", "first_due", "gap_log_from"] {
        assert!(value.get(gone).is_none(), "{gone}");
    }
}

#[test]
fn a_plan_is_tied_to_the_last_conversation_on_its_target() {
    let today = NaiveDate::from_ymd_opt(2026, 10, 20).unwrap();
    let session = |target: Option<&str>, goal: &str| Session {
        target: target.map(str::to_owned),
        value: json!({"goal": goal}),
    };
    let sessions = [
        session(None, "Lesson"),
        session(Some("final"), "Final"),
        session(Some("midterm-1"), "Midterm 1"),
        session(Some("midterm-1"), "an earlier one"),
    ];
    let value = plan_digest("midterm-1", PLAN, "", today, &sessions);
    assert_eq!(value["session"], json!({"goal": "Midterm 1"}));
    let none = plan_digest("quiz", PLAN, "", today, &sessions[..2]);
    assert_eq!(none["session"], Value::Null);
}

#[test]
fn sessions_lines_it_cannot_read_are_reported_not_treated_as_no_plan() {
    let today = NaiveDate::from_ymd_opt(2026, 10, 20).unwrap();
    let mut without = plan_digest("midterm-1", PLAN, GAPS, today, &[]);
    without["unreadable"] = json!([]);
    let plan = format!(
        "{PLAN}\n## 14. Sessions\n\n- If it is Tuesday at 8am, then I do the due cold redos.\n"
    );
    let value = plan_digest("midterm-1", &plan, GAPS, today, &[]);
    let items = value["unreadable"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| item["file"] == "Study/midterm-1/plan.md")
        .collect::<Vec<_>>();
    assert_eq!(items.len(), 1, "{value}");
    assert_eq!(items[0]["section"], "Sessions");
    let line = plan.lines().position(|line| line.contains("8am")).unwrap() + 1;
    assert_eq!(items[0]["line"], line);
    let mut rest = value.clone();
    rest["unreadable"] = json!([]);
    assert_eq!(rest, without);
}

#[test]
fn goals_match_a_target_by_slug_or_title() {
    assert!(names_target("Midterm 1 practice papers", "midterm-1", None));
    assert!(names_target("Study for ch6-7", "ch6-7", None));
    assert!(names_target(
        "BIO final review",
        "final",
        Some("Final exam")
    ));
    assert!(!names_target(
        "Week 4: enzyme kinetics",
        "midterm-1",
        Some("Midterm 1")
    ));
}

#[test]
fn long_text_is_clipped_on_a_character_boundary() {
    let long = "é".repeat(MAX_TEXT_CHARS + 5);
    let clipped = clip(&long);
    assert!(clipped.ends_with("..."));
    assert_eq!(clipped.chars().count(), MAX_TEXT_CHARS + 3);
}

#[test]
fn every_digest_says_which_window_features_it_supports() {
    for value in [
        json!({"active": false, "reason": "workspace_not_initialized"}),
        json!({"active": true, "upgrade_needed": true}),
        json!({"active": true, "plans": []}),
    ] {
        let said = with_window_features(value.clone());
        assert_eq!(said["window_features"], json!(WINDOW_FEATURES));
        assert_eq!(said["active"], value["active"], "the rest is unchanged");
    }
}
