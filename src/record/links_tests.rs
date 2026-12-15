use std::collections::{BTreeMap, BTreeSet};

use proptest::prelude::*;
use rusqlite::Connection;
use serde_json::json;

use super::schedule::{Credit, Schedule, compute_in};
use super::store;
use super::tests::{DAY, MINUTE, miss, noon, pass_on, say, set, target, wrong_and};
use super::turn::TurnRequest;
use crate::course_map::RecordView;

fn view(uses: &[(&str, &str)], confusable: &[(&str, &str)]) -> RecordView {
    let mut view = RecordView::default();
    for (item, used) in uses {
        view.uses
            .entry((*item).to_owned())
            .or_default()
            .push((*used).to_owned());
        view.used_by
            .entry((*used).to_owned())
            .or_default()
            .push((*item).to_owned());
    }
    for (a, b) in confusable {
        for (one, other) in [(a, b), (b, a)] {
            view.confusable
                .entry((*one).to_owned())
                .or_default()
                .push((*other).to_owned());
        }
    }
    view
}

fn on(conn: &Connection, view: &RecordView, at: i64) -> Schedule {
    compute_in(conn, Some(view), None, at, at)
}

#[test]
fn a_pass_on_an_item_that_uses_another_puts_the_others_next_check_later_and_adds_no_pass_to_it() {
    let mut conn = store::in_memory().unwrap();
    let mut n = 0;
    pass_on(&mut conn, &mut n, "b", noon(), "as_source");
    pass_on(&mut conn, &mut n, "b", noon() + DAY, "as_source");
    pass_on(&mut conn, &mut n, "a", noon() + 5 * DAY, "as_source");
    let now = noon() + 5 * DAY + 10 * MINUTE;
    let apart = on(&conn, &view(&[], &[]), now);
    let linked = on(&conn, &view(&[("a", "b")], &[]), now);
    assert_eq!(apart.items["b"].credit, None);
    assert_eq!(
        linked.items["b"].credit,
        Some(Credit {
            by: "a".into(),
            links: 1,
            days: 2
        })
    );
    assert_eq!(
        linked.items["b"].due,
        apart.items["b"]
            .due
            .map(|day| day + chrono::Duration::days(2))
    );
    assert_eq!(linked.items["b"].passes, apart.items["b"].passes);
    assert_eq!(linked.items["b"].passes.len(), 2);
    assert!(!linked.items["b"].settled);
    assert_eq!(linked.items["b"].rank(), apart.items["b"].rank());
    assert_eq!(linked.items["a"].credit, None);
}

#[test]
fn credit_halves_with_each_link_and_stops_after_two() {
    let mut conn = store::in_memory().unwrap();
    let mut n = 0;
    pass_on(&mut conn, &mut n, "d", noon(), "as_source");
    pass_on(&mut conn, &mut n, "d", noon() + DAY, "as_source");
    pass_on(&mut conn, &mut n, "a", noon() + 9 * DAY, "as_source");
    let now = noon() + 9 * DAY + 10 * MINUTE;
    let two = on(&conn, &view(&[("a", "c"), ("c", "d")], &[]), now);
    assert_eq!(
        two.items["d"].credit,
        Some(Credit {
            by: "a".into(),
            links: 2,
            days: 2
        })
    );
    let three = on(
        &conn,
        &view(&[("a", "b"), ("b", "c"), ("c", "d")], &[]),
        now,
    );
    assert_eq!(three.items["d"].credit, None);
}

#[test]
fn an_item_never_passed_gets_no_credit_from_what_uses_it() {
    let mut conn = store::in_memory().unwrap();
    let mut n = 0;
    miss(&mut conn, &mut n, "b", noon());
    pass_on(&mut conn, &mut n, "a", noon() + 5 * DAY, "as_source");
    let now = noon() + 5 * DAY + 10 * MINUTE;
    let linked = on(&conn, &view(&[("a", "b")], &[]), now);
    assert_eq!(linked.items["b"].credit, None);
    assert!(linked.items["b"].due_on(linked.today));
}

