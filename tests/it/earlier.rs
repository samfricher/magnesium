use crate::support::{TestEnvironment, v2};
use rusqlite::Connection;
use serde_json::{Value, json};

const THREAD: &str = "map";

fn map(e: &TestEnvironment, request: Value) -> Value {
    v2::tool(e, "claude", THREAD, "course_map", request)
}

fn answered_before(
    e: &TestEnvironment,
    id: &str,
    label: &str,
    question: &str,
    first_try: &str,
    cold: bool,
) {
    let input = json!({"session_id": "old", "cwd": e.workspace, "hook_event_name": "UserPromptSubmit", "prompt_id": id, "prompt": "my answer"});
    let notice = v2::context(&crate::support::run_hook_with_host_flag(
        e,
        &e.workspace,
        "user-prompt-submit",
        input,
        "claude",
    ));
    let event = notice
        .split_once("current event ")
        .unwrap()
        .1
        .split(['.', ' '])
        .next()
        .unwrap()
        .to_owned();
    let stepped = v2::tool(
        e,
        "claude",
        "old",
        "learning_step",
        json!({"schema": "learner-model/v2", "action": "update", "request_id": id,
               "observations": [{"client_ref": "work", "kind": "learner_work", "description": "Answered.",
                                 "events": [{"event_id": event, "role": "learner_response"}],
                                 "attempt": {"label": label, "question": question, "first_try": first_try, "help": "none", "cold": cold}}]}),
    );
    assert_eq!(stepped["update_status"], "committed", "{stepped}");
}

fn said(e: &TestEnvironment, id: &str, text: &str) {
    let input = json!({"session_id": "new", "cwd": e.workspace, "hook_event_name": "UserPromptSubmit", "prompt": text, "prompt_id": id});
    let output = crate::support::run_hook_off(e, "user-prompt-submit", input);
    assert!(output.status.success(), "{output:?}");
}

fn replied(e: &TestEnvironment, id: &str, text: &str) {
    let input = json!({"session_id": "new", "cwd": e.workspace, "hook_event_name": "Stop", "prompt_id": id, "stop_hook_active": false, "last_assistant_message": text});
    let output = crate::support::run_hook_off(e, "stop", input);
    assert!(output.status.success(), "{output:?}");
}

