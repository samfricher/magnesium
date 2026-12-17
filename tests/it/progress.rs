use crate::support::lessons::{self, answered_before, stop, study, turn};
use crate::support::{TestEnvironment, clock, old_store, v2};
use serde_json::{Value, json};
use std::fs;

fn progress(e: &TestEnvironment) -> Value {
    let output = e.command().args(["progress", "--json"]).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

fn idea<'a>(ideas: &'a Value, item: &str) -> &'a Value {
    ideas
        .as_array()
        .unwrap()
        .iter()
        .find(|idea| idea["item"] == item)
        .unwrap_or_else(|| panic!("no idea {item} in {ideas}"))
}

fn scoped_folder() -> TestEnvironment {
    scoped(TestEnvironment::from_fixture("basic").unwrap())
}

fn scoped(e: TestEnvironment) -> TestEnvironment {
    v2::init(&e);
    let written = v2::tool(
        &e,
        "claude",
        "map",
        "course_map",
        json!({"action": "write", "target": "quiz",
               "facts": {"label": "Quiz 2", "at": "2999-01-02 09:00"},
               "items": [
                   {"kind": "idea", "title": "roots of a factored quadratic", "ref": "d1"},
                   {"kind": "idea", "title": "sign of b", "ref": "d2"},
                   {"kind": "idea", "title": "units of a rate", "ref": "d3"},
                   {"kind": "idea", "title": "reading a slope", "ref": "d4"}],
               "scope": [{"ref": "outline.d1", "state": "in"}, {"ref": "outline.d2", "state": "in"},
                         {"ref": "outline.d3", "state": "in"}]}),
    );
    assert!(written.get("error").is_none(), "{written}");
    e
}

#[test]
fn progress_lists_each_idea_of_a_plan_with_its_pass_days_and_what_was_never_answered() {
    let e = scoped_folder();
    study(
        &e,
        1,
        &[
            ("outline.d1", "right"),
            ("outline.d2", "wrong"),
            ("outline.d4", "right"),
        ],
    );
    stop(&e, "p4", "Right.");

    let value = progress(&e);
    assert_eq!(value["from"], "record", "{value}");
    let quiz = &value["targets"][0];
    assert_eq!(
        (
            quiz["target"].clone(),
            quiz["title"].clone(),
            quiz["test_day"].clone()
        ),
        (json!("quiz"), json!("Quiz 2"), json!("2999-01-02")),
        "{quiz}"
    );
    assert_eq!(
        quiz["progress"],
        json!({"ideas": 3, "settled": 0, "on_the_way": 2, "not_answered": 1, "due_now": 0}),
        "{quiz}"
    );
    let passed = idea(&quiz["ideas"], "outline.d1");
    assert_eq!(passed["title"], "roots of a factored quadratic");
    assert_eq!(passed["passes"], 1, "{passed}");
    assert_eq!(passed["pass_days"][0]["day"], value["today"], "{passed}");
    assert_eq!(passed["settled"], false, "{passed}");
    assert!(passed["needed"].as_u64().unwrap() >= 2, "{passed}");
    assert!(
        passed["status"]
            .as_str()
            .unwrap()
            .starts_with("passes on 1 of "),
        "{passed}"
    );
    let missed = idea(&quiz["ideas"], "outline.d2");
    assert_eq!(
        (missed["passes"].clone(), missed["last"]["mark"].clone()),
        (json!(0), json!("wrong"))
    );
    assert_eq!(
        quiz["not_answered"],
        json!([{"item": "outline.d3", "title": "units of a rate"}]),
        "{quiz}"
    );
    assert_eq!(
        idea(&value["other"]["ideas"], "outline.d4")["passes"],
        1,
        "an idea outside every plan's scope is listed apart: {value}"
    );
    assert_eq!(value["other"]["progress"]["on_the_way"], 1, "{value}");
    assert_eq!(value["days"], json!([value["today"]]), "{value}");
    assert_eq!(
        value["today_counts"],
        json!({"answered": 3, "started": 3, "passes": 2, "due_tomorrow": 1}),
        "an idea answered right and sure is next due in two days, one missed tomorrow: {value}"
    );
    assert_eq!(
        value["due"],
        json!({"checks": 0, "checks_alone": 0}),
        "{value}"
    );
    assert_eq!(value["first_check"], Value::Null);
    for gone in ["plans", "posed_check"] {
        assert!(value.get(gone).is_none(), "{gone}");
    }
    assert!(!value.to_string().contains("\"level\""), "{value}");

    let text = String::from_utf8(e.command().arg("progress").output().unwrap().stdout).unwrap();
    assert!(
        text.starts_with(
            "Quiz 2, test day 2999-01-02: 0 of 3 settled, 2 on the way, 1 not answered yet\n"
        ),
        "{text}"
    );
    assert!(
        text.contains("  roots of a factored quadratic · passes on 1 of "),
        "{text}"
    );
    assert!(
        text.contains("In no plan: 0 settled, 1 on the way\n"),
        "{text}"
    );
    assert!(
        text.contains("Days with a marked answer: 1 in all."),
        "{text}"
    );
}