#[test]
fn a_miss_flags_what_rests_on_it_until_it_is_passed_again() {
    let mut conn = store::in_memory().unwrap();
    let mut n = 0;
    let links = view(&[("a", "b"), ("c", "a")], &[]);
    pass_on(&mut conn, &mut n, "a", noon(), "as_source");
    pass_on(&mut conn, &mut n, "c", noon(), "as_source");
    miss(&mut conn, &mut n, "b", noon() + DAY);
    let after = on(&conn, &links, noon() + DAY + 10 * MINUTE);
    assert_eq!(
        after.items["a"].foundation_risk,
        vec![super::schedule::Unsure {
            item: "b".to_owned(),
            missed: true
        }]
    );
    assert!(after.items["c"].foundation_risk.is_empty());
    n += 1;
    let request = set("a", "d9");
    let posed = say(&mut conn, n, request.clone(), noon() + DAY + 20 * MINUTE);
    let request: TurnRequest = serde_json::from_value(request).unwrap();
    let result = super::facts::result(
        &conn,
        Some(&links),
        &posed,
        &request,
        noon() + DAY + 20 * MINUTE,
    );
    assert_eq!(
        result["foundation_risk"],
        json!([
            "a rests on b, missed with no pass since: check that first, or open this with a worked example"
        ])
    );
    pass_on(&mut conn, &mut n, "b", noon() + 2 * DAY, "as_source");
    let passed = on(&conn, &links, noon() + 2 * DAY + 10 * MINUTE);
    assert!(passed.items["a"].foundation_risk.is_empty());
}

#[test]
fn a_miss_names_at_once_what_rests_on_the_item_missed() {
    let mut conn = store::in_memory().unwrap();
    let links = view(&[("a", "b")], &[]);
    say(&mut conn, 1, set("b", "d1"), noon());
    let request = wrong_and("b", "unsure");
    let missed = say(&mut conn, 2, request.clone(), noon() + MINUTE);
    let request: TurnRequest = serde_json::from_value(request).unwrap();
    let result = super::facts::result(&conn, Some(&links), &missed, &request, noon() + MINUTE);
    assert_eq!(
        result["foundation_risk"],
        json!([
            "a rests on b, missed with no pass since: check that first, or open this with a worked example"
        ])
    );
    assert!(result.get("hypercorrection").is_none());
}

#[test]
fn sure_and_wrong_is_flagged_for_refuting_and_nothing_else_is() {
    let cases = [
        ("wrong", Some("sure"), None, true),
        ("partly", Some("sure"), None, true),
        ("blank", Some("sure"), None, true),
        ("wrong", Some("sure"), Some("gap"), true),
        ("wrong", Some("sure"), Some("slip"), false),
        ("right", Some("sure"), None, false),
        ("wrong", Some("unsure"), None, false),
        ("wrong", Some("guess"), None, false),
        ("wrong", None, None, false),
    ];
    for (mark, sure, error, flagged) in cases {
        let mut conn = store::in_memory().unwrap();
        let mut n = 0;
        pass_on(&mut conn, &mut n, "a", noon() - 2 * DAY, "as_source");
        say(&mut conn, 3, set("a", "d1"), noon());
        let mut item = json!({"item": "a", "mark": mark});
        if let Some(error) = error {
            item["error"] = json!(error);
        }
        let mut answer = json!({"items": [item], "help": "none", "source": "closed"});
        if let Some(sure) = sure {
            answer["confidence"] = json!(sure);
        }
        let request = json!({"message": "answer", "answers": [answer]});
        let answered = say(&mut conn, 4, request.clone(), noon() + MINUTE);
        let request: TurnRequest = serde_json::from_value(request).unwrap();
        let result = super::facts::result(&conn, None, &answered, &request, noon() + MINUTE);
        assert_eq!(
            result.get("hypercorrection"),
            flagged.then(|| json!(["a"])).as_ref(),
            "{mark} {sure:?} {error:?}"
        );
        assert!(
            result.get("hypercorrection_note").is_none(),
            "{mark} {sure:?} {error:?}"
        );
        let notice =
            super::schedule::due_fact(&conn, None, None, noon(), noon() + 2 * MINUTE, false)
                .unwrap_or_default();
        assert_eq!(
            notice.contains("Sure and wrong, no pass since: a."),
            flagged,
            "{mark} {sure:?} {error:?}: {notice}"
        );
    }
}

#[test]
fn two_items_easily_confused_are_asked_back_to_back_and_the_tutor_is_told_to_have_them_told_apart()
{
    let mut conn = store::in_memory().unwrap();
    let mut n = 0;
    for item in ["p", "q", "r", "s"] {
        miss(&mut conn, &mut n, item, noon());
    }
    let now = noon() + DAY;
    let pairs = view(&[], &[("p", "s")]);
    let schedule = on(&conn, &pairs, now);
    let sitting = schedule.sitting(None, None, None, true);
    assert_eq!(sitting.checks, ["p", "s", "q", "r"]);
    assert_eq!(sitting.pairs, [("p".to_owned(), "s".to_owned())]);
    let lines =
        super::schedule::sitting_lines(&conn, Some(&pairs), None, now, now, true).join("\n");
    assert!(
        lines.contains("Easily confused: after the second of a pair, have the learner say in a sentence what tells the two apart: p and s."),
        "{lines}"
    );
    let plain = on(&conn, &view(&[], &[]), now).sitting(None, None, None, true);
    assert_eq!(plain.checks, ["p", "q", "r", "s"]);
    assert!(plain.pairs.is_empty());
}

