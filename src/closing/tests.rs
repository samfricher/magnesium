use super::*;

fn day(text: &str) -> NaiveDate {
    NaiveDate::parse_from_str(text, "%Y-%m-%d").unwrap()
}

fn named(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

fn closing(earned: &[&str], proved: &[&str], next: &[(&str, &[&str])]) -> Closing {
    Closing {
        today: day(TODAY),
        earned: named(earned),
        proved: named(proved),
        next: next
            .iter()
            .map(|(on, names)| (day(on), named(names)))
            .collect(),
        first_tried: FirstTried::default(),
    }
}

const TODAY: &str = "2026-11-16";
const LONG: &str = "when to use the t distribution rather than the normal, for a small sample whose standard deviation is not known";

#[test]
fn a_pass_today_and_the_first_day_another_can_count_make_two_lines() {
    let closing = closing(
        &["slope and Km"],
        &[],
        &[
            ("2026-11-17", &["rate equation"]),
            ("2026-11-19", &["slope and Km"]),
        ],
    );
    assert_eq!(
        closing.lines(),
        [
            "Earned today: a pass on slope and Km.",
            "Can count from tomorrow: rate equation.",
        ]
    );
    assert_eq!(
        closing.to_json()["next"].as_array().unwrap().len(),
        2,
        "the data keeps every day"
    );
}

#[test]
fn a_wrong_answer_earns_nothing_but_names_its_next_day() {
    let closing = closing(&[], &[], &[("2026-11-19", &["units of a rate"])]);
    assert_eq!(
        closing.lines(),
        ["Can count from Thu 19 Nov: units of a rate."]
    );
}

#[test]
fn an_idea_settled_today_leads_and_the_other_passes_are_counted() {
    let both = closing(
        &["slope and Km"],
        &["rate equation"],
        &[("2026-11-17", &["slope and Km"])],
    );
    assert_eq!(
        both.lines(),
        [
            "Settled today: rate equation, and a pass on 1 more.",
            "Can count from tomorrow: slope and Km.",
        ]
    );
    assert_eq!(
        closing(&[], &["rate equation"], &[]).lines(),
        ["Settled today: rate equation."]
    );
}

#[test]
fn every_line_fits_whatever_the_names_and_their_number() {
    let names = [
        "pooled variance",
        "degrees of freedom of a t statistic",
        LONG,
        "margin of error",
        "sign of b in the quadratic formula",
        "reading a confidence interval",
    ];
    for count in 1..=names.len() {
        for start in 0..names.len() {
            let chosen: Vec<&str> = (0..count)
                .map(|at| names[(start + at) % names.len()])
                .collect();
            let mut closing = closing(&chosen[1..], &chosen[..1], &[("2026-11-17", &chosen[1..])]);
            closing.first_tried = FirstTried {
                problems: named(&chosen),
                left: 140,
                up_next: Some(chosen[0].to_owned()),
            };
            for line in closing.lines() {
                assert!(
                    line.chars().count() <= LINE_CHARS,
                    "{} chars: {line}",
                    line.chars().count()
                );
            }
        }
    }
}

#[test]
fn names_that_fit_are_named_and_the_rest_counted() {
    let short = |names: &[&str]| -> Vec<String> { names.iter().map(|n| (*n).to_owned()).collect() };
    assert_eq!(
        fit(
            "Earned today: a pass on ",
            &short(&["pooled variance", "margin of error"]),
            "."
        ),
        "Earned today: a pass on pooled variance and margin of error."
    );
    assert_eq!(
        fit(
            "Earned today: a pass on ",
            &short(&[
                "pooled variance",
                "margin of error",
                "reading a confidence interval"
            ]),
            "."
        ),
        "Earned today: a pass on pooled variance and 2 more."
    );
    assert_eq!(
        fit(
            "Earned today: a pass on ",
            &short(&[LONG, "margin of error"]),
            "."
        ),
        "Earned today: a pass on when to use the t… and 1 more."
    );
    assert_eq!(
        fit("Can count from Thu 19 Nov: ", &short(&[LONG]), "."),
        "Can count from Thu 19 Nov: when to use the t distribution…"
    );
    assert_eq!(clip_at_word("supercalifragilistic", 5), "super");
    assert_eq!(clip_at_word("normal, for a small", 8), "normal");
}

fn fixture() -> (std::path::PathBuf, Workspace) {
    let root = std::env::temp_dir().join(format!(
        "closing-test-{}",
        crate::workspace::os_random_hex(16).unwrap()
    ));
    std::fs::create_dir_all(root.join(crate::workspace::CONTROL_DIR)).unwrap();
    std::fs::write(
        root.join(crate::workspace::CONTROL_DIR).join("config.toml"),
        "schema_version = 1\nworkspace_id = \"closing-test\"\n",
    )
    .unwrap();
    let workspace = Workspace::discover(&root).unwrap().unwrap();
    (root, workspace)
}

fn ended_sitting(workspace: &Workspace) -> Sittings {
    let mut sittings = Sittings::open(workspace).unwrap();
    sittings.note_learner_message(workspace, now_ms()).unwrap();
    sittings.end(Some("a"), now_ms()).unwrap().unwrap();
    sittings
}

#[test]
fn an_end_whose_lines_could_not_be_worked_out_is_not_claimed() {
    let (root, workspace) = fixture();
    let sittings = ended_sitting(&workspace);
    assert_eq!(stop_hook_lines_with(&workspace, "a", |_| None), None);
    assert_eq!(sittings.now_state().unwrap().unwrap().shown_ms, None);
    let lines = || Some(vec!["one".to_owned(), "two".to_owned()]);
    assert_eq!(stop_hook_lines_with(&workspace, "b", |_| lines()), None);
    assert_eq!(
        stop_hook_lines_with(&workspace, "a", |_| lines()).as_deref(),
        Some("one\ntwo")
    );
    assert_eq!(stop_hook_lines_with(&workspace, "a", |_| lines()), None);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn the_learners_next_message_sets_an_unclaimed_end_aside() {
    let (root, workspace) = fixture();
    let mut sittings = ended_sitting(&workspace);
    sittings.reopen().unwrap();
    assert_eq!(sittings.now_state().unwrap().unwrap().ended_ms, None);
    let lines = || Some(vec!["one".to_owned()]);
    assert_eq!(stop_hook_lines_with(&workspace, "a", |_| lines()), None);
    sittings.end(Some("a"), now_ms() + 1).unwrap();
    assert_eq!(
        stop_hook_lines_with(&workspace, "a", |_| lines()).as_deref(),
        Some("one")
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_store_from_before_the_end_table_is_read_without_changing_it() {
    let (root, workspace) = fixture();
    drop(Sittings::open(&workspace).unwrap());
    let path = workspace.control().join(crate::sittings::STORE_FILE);
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute_batch("DROP TABLE sitting_ends;").unwrap();
    drop(conn);
    let mut sittings = Sittings::open(&workspace).unwrap();
    sittings.note_learner_message(&workspace, now_ms()).unwrap();
    drop(sittings);
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute_batch("DROP TABLE sitting_ends;").unwrap();
    drop(conn);
    let state = crate::sittings::now_state_read_only(&workspace)
        .unwrap()
        .unwrap();
    assert_eq!(state.ended_ms, None);
    let conn = rusqlite::Connection::open(&path).unwrap();
    let has_table: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='sitting_ends')",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(!has_table, "a read made the table");
    std::fs::remove_dir_all(root).unwrap();
}