#[cfg(unix)]
#[test]
fn an_answer_an_hour_past_midnight_is_counted_under_the_study_day_it_belongs_to() {
    let (zone, calendar_day) = clock::zone_an_hour_past_midnight();
    let e = scoped(
        TestEnvironment::from_fixture("basic")
            .unwrap()
            .in_zone(&zone),
    );
    study(&e, 1, &[("outline.d1", "right")]);

    let value = progress(&e);
    assert_eq!(
        value["today"],
        calendar_day.pred_opt().unwrap().to_string(),
        "before 04:00 the study day is still the day before: {value}"
    );
    assert_eq!(value["days"], json!([value["today"]]), "{value}");
    assert_eq!(value["today_counts"]["answered"], 1, "{value}");
    assert_eq!(value["today_counts"]["started"], 1, "{value}");

    let output = e.command().args(["lesson", "--json"]).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let lesson: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        (&lesson["lesson"]["last_day"], &lesson["lesson"]["days_ago"]),
        (&value["today"], &json!(0)),
        "a lesson of a minute ago is today's: {lesson}"
    );
}

#[test]
fn a_check_due_today_is_counted_named_first_and_its_pass_says_what_it_answers() {
    let e = scoped_folder();
    lessons::prompt(&e, "p0", "/magnesium:learn hello");
    turn(&e, json!({"message": "talk"}));
    stop(&e, "p0", "What would you like to study?");
    answered_before(&e, "outline.d2", 3, "wrong", "missed");
    answered_before(&e, "outline.d1", 2, "right", "pass");

    let due = progress(&e);
    assert!(due["due"]["checks"].as_u64().unwrap() >= 1, "{due}");
    assert_eq!(due["first_check"]["item"], "outline.d2", "{due}");
    assert_eq!(due["first_check"]["title"], "sign of b", "{due}");
    assert_eq!(due["days"].as_array().unwrap().len(), 2, "{due}");
    assert_eq!(due["today_counts"]["answered"], 0, "{due}");
    assert!(
        due["targets"][0]["progress"]["due_now"].as_u64().unwrap() >= 1,
        "{due}"
    );
    let text = String::from_utf8(e.command().arg("progress").output().unwrap().stdout).unwrap();
    assert!(text.contains("The first: sign of b\n"), "{text}");

    let answered = study(&e, 1, &[("outline.d2", "right")]);
    assert!(
        answered["recorded"][0].as_str().unwrap().contains("a pass"),
        "{answered}"
    );
    let after = progress(&e);
    assert_eq!(after["today_counts"]["passes"], 1, "{after}");
    let receipt = after["pass_receipts"]
        .as_object()
        .unwrap()
        .values()
        .find(|receipt| receipt["item"] == "outline.d2")
        .unwrap_or_else(|| panic!("no receipt for the pass in {after}"));
    let said = receipt["text"].as_str().unwrap();
    assert!(said.starts_with("Not right on "), "{said}");
    assert!(
        said.ends_with("It held through the 3 days since you last answered it."),
        "{said}"
    );
    assert_ne!(after["first_check"]["item"], "outline.d2", "{after}");
}

#[test]
fn an_answer_kept_the_older_way_is_counted_as_an_earlier_answer_and_earns_nothing() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    old_store::answer(
        &e,
        "a-1",
        "units of a rate",
        "What are the units of Vmax?",
        "right",
        true,
    );
    let value = progress(&e);
    assert_eq!(value["earlier"], json!({"answers": 1}), "{value}");
    assert_eq!(value["targets"], json!([]), "{value}");
    assert_eq!(value["other"]["ideas"], json!([]), "{value}");
    assert_eq!(value["days"], json!([]), "{value}");
    assert_eq!(value["pass_receipts"], json!({}), "{value}");
    assert_eq!(
        value["due"],
        json!({"checks": 0, "checks_alone": 0}),
        "{value}"
    );
    let text = String::from_utf8(e.command().arg("progress").output().unwrap().stdout).unwrap();
    assert_eq!(
        text,
        "No answers recorded yet.\nAnswers kept from before this record: 1. `magnesium attempts` lists them; none of them counts as a pass.\n"
    );
    let _ = lessons::THREAD;
}

#[test]
fn progress_of_a_folder_an_earlier_version_set_up_asks_for_an_upgrade_and_changes_nothing() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    let pointer = e
        .workspace
        .join(crate::support::CONTROL_DIR)
        .join("instructions/active.json");
    fs::write(
        &pointer,
        format!(
            "{{\"bundle_version\":2,\"bundle_hash\":\"{}\"}}",
            "a".repeat(64)
        ),
    )
    .unwrap();
    let record = e.workspace.join(".magnesium/record.sqlite");
    let before = fs::read(&record).unwrap();

    let value = progress(&e);
    assert_eq!(value["active"], true, "{value}");
    assert_eq!(value["upgrade_needed"], true, "{value}");
    assert!(value.get("targets").is_none(), "{value}");
    assert!(value.get("days").is_none(), "{value}");
    assert_eq!(
        fs::read(&record).unwrap(),
        before,
        "the record is as it was"
    );
}

#[test]
fn progress_outside_a_study_folder_says_so() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    let value = progress(&e);
    assert_eq!(value["active"], false, "{value}");
    let output = e.command().arg("progress").output().unwrap();
    assert!(!output.status.success(), "{output:?}");
}