#[test]
fn a_confusable_partner_that_would_have_waited_for_room_comes_in_beside_its_pair() {
    let mut conn = store::in_memory().unwrap();
    let mut n = 0;
    for item in ["p", "q", "r", "s", "t", "u", "v", "w"] {
        miss(&mut conn, &mut n, item, noon());
    }
    let now = noon() + DAY;
    let goal = target(20, Some(60), vec![]);
    let pairs = RecordView {
        targets: vec![target(20, Some(60), vec![])],
        ..view(&[], &[("p", "w")])
    };
    let schedule = compute_in(&conn, Some(&pairs), Some(&goal), now, now);
    let sitting = schedule.sitting(Some(&goal), None, None, false);
    assert!(sitting.checks.len() < 8, "{:?}", sitting.checks);
    assert_eq!(sitting.checks[..2], ["p".to_owned(), "w".to_owned()]);
    assert!(!sitting.later.contains(&"w".to_owned()));
}

const ITEMS: [&str; 6] = ["i0", "i1", "i2", "i3", "i4", "i5"];

#[derive(Clone, Debug)]
struct Story {
    uses: Vec<(usize, usize)>,
    pairs: Vec<(usize, usize)>,
    days: Vec<Vec<(usize, bool)>>,
}

fn story() -> impl Strategy<Value = Story> {
    let link =
        (0..ITEMS.len(), 0..ITEMS.len()).prop_filter("an item does not use itself", |(a, b)| a < b);
    let day = proptest::collection::btree_map(0..ITEMS.len(), any::<bool>(), 0..4)
        .prop_map(|answers| answers.into_iter().collect::<Vec<_>>());
    (
        proptest::collection::vec(link.clone(), 0..7),
        proptest::sample::subsequence(vec![(0, 1), (2, 3), (4, 5)], 0..=3),
        proptest::collection::vec(day, 1..12),
    )
        .prop_map(|(uses, pairs, days)| Story { uses, pairs, days })
}

fn told(conn: &mut Connection, story: &Story) -> (i64, BTreeMap<usize, bool>) {
    let mut n = 0;
    let mut missed_last = BTreeMap::new();
    for (day, answers) in story.days.iter().enumerate() {
        for (at, (item, right)) in answers.iter().enumerate() {
            let when = noon() + day as i64 * DAY + at as i64 * 10 * MINUTE;
            if *right {
                pass_on(conn, &mut n, ITEMS[*item], when, "as_source");
            } else {
                miss(conn, &mut n, ITEMS[*item], when);
            }
            missed_last.insert(*item, !*right);
        }
    }
    (noon() + story.days.len() as i64 * DAY, missed_last)
}

fn graph(story: &Story, links: bool, pairs: bool) -> RecordView {
    let uses: Vec<(&str, &str)> = story
        .uses
        .iter()
        .filter(|_| links)
        .map(|(a, b)| (ITEMS[*a], ITEMS[*b]))
        .collect();
    let confusable: Vec<(&str, &str)> = story
        .pairs
        .iter()
        .filter(|_| pairs)
        .map(|(a, b)| (ITEMS[*a], ITEMS[*b]))
        .collect();
    view(&uses, &confusable)
}

