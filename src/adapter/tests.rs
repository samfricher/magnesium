use super::*;
use serde_json::json;
pub(super) fn fixture() -> (
    std::path::PathBuf,
    crate::learner::LearnerStore,
    HostIdentity,
) {
    let root = std::env::temp_dir().join(crate::learner::store::new_id("host-test").unwrap());
    std::fs::create_dir_all(root.join(crate::workspace::CONTROL_DIR)).unwrap();
    std::fs::write(
        root.join(crate::workspace::CONTROL_DIR).join("config.toml"),
        "schema_version = 1\nworkspace_id = \"host-test\"\n",
    )
    .unwrap();
    let store = crate::learner::LearnerStore::initialize(
        &root
            .join(crate::workspace::CONTROL_DIR)
            .join("state.sqlite"),
        "host-test",
    )
    .unwrap();
    (
        root,
        store,
        HostIdentity::claude("native-host-test").unwrap(),
    )
}
#[test]
fn native_hooks_capture_only_active_work_deduplicate_turns_and_keep_raw_on_failed_interpretation() {
    let (root, store, host) = fixture();
    let context = host_context(&host);
    let notice =
        host_user_prompt_submit(&root, &host, Some("ordinary"), None, "private coding text")
            .unwrap()
            .unwrap();
    assert!(notice.contains("native_capture.ticket="));
    assert!(notice.len() <= 512);
    assert_eq!(
        store
            .conn
            .query_row("SELECT count(*) FROM learning_events", [], |r| r
                .get::<_, i64>(0))
            .unwrap(),
        0
    );
    store.update(&context,json!({"schema":"learner-model/v2","action":"update","request_id":"start","session":{"operation":"start","client_ref":"s","goal":"Quadratic coefficients"}})).unwrap();
    let notice = host_user_prompt_submit(
        &root,
        &host,
        Some("one"),
        None,
        "I think b is another unknown.",
    )
    .unwrap()
    .unwrap();
    assert!(notice.contains("pending 1"));
    assert!(notice.len() <= 512);
    host_user_prompt_submit(
        &root,
        &host,
        Some("one"),
        None,
        "I think b is another unknown.",
    )
    .unwrap();
    host_user_prompt_submit(
        &root,
        &host,
        Some("two"),
        None,
        "I think b is another unknown.",
    )
    .unwrap();
    assert_eq!(
        store
            .conn
            .query_row(
                "SELECT count(*) FROM learning_events WHERE origin='host_observed'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
        2
    );
    assert!(store.update(&context,json!({"schema":"learner-model/v2","action":"update","request_id":"bad","memory_edits":[{"operation":"unsupported"}]})).is_err());
    assert_eq!(
        store
            .conn
            .query_row(
                "SELECT count(*) FROM learning_events WHERE processing='pending'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
        2
    );
    host_response_stop_with_delivery(
        &root,
        &host,
        "two",
        Some("b labels the fixed coefficient of x."),
    )
    .unwrap();
    let (speaker, origin): (String, String) = store
        .conn
        .query_row(
            "SELECT speaker,origin FROM learning_events WHERE kind='delivery'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(
        (speaker.as_str(), origin.as_str()),
        ("tutor", "host_observed")
    );
    drop(store);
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
            "the checks due",
            " Checks due: 4 to ask on their own, 2 carried by the plan's next tasks, of 31 on the ask-again list.".to_owned(),
        ),
        (
            "the replies that set no task",
            " Your last 3 replies set no task.".to_owned(),
        ),
        (
            "the minutes on the open task",
            " On the open task's items this sitting: 41 min over 12 turns.".to_owned(),
        ),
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
    let long = |word: &str| format!(" {}.", vec![word; 60].join(" "));
    let facts = vec![
        ("the open task", long("open")),
        ("the checks due", long("due")),
        ("the minutes on the open task", long("minutes")),
        ("the course map's counts", long("counts")),
    ];
    let limit = NoticeHook::UserPromptSubmit.turn_notice_limit();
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
        (
            "the replies that set no task",
            " Your last 3 replies set no task.".to_owned(),
        ),
        (
            "the minutes on the open task",
            " On the open task's items this sitting: 4 min over 2 turns.".to_owned(),
        ),
    ];
    let notice = turn_notice(NoticeHook::UserPromptSubmit, facts.clone());
    assert!(
        facts.iter().all(|(_, fact)| notice.contains(fact.as_str())),
        "{notice}"
    );
    assert!(!notice.contains("Left out"), "{notice}");
}
