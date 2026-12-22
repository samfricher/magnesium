use super::*;
use serde_json::json;
pub(super) fn fixture() -> (std::path::PathBuf, Workspace, HostIdentity) {
    let root = std::env::temp_dir().join(crate::ids::new_id("host-test").unwrap());
    std::fs::create_dir_all(root.join(crate::workspace::CONTROL_DIR)).unwrap();
    std::fs::write(
        root.join(crate::workspace::CONTROL_DIR).join("config.toml"),
        "schema_version = 1\nworkspace_id = \"host-test\"\n",
    )
    .unwrap();
    let workspace = Workspace::discover(&root).unwrap().unwrap();
    (
        root,
        workspace,
        HostIdentity::claude("native-host-test").unwrap(),
    )
}
pub(super) fn record(workspace: &Workspace) -> crate::record::store::Record {
    crate::record::store::open(workspace).unwrap()
}
pub(super) fn messages(workspace: &Workspace) -> i64 {
    record(workspace)
        .query_row("SELECT count(*) FROM messages", [], |r| r.get(0))
        .unwrap()
}
#[test]
fn native_hooks_capture_only_active_work_deduplicate_turns_and_keep_raw_on_a_refused_turn() {
    let (root, workspace, host) = fixture();
    let context = host_context(&host);
    let notice =
        host_user_prompt_submit(&root, &host, Some("ordinary"), None, "private coding text")
            .unwrap()
            .unwrap();
    assert!(notice.contains("with ticket \""), "{notice}");
    assert!(!notice.contains("private coding text"));
    assert!(notice.len() <= 512, "{}", notice.len());
    assert_eq!(messages(&workspace), 0);
    host_response_stop_with_delivery(&root, &host, "ordinary", Some("private coding reply"))
        .unwrap();
    assert_eq!(messages(&workspace), 0);
    crate::record::open_lesson(&workspace, &context).unwrap();
    let said = "I think b is another unknown.";
    for turn in ["one", "one", "two"] {
        let notice = host_user_prompt_submit(&root, &host, Some(turn), None, said)
            .unwrap()
            .unwrap();
        assert!(notice.contains("call turn once"), "{notice}");
    }
    assert_eq!(messages(&workspace), 2);
    let waiting = || crate::record::log::waiting(&record(&workspace), &context).unwrap();
    let kept = waiting();
    assert_eq!(kept.len(), 2);
    let refused = dispatch_with_host(
        &root,
        "turn",
        json!({"message": "answer", "answers": [{"items": []}]}),
        Some(context.clone()),
    );
    assert!(refused.is_err(), "{refused:?}");
    assert_eq!(waiting(), kept);
    host_response_stop_with_delivery(
        &root,
        &host,
        "two",
        Some("b labels the fixed coefficient of x."),
    )
    .unwrap();
    let (speaker, origin): (String, String) = record(&workspace)
        .query_row(
            "SELECT speaker, origin FROM messages WHERE kind = 'delivery'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(
        (speaker.as_str(), origin.as_str()),
        ("tutor", "host_observed")
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_message_the_tutor_reports_stays_reported_when_its_turn_is_sent_again() {
    let (root, workspace, host) = fixture();
    let context = host_context(&host);
    let conn = record(&workspace);
    crate::record::log::capture_opening(
        &conn,
        &context,
        &NewMessage {
            key: "turn:t-lost".into(),
            speaker: Speaker::Learner,
            kind: MESSAGE.into(),
            text: "b is the unknown".into(),
            metadata: Metadata::default(),
        },
        Origin::ModelReported,
        1_000,
    )
    .unwrap();
    dispatch_with_host(
        &root,
        "turn",
        json!({"message": "talk", "learner_text": "b is the unknown"}),
        Some(context),
    )
    .unwrap();
    let reported: bool = conn
        .query_row("SELECT learner_reported FROM turns", [], |r| r.get(0))
        .unwrap();
    assert!(reported);
    assert_eq!(messages(&workspace), 1);
    drop(conn);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_turn_notice_holds_every_fact_of_a_task_with_eighteen_items() {
    let items: Vec<String> = (1..=18).map(|n| format!("lecture-08.{n}")).collect();
    let open = format!(
        " Open task: big ({}), posed as the source poses it.",
        items.join(", ")
    );
    let open: String = open.chars().take(215).collect();
    let facts = vec![
        ("the open task", open),
        (
            "what is next in line",
            " Next in line: again lecture-08.3 as lecture-08.3.b, then new assignment-4.q2; 29 more to come back.".to_owned(),
        ),
        ("answers only", " Answers only: on.".to_owned()),
        (
            "the course map's counts",
            " Course map, midterm-2: 214 items in scope, 96 never asked, 31 asked by no planned task, 12 due.".to_owned(),
        ),
    ];
    let notice = turn_notice(NoticeHook::UserPromptSubmit, facts.clone());
    let missing: Vec<&str> = facts
        .iter()
        .filter(|(_, fact)| !notice.contains(fact.as_str()))
        .map(|(name, _)| *name)
        .collect();
    assert!(
        missing.is_empty() || notice.contains("Left out for room"),
        "left out with no word: {missing:#?}\n{notice}"
    );
    assert!(missing.is_empty(), "{missing:#?}\n{notice}");
    assert!(!notice.contains("Left out"), "{notice}");
}

#[test]
fn a_turn_notice_that_cannot_hold_every_fact_names_what_it_left_out() {
    let long = |word: &str| format!(" {}.", vec![word; 90].join(" "));
    let facts = vec![
        ("the open task", long("open")),
        ("what is next in line", long("next")),
        ("answers only", long("only")),
        ("the course map's counts", long("counts")),
    ];
    let limit = NoticeHook::UserPromptSubmit.limit();
    let notice = turn_notice(NoticeHook::UserPromptSubmit, facts.clone());
    assert!(notice.len() <= limit, "{}: {notice}", notice.len());
    let missing: Vec<&str> = facts
        .iter()
        .filter(|(_, fact)| !notice.contains(fact.as_str()))
        .map(|(name, _)| *name)
        .collect();
    assert!(
        !missing.is_empty(),
        "the case is meant to overflow: {notice}"
    );
    assert!(
        notice.ends_with(&format!(" Left out for room: {}.", missing.join(", "))),
        "left out with no word: {missing:#?}\n{notice}"
    );
    assert!(
        notice.contains(&facts[0].1),
        "the first fact stays: {notice}"
    );
}

#[test]
fn a_turn_notice_with_room_for_every_fact_leaves_nothing_out_and_says_nothing_more() {
    let facts = vec![
        (
            "the open task",
            " Open task: mean.q1 (mean), posed as the source poses it.".to_owned(),
        ),
        ("answers only", " Answers only: on.".to_owned()),
        (
            "what is next in line",
            " Nothing is waiting in line.".to_owned(),
        ),
    ];
    let notice = turn_notice(NoticeHook::UserPromptSubmit, facts.clone());
    assert!(
        facts.iter().all(|(_, fact)| notice.contains(fact.as_str())),
        "{notice}"
    );
    assert!(!notice.contains("Left out"), "{notice}");
}