proptest! {
    #![proptest_config(ProptestConfig {
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    #[test]
    fn a_pass_on_what_uses_an_item_never_counts_as_a_pass_on_it_and_never_brings_its_check_forward(story in story()) {
        let mut conn = store::in_memory().unwrap();
        let (now, _) = told(&mut conn, &story);
        let apart = on(&conn, &graph(&story, false, false), now);
        let linked = on(&conn, &graph(&story, true, false), now);
        prop_assert_eq!(apart.items.len(), linked.items.len());
        for (item, alone) in &apart.items {
            let with = &linked.items[item];
            prop_assert_eq!(&with.passes, &alone.passes);
            prop_assert_eq!(with.settled, alone.settled);
            prop_assert_eq!(with.needed, alone.needed);
            prop_assert_eq!(with.new_setting_needed, alone.new_setting_needed);
            prop_assert_eq!(with.rank(), alone.rank());
            prop_assert!(with.due >= alone.due, "{item}: {:?} before {:?}", with.due, alone.due);
            match &with.credit {
                Some(credit) => {
                    prop_assert!(credit.days > 0 && credit.links >= 1 && credit.links <= 2);
                    prop_assert!(!alone.passes.is_empty());
                    prop_assert!(!linked.items[&credit.by].passes.is_empty());
                }
                None => prop_assert_eq!(with.due, alone.due),
            }
        }
    }

    #[test]
    fn a_miss_with_no_pass_since_flags_exactly_the_items_that_use_it(story in story()) {
        let mut conn = store::in_memory().unwrap();
        let (now, missed_last) = told(&mut conn, &story);
        let linked = on(&conn, &graph(&story, true, false), now);
        for (item, plan) in &linked.items {
            let at = ITEMS.iter().position(|id| id == item).unwrap();
            let expected: BTreeSet<String> = story
                .uses
                .iter()
                .filter(|(a, b)| *a == at && missed_last.get(b) == Some(&true))
                .map(|(_, b)| ITEMS[*b].to_owned())
                .collect();
            let found: BTreeSet<String> = plan
                .foundation_risk
                .iter()
                .map(|one| one.item.clone())
                .collect();
            prop_assert_eq!(found, expected, "{}", item);
        }
    }

    #[test]
    fn two_confusable_items_both_checked_in_a_sitting_are_asked_back_to_back(story in story()) {
        let mut conn = store::in_memory().unwrap();
        let (now, _) = told(&mut conn, &story);
        let paired = on(&conn, &graph(&story, true, true), now);
        let plain = on(&conn, &graph(&story, true, false), now);
        let sitting = paired.sitting(None, None, None, true);
        let before = plain.sitting(None, None, None, true);
        prop_assert_eq!(sitting.checks.len(), before.checks.len());
        for item in &sitting.checks {
            prop_assert!(paired.items[item].due_on(paired.today));
        }
        for (a, b) in &story.pairs {
            let first = sitting.checks.iter().position(|item| item == ITEMS[*a]);
            let second = sitting.checks.iter().position(|item| item == ITEMS[*b]);
            if let (Some(first), Some(second)) = (first, second) {
                prop_assert_eq!(first.abs_diff(second), 1, "{:?}", sitting.checks);
            }
        }
    }
}

#[test]
fn test_marks_with_a_part_lost_bring_the_three_debrief_steps_until_a_rule_is_saved() {
    let mut conn = store::in_memory().unwrap();
    let marked = |items: serde_json::Value| json!({"message": "talk", "answers": [{"items": items, "help": "none", "kind": "test", "test": "Midterm 2", "sat_on": "2026-12-01"}]});
    let clean = marked(json!([{"item": "a", "mark": "right"}]));
    let first = say(&mut conn, 1, clean.clone(), noon());
    let request: TurnRequest = serde_json::from_value(clean).unwrap();
    let result = super::facts::result(&conn, None, &first, &request, noon());
    assert!(result.get("exam_wrapper").is_none());
    let lost = marked(json!([
        {"item": "b", "mark": "wrong", "note": "dropped the sign"},
        {"item": "c", "mark": "partly", "note": "stopped at the bound"}
    ]));
    let second = say(&mut conn, 2, lost.clone(), noon() + MINUTE);
    let request: TurnRequest = serde_json::from_value(lost).unwrap();
    let result = super::facts::result(&conn, None, &second, &request, noon() + MINUTE);
    assert_eq!(
        result["exam_wrapper"]["lost"],
        "2 parts not right on this test so far: 2 recorded as gaps, 0 as slips."
    );
    assert_eq!(result["exam_wrapper"]["steps"].as_array().unwrap().len(), 3);
    assert!(
        result["exam_wrapper"]["steps"][2]
            .as_str()
            .unwrap()
            .contains("facts.study_rule")
    );
    let ruled = |at: i64| RecordView {
        targets: vec![crate::course_map::RecordTarget {
            rule_at: Some(at),
            ..target(-1, None, vec![])
        }],
        ..RecordView::default()
    };
    let before = super::facts::result(
        &conn,
        Some(&ruled(noon() - DAY)),
        &second,
        &request,
        noon() + MINUTE,
    );
    assert!(before.get("exam_wrapper").is_some());
    let after = super::facts::result(
        &conn,
        Some(&ruled(noon() + 2 * MINUTE)),
        &second,
        &request,
        noon() + MINUTE,
    );
    assert!(after.get("exam_wrapper").is_none());
    let practice = json!({"message": "answer", "answers": [{"items": [{"item": "b", "mark": "wrong"}], "help": "none", "source": "closed", "posed": "as_source"}]});
    let third = say(&mut conn, 3, practice.clone(), noon() + DAY);
    let request: TurnRequest = serde_json::from_value(practice).unwrap();
    let result = super::facts::result(&conn, None, &third, &request, noon() + DAY);
    assert!(result.get("exam_wrapper").is_none());
}