fn full_view(e: &TestEnvironment) -> Value {
    let output = e
        .command()
        .args(["map", "--target", "m", "--json"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

fn attempts(e: &TestEnvironment) -> Vec<Value> {
    let output = e.command().args(["attempts", "--json"]).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    value["attempts"].as_array().unwrap().clone()
}

fn item<'a>(view: &'a Value, id: &str) -> &'a Value {
    view["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["id"] == id)
        .unwrap_or_else(|| panic!("{id} is not in {view}"))
}

fn folder_with_earlier_answers_and_a_map() -> TestEnvironment {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    v2::start(&e, "claude", "old");
    answered_before(
        &e,
        "o1",
        "sem",
        "A sample of 49 has s = 14. Find the standard error of the mean.",
        "right",
        true,
    );
    answered_before(
        &e,
        "o2",
        "sem",
        "Why does the standard error shrink when the sample grows?",
        "wrong",
        false,
    );
    answered_before(
        &e,
        "o3",
        "pval",
        "A test gives p = 0.03 at alpha = 0.05. What do you conclude?",
        "wrong",
        true,
    );
    answered_before(
        &e,
        "o4",
        "bayes",
        "Two coins, one fair: the chance the fair one was picked given a head.",
        "right",
        true,
    );
    map(
        &e,
        json!({"action": "write", "target": "m", "facts": {"label": "Midterm", "at": "2999-01-02 09:00"},
               "items": [{"kind": "idea", "title": "Standard error of a mean", "ref": "se"},
                         {"kind": "idea", "title": "P-values", "ref": "pvalue"},
                         {"kind": "idea", "title": "Confidence interval for a mean", "ref": "interval"}],
               "scope": [{"ref": "outline.se", "state": "in"}, {"ref": "outline.pvalue", "state": "in"}, {"ref": "outline.interval", "state": "in"}]}),
    );
    e
}

fn answer_ids(e: &TestEnvironment) -> Vec<String> {
    attempts(e)
        .iter()
        .filter(|r| r["from"] == "earlier")
        .map(|r| r["attempt_id"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn a_folder_studied_before_the_record_has_its_earlier_answers_placed_on_the_map_and_none_is_a_pass()
{
    let e = folder_with_earlier_answers_and_a_map();
    let ids = answer_ids(&e);
    assert_eq!(ids.len(), 4);

    let before = full_view(&e);
    assert_eq!(before["earlier"]["total"], 4, "{before}");
    assert_eq!(
        before["earlier"]["placed"], 0,
        "the older tutor named skills in its own words, so none matches an item by name"
    );

    let read = map(&e, json!({"action": "read", "target": "m"}));
    assert_eq!(
        read["earlier_answers"]["to_place"], 4,
        "a folder with earlier answers and a map: read must say how many are still to place, or no run can place them: {read}"
    );

    let listed = map(&e, json!({"action": "earlier"}));
    let answers = listed["answers"].as_array().unwrap();
    assert_eq!(answers.len(), 4, "{listed}");
    let first = answers.iter().find(|a| a["answer"] == ids[0]).unwrap();
    assert_eq!(first["label"], "sem", "{listed}");
    assert!(
        first["question"]
            .as_str()
            .unwrap()
            .starts_with("A sample of 49"),
        "{listed}"
    );
    let outline = map(&e, json!({"action": "earlier", "items_page": 1}));
    let lines = outline.to_string();
    for wanted in [
        "outline.se: Standard error of a mean",
        "outline.pvalue: P-values",
        "outline.interval: Confidence interval for a mean",
    ] {
        assert!(lines.contains(wanted), "{wanted}: {outline}");
    }

    let placed = map(
        &e,
        json!({"action": "place", "placements": [
            {"answer": ids[0], "item": "outline.se"},
            {"answer": ids[1], "item": "outline.se"},
            {"answer": ids[2], "item": "outline.pvalue"},
            {"answer": ids[3], "item": null},
            {"answer": "no-such-answer", "item": "outline.interval"},
            {"answer": ids[2], "item": "outline.nowhere"}]}),
    );
    assert_eq!(placed["placed"], 3, "{placed}");
    assert_eq!(placed["fits_no_item"], 1, "{placed}");
    assert_eq!(placed["refused"].as_array().unwrap().len(), 2, "{placed}");
    assert_eq!(placed["earlier_answers"]["to_place"], 0, "{placed}");
    assert_eq!(
        placed["worked_on_earlier"][0]["target"], "m",
        "once nothing is left to place, place names what the plan checks first: {placed}"
    );
    assert_eq!(placed["worked_on_earlier"][0]["count"], 1, "{placed}");

    let read = map(&e, json!({"action": "read", "target": "m"}));
    assert_eq!(read["earlier_answers"]["placed"], 3, "{read}");
    assert_eq!(read["earlier_answers"]["unsorted"], 1, "{read}");
    assert_eq!(
        read["coverage"]["never_asked"], 3,
        "an earlier answer is no answer on this record: {read}"
    );
    assert_eq!(
        read["coverage"]["no_blank_page_pass"], 3,
        "an earlier answer is never a pass: {read}"
    );
    let worked = read["worked_on_earlier"]["items"].as_array().unwrap();
    assert_eq!(worked.len(), 1, "{read}");
    assert_eq!(worked[0]["id"], "outline.se", "{read}");
    assert!(read["worked_on_earlier"].get("taught_first").is_none());

    let one = map(&e, json!({"action": "read", "item": "outline.se"}));
    let record = one["record"].as_str().unwrap();
    assert!(
        record.starts_with("worked on earlier, not asked on this record yet; before this record: 1 of 2 answers right, unaided and cold"),
        "{one}"
    );
    assert!(record.ends_with("none is a pass"), "{one}");
    assert_eq!(
        one["earlier"]["answers"].as_array().unwrap().len(),
        2,
        "{one}"
    );
    let pvalue = map(&e, json!({"action": "read", "item": "outline.pvalue"}));
    let line = pvalue["record"].as_str().unwrap();
    assert!(
        line.starts_with("not asked on this record yet; before this record: 1 answer on "),
        "{pvalue}"
    );
    assert!(
        line.ends_with(", wrong, unaided and cold; not a pass"),
        "{pvalue}"
    );
    let interval = map(&e, json!({"action": "read", "item": "outline.interval"}));
    assert_eq!(interval["record"], "never asked", "{interval}");

    let view = full_view(&e);
    assert_eq!(view["earlier"]["placed"], 3, "{view}");
    assert_eq!(view["earlier"]["by_model"], 3, "{view}");
    assert_eq!(view["earlier"]["unsorted"].as_array().unwrap().len(), 1);
    let se = &item(&view, "outline.se")["evidence"];
    assert_eq!(se["passes"], 0, "{se}");
    assert_eq!(se["answers"], 0, "{se}");
    assert_eq!(se["earlier"]["answers"], 2, "{se}");
    assert_eq!(se["earlier"]["right_unaided_cold"], 1, "{se}");
    assert_eq!(se["earlier"]["worked_on_earlier"], true, "{se}");
    assert_eq!(
        item(&view, "outline.pvalue")["evidence"]["earlier"]["worked_on_earlier"],
        false
    );
    assert!(item(&view, "outline.interval")["evidence"]["earlier"].is_null());

    let rows = attempts(&e);
    let by: Vec<(Value, Value)> = rows
        .iter()
        .map(|r| (r["item"].clone(), r["placed_by"].clone()))
        .collect();
    assert_eq!(
        by,
        [
            (json!("outline.se"), json!("model")),
            (json!("outline.se"), json!("model")),
            (json!("outline.pvalue"), json!("model")),
            (Value::Null, Value::Null)
        ],
        "{rows:?}"
    );
    assert!(
        rows.iter()
            .all(|r| r["from"] == "earlier" && r["pass"].is_null() && r["outcome"].is_null()),
        "{rows:?}"
    );
    assert!(
        !e.workspace.join(".magnesium/record.sqlite").exists(),
        "placing earlier answers starts no record"
    );
    let plan = std::fs::read_to_string(e.workspace.join("Study/m/plan.md")).unwrap();
    assert!(
        plan.contains("| Worked on earlier | 1 item has an answer from before this record"),
        "{plan}"
    );
    assert!(
        plan.contains("| worked on earlier, not asked on this record yet; before this record: 1 of 2 answers right, unaided and cold"),
        "{plan}"
    );
}

#[test]
fn a_placement_is_kept_as_written_and_a_later_one_is_added_beside_it() {
    let e = folder_with_earlier_answers_and_a_map();
    let ids = answer_ids(&e);
    map(
        &e,
        json!({"action": "place", "placements": [{"answer": ids[0], "item": "outline.interval"}, {"answer": ids[3], "item": null}]}),
    );
    let conn = Connection::open(e.workspace.join(".magnesium/map.sqlite")).unwrap();
    let changed = conn.execute("UPDATE earlier_placements SET item = 'outline.se'", []);
    assert!(
        changed
            .unwrap_err()
            .to_string()
            .contains("a placement is written once"),
    );
    let removed = conn.execute("DELETE FROM earlier_placements", []);
    assert!(
        removed
            .unwrap_err()
            .to_string()
            .contains("the map keeps every placement")
    );
    let (rows, made_by): (i64, String) = conn
        .query_row(
            "SELECT count(*), min(made_by) FROM earlier_placements",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((rows, made_by.as_str()), (2, "model"));
    drop(conn);

    let again = map(
        &e,
        json!({"action": "place", "placements": [{"answer": ids[0], "item": "outline.interval"}]}),
    );
    assert_eq!(again["already_there"], 1, "{again}");
    map(
        &e,
        json!({"action": "place", "placements": [{"answer": ids[0], "item": "outline.se"}]}),
    );
    let conn = Connection::open(e.workspace.join(".magnesium/map.sqlite")).unwrap();
    let rows: i64 = conn
        .query_row("SELECT count(*) FROM earlier_placements", [], |r| r.get(0))
        .unwrap();
    assert_eq!(rows, 3, "the first placement stays beside the later one");
    drop(conn);
    let placed: Vec<Value> = attempts(&e).iter().map(|r| r["item"].clone()).collect();
    assert_eq!(
        placed[0], "outline.se",
        "the later placement is the one read"
    );

    let refused = v2::tool_output(
        &e,
        "claude",
        THREAD,
        "course_map",
        json!({"action": "place", "placements": [{"answer": ids[1], "item": "task.d1"}]}),
    );
    let refused: Value = serde_json::from_slice(&refused.stdout).unwrap();
    assert!(refused.to_string().contains("task.d1"), "{refused}");

    let read = map(&e, json!({"action": "read", "target": "m"}));
    assert_eq!(
        read["earlier_answers"]["to_place"], 2,
        "one read and fitting no item is not work to do again: {read}"
    );
    assert!(read["earlier_answers"]["to_read_again"].is_null(), "{read}");
    let wrote = map(
        &e,
        json!({"action": "write", "target": "m",
               "items": [{"kind": "idea", "title": "Bayes' rule with two hypotheses", "ref": "bayes"}],
               "scope": [{"ref": "outline.bayes", "state": "in"}]}),
    );
    assert_eq!(
        wrote["earlier_answers"]["to_place"], 2,
        "a map that gains an item does not turn an answer a run has read into work to do: {wrote}"
    );
    let read = map(&e, json!({"action": "read", "target": "m"}));
    assert_eq!(read["earlier_answers"]["to_place"], 2, "{read}");
    assert_eq!(
        read["earlier_answers"]["to_read_again"], 1,
        "it is counted apart, to be read against the new item: {read}"
    );
    let listed = map(&e, json!({"action": "earlier"}));
    assert_eq!(
        listed["answers"].as_array().unwrap().len(),
        2,
        "the answers no run has read come first: {listed}"
    );
    assert!(listed["added_since"].is_null(), "{listed}");
    let placed = map(
        &e,
        json!({"action": "place", "placements": [{"answer": ids[1], "item": "outline.se"}, {"answer": ids[2], "item": "outline.pvalue"}]}),
    );
    assert_eq!(placed["earlier_answers"]["to_place"], 0, "{placed}");

    let listed = map(&e, json!({"action": "earlier"}));
    let answers = listed["answers"].as_array().unwrap();
    assert_eq!(answers.len(), 1, "{listed}");
    assert_eq!(answers[0]["answer"], ids[3].as_str(), "{listed}");
    assert_eq!(answers[0]["read_before"], true, "{listed}");
    assert_eq!(listed["added_since"]["count"], 1, "{listed}");
    assert!(
        listed["added_since"]["items"][0]
            .as_str()
            .unwrap()
            .starts_with("outline.bayes: "),
        "it is listed beside the item added since it was read, and no other: {listed}"
    );
    assert!(
        listed["note"]
            .as_str()
            .unwrap()
            .contains("send it with item null again"),
        "{listed}"
    );
    let wrote = map(
        &e,
        json!({"action": "write", "target": "m", "scope": [{"ref": "outline.interval", "state": "in"}]}),
    );
    assert!(
        wrote["earlier_answers"].is_null(),
        "no write lists an answer already read as work to do: {wrote}"
    );
    let again = map(
        &e,
        json!({"action": "place", "placements": [{"answer": ids[3], "item": null}]}),
    );
    assert_eq!(
        again["fits_no_item"], 1,
        "no item, said again against the new items, is kept as a new reading: {again}"
    );
    let read = map(&e, json!({"action": "read", "target": "m"}));
    assert!(
        read["earlier_answers"]["to_read_again"].is_null(),
        "and it is not listed again while the map stays as it is: {read}"
    );
    assert_eq!(read["earlier_answers"]["unsorted"], 1, "{read}");
    let conn = Connection::open(e.workspace.join(".magnesium/map.sqlite")).unwrap();
    let rows: i64 = conn
        .query_row("SELECT count(*) FROM earlier_placements", [], |r| r.get(0))
        .unwrap();
    assert_eq!(rows, 6, "every reading is kept");
    drop(conn);

    map(
        &e,
        json!({"action": "write", "target": "m",
               "items": [{"kind": "idea", "title": "The odds form of Bayes' rule", "ref": "odds"}]}),
    );
    let read = map(&e, json!({"action": "read", "target": "m"}));
    assert_eq!(read["earlier_answers"]["to_read_again"], 1, "{read}");
    let placed = map(
        &e,
        json!({"action": "place", "placements": [{"answer": ids[3], "item": "outline.bayes"}]}),
    );
    assert_eq!(placed["placed"], 1, "{placed}");
    assert_eq!(placed["earlier_answers"]["unsorted"], 0, "{placed}");

    map(
        &e,
        json!({"action": "write", "remove_items": ["outline.se"]}),
    );
    let placed: Vec<Value> = attempts(&e).iter().map(|r| r["item"].clone()).collect();
    assert_eq!(
        placed[0],
        Value::Null,
        "an answer whose item left the map is unsorted again"
    );
    let read = map(&e, json!({"action": "read", "target": "m"}));
    assert_eq!(
        read["earlier_answers"]["to_place"], 2,
        "and it is work to do again, because the reading it had named an item that is gone: {read}"
    );
}

#[test]
fn the_plan_checks_an_item_worked_on_earlier_before_it_teaches_it_and_stops_once_it_was_asked() {
    let e = folder_with_earlier_answers_and_a_map();
    let ids = answer_ids(&e);
    map(
        &e,
        json!({"action": "place", "placements": [
            {"answer": ids[0], "item": "outline.se"},
            {"answer": ids[1], "item": "outline.se"},
            {"answer": ids[2], "item": "outline.pvalue"},
            {"answer": ids[3], "item": null}]}),
    );
    let wrote = map(
        &e,
        json!({"action": "write", "target": "m",
               "items": [{"kind": "task", "title": "find a standard error", "ref": "d1"}, {"kind": "task", "title": "read one p-value", "ref": "d2"}],
               "links": [{"item": "task.d1", "uses": ["outline.se"]}, {"item": "task.d2", "uses": ["outline.pvalue"]}],
               "blocks": [{"title": "Sampling and tests", "sections": ["outline.se", "outline.pvalue"], "tasks": ["task.d1", "task.d2"], "minutes": 30, "opens_with": "teach"}]}),
    );
    assert_eq!(
        wrote["worked_on_earlier"]["taught_first"][0]["id"], "outline.se",
        "the write that teaches it first says so: {wrote}"
    );
    let read = map(&e, json!({"action": "read", "target": "m"}));
    let taught = read["worked_on_earlier"]["taught_first"]
        .as_array()
        .unwrap();
    assert_eq!(taught.len(), 1, "{read}");
    assert_eq!(taught[0]["id"], "outline.se", "{read}");
    assert_eq!(taught[0]["block"], 1, "{read}");
    assert_eq!(taught[0]["opens_with"], "teach", "{read}");

    let wrote_again = map(
        &e,
        json!({"action": "write", "target": "m",
               "blocks": [{"title": "What you did before", "tasks": ["task.d1"], "minutes": 10, "opens_with": "test"},
                          {"title": "Sampling and tests", "sections": ["outline.se", "outline.pvalue"], "tasks": ["task.d2"], "minutes": 20, "opens_with": "teach"}]}),
    );
    let read = map(&e, json!({"action": "read", "target": "m"}));
    assert!(
        wrote_again.get("worked_on_earlier").is_none(),
        "{wrote_again}"
    );
    assert_eq!(read["worked_on_earlier"]["count"], 1, "{read}");
    assert!(
        read["worked_on_earlier"].get("taught_first").is_none(),
        "a test block that asks it comes first: {read}"
    );

    said(&e, "p1", "/magnesium:learn standard error");
    v2::tool(
        &e,
        "claude",
        "new",
        "turn",
        json!({"message": "talk", "target": "m", "reply": {"task": {"ref": "task.d1", "items": ["outline.se"], "posed": "as_source"}}}),
    );
    replied(
        &e,
        "p1",
        "From a blank page: a sample of 64 has s = 16. Find the standard error of the mean.",
    );
    said(&e, "p2", "16 over the square root of 64, so 2.");
    v2::tool(
        &e,
        "claude",
        "new",
        "turn",
        json!({"message": "answer", "answers": [{"items": [{"item": "outline.se", "mark": "right"}], "help": "none"}]}),
    );
    replied(&e, "p2", "Right.");
    let read = map(&e, json!({"action": "read", "target": "m"}));
    assert!(
        read.get("worked_on_earlier").is_none(),
        "once it is asked on this record the record speaks for it: {read}"
    );
    let one = map(&e, json!({"action": "read", "item": "outline.se"}));
    let record = one["record"].as_str().unwrap();
    assert!(record.starts_with("1 answer"), "{one}");
    assert!(
        record.contains("before this record: 1 of 2 answers right, unaided and cold"),
        "the earlier answers stay in its history: {one}"
    );
}

#[test]
fn a_planning_run_is_told_of_earlier_answers_before_there_is_a_map_and_at_each_write_until_they_are_placed()
 {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    v2::start(&e, "claude", "old");
    answered_before(
        &e,
        "o1",
        "pval",
        "A test gives p = 0.03 at alpha = 0.05. What do you conclude?",
        "right",
        true,
    );
    let none = map(&e, json!({"action": "read", "target": "m"}));
    assert_eq!(none["map"], "none", "{none}");
    assert_eq!(none["earlier_answers"]["total"], 1, "{none}");
    let wrote = map(
        &e,
        json!({"action": "write", "target": "m", "facts": {"label": "Midterm"},
               "items": [{"kind": "idea", "title": "P-values", "ref": "pvalue"}],
               "scope": [{"ref": "outline.pvalue", "state": "in"}]}),
    );
    assert_eq!(wrote["earlier_answers"]["to_place"], 1, "{wrote}");
    let id = answer_ids(&e).remove(0);
    let placed = map(
        &e,
        json!({"action": "place", "placements": [{"answer": id, "item": "OUTLINE.pvalue "}]}),
    );
    assert_eq!(placed["placed"], 1, "{placed}");
    let wrote = map(
        &e,
        json!({"action": "write", "target": "m", "facts": {"goal": "pass"}}),
    );
    assert!(wrote.get("earlier_answers").is_none(), "{wrote}");

    let fresh = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&fresh);
    let none = map(&fresh, json!({"action": "read"}));
    assert!(
        none.get("earlier_answers").is_none(),
        "a folder with no earlier answers hears nothing of them: {none}"
    );
    let refused = v2::tool_output(
        &fresh,
        "claude",
        THREAD,
        "course_map",
        json!({"action": "place", "placements": [{"answer": "a-1", "item": "outline.x"}]}),
    );
    assert!(
        String::from_utf8_lossy(&refused.stdout).contains("no course map yet")
            || String::from_utf8_lossy(&refused.stderr).contains("no course map yet"),
        "{refused:?}"
    );
}
