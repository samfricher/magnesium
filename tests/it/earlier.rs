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
    let record = rusqlite::Connection::open(e.workspace.join(".magnesium/record.sqlite")).unwrap();
    let kept = |table: &str| -> i64 {
        record
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
            .unwrap()
    };
    assert_eq!(
        (
            kept("earlier_answers"),
            kept("turns"),
            kept("answers"),
            kept("answer_items")
        ),
        (4, 0, 0, 0),
        "the record holds the earlier answers and nothing else: no turn, no answer, no mark"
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
        json!({"message": "talk", "target": "m", "reply": {"explained": [], "task": {"ref": "task.d1", "items": ["outline.se"], "posed": "as_source"}}}),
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

fn folder_with_earlier_answers() -> TestEnvironment {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    v2::start(&e, "claude", "old");
    for (id, label, question, first_try, cold) in [
        (
            "o1",
            "sem",
            "A sample of 49 has s = 14. Find the standard error.",
            "right",
            true,
        ),
        (
            "o2",
            "sem",
            "Why does the standard error shrink as n grows?",
            "wrong",
            false,
        ),
        (
            "o3",
            "pval",
            "A test gives p = 0.03 at alpha = 0.05. Conclude.",
            "wrong",
            true,
        ),
        (
            "o4",
            "bayes",
            "Two coins, one fair: chance of the fair one given a head.",
            "right",
            true,
        ),
    ] {
        answered_before(&e, id, label, question, first_try, cold);
    }
    e
}

fn older_store(e: &TestEnvironment) -> std::path::PathBuf {
    e.workspace.join(".magnesium/state.sqlite")
}

fn older_bytes(e: &TestEnvironment) -> Vec<Option<Vec<u8>>> {
    ["", "-wal", "-journal"]
        .iter()
        .map(|suffix| {
            let mut name = older_store(e).into_os_string();
            name.push(suffix);
            std::fs::read(name).ok()
        })
        .collect()
}

fn older_ids(e: &TestEnvironment) -> Vec<String> {
    let older =
        Connection::open_with_flags(older_store(e), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .unwrap();
    let mut statement = older
        .prepare("SELECT attempt_id FROM attempts ORDER BY answered_at_ms, attempt_no")
        .unwrap();
    statement
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

fn copied(e: &TestEnvironment) -> Vec<(String, String, i64)> {
    let path = e.workspace.join(".magnesium/record.sqlite");
    if !path.exists() {
        return Vec::new();
    }
    let record = Connection::open(path).unwrap();
    let held: bool = record
        .query_row(
            "SELECT count(*) = 1 FROM sqlite_master WHERE name = 'earlier_answers'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    if !held {
        return Vec::new();
    }
    let mut statement = record
        .prepare("SELECT answer, mark, imported_ms FROM earlier_answers ORDER BY rowid")
        .unwrap();
    statement
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

fn record_count(e: &TestEnvironment, table: &str) -> i64 {
    Connection::open(e.workspace.join(".magnesium/record.sqlite"))
        .unwrap()
        .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
        .unwrap()
}

fn schedule(e: &TestEnvironment, as_of: &str, target: Option<&str>) -> Value {
    let mut command = e.command();
    command.args(["schedule", "--json", "--as-of", as_of]);
    if let Some(target) = target {
        command.args(["--target", target]);
    }
    let output = command.output().unwrap();
    assert!(output.status.success(), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn earlier_answers_are_copied_once_under_the_ids_they_had_and_the_older_store_is_left_byte_for_byte()
 {
    let e = folder_with_earlier_answers();
    let ids = older_ids(&e);
    assert_eq!(ids.len(), 4);
    assert!(
        copied(&e).is_empty(),
        "nothing is copied until something reads"
    );
    let before = older_bytes(&e);

    assert_eq!(attempts(&e).len(), 4);
    let first = copied(&e);
    assert_eq!(
        first.iter().map(|row| row.0.clone()).collect::<Vec<_>>(),
        ids,
        "each copy keeps the id the older store gave the answer"
    );
    assert_eq!(
        first.iter().map(|row| row.1.as_str()).collect::<Vec<_>>(),
        ["right", "wrong", "wrong", "right"]
    );
    assert_eq!(
        older_bytes(&e),
        before,
        "copying reads the older store and writes nothing to it"
    );

    assert_eq!(attempts(&e).len(), 4);
    map(
        &e,
        json!({"action": "write", "target": "m", "facts": {"label": "Midterm", "at": "2999-01-02 09:00"},
               "items": [{"kind": "idea", "title": "Standard error of a mean", "ref": "se"}]}),
    );
    full_view(&e);
    let progress = e.command().args(["progress", "--json"]).output().unwrap();
    assert!(progress.status.success(), "{progress:?}");
    let destination = e.root.join("export");
    let exported = e
        .command()
        .arg("export")
        .arg(&destination)
        .output()
        .unwrap();
    assert!(exported.status.success(), "{exported:?}");
    assert_eq!(
        copied(&e),
        first,
        "a second read copies nothing and changes no copy"
    );
    assert_eq!(record_count(&e, "earlier_corrections"), 0);
    assert_eq!(
        older_ids(&e),
        ids,
        "the older store still holds every answer"
    );
    let data: Value =
        serde_json::from_slice(&std::fs::read(destination.join("learner.json")).unwrap()).unwrap();
    assert_eq!(
        data["record"]["earlier_answers"].as_array().unwrap().len(),
        4,
        "an export holds each earlier answer once"
    );
}

#[test]
fn an_answer_kept_the_older_way_afterwards_is_copied_by_the_next_read_and_a_change_to_one_is_added_beside_it()
 {
    let e = folder_with_earlier_answers();
    attempts(&e);
    let first = copied(&e);
    assert_eq!(first.len(), 4);

    answered_before(
        &e,
        "o5",
        "interval",
        "Give a 95% interval for a mean of 20 with standard error 2.",
        "wrong",
        true,
    );
    assert_eq!(
        copied(&e),
        first,
        "the older way writes nothing to the record"
    );
    let rows = attempts(&e);
    assert_eq!(rows.len(), 5, "{rows:?}");
    let second = copied(&e);
    assert_eq!(
        second[..4],
        first[..],
        "the first copies stay as they were written"
    );
    let late = older_ids(&e)[4].clone();
    assert_eq!(second[4].0, late);
    assert_eq!(second[4].1, "wrong");

    let corrected = v2::tool(
        &e,
        "claude",
        "old",
        "learning_step",
        json!({"schema": "learner-model/v2", "action": "update", "request_id": "fix",
               "attempt_corrections": [{"attempt_id": late, "first_try": "right", "reason": "The key was misread; the interval was right."}]}),
    );
    assert_eq!(corrected["update_status"], "committed", "{corrected}");
    let rows = attempts(&e);
    assert_eq!(rows.len(), 5, "{rows:?}");
    let shown = rows
        .iter()
        .find(|r| r["attempt_id"] == late.as_str())
        .unwrap();
    assert_eq!(
        shown["mark"], "right",
        "the answer is shown as it now stands: {shown}"
    );
    assert!(
        shown["pass"].is_null() && shown["outcome"].is_null(),
        "{shown}"
    );
    assert_eq!(
        copied(&e),
        second,
        "the copy first written is never rewritten"
    );
    let record = Connection::open(e.workspace.join(".magnesium/record.sqlite")).unwrap();
    let change: (String, String) = record
        .query_row("SELECT answer, mark FROM earlier_corrections", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();
    assert_eq!(change, (late, "right".to_owned()));
    attempts(&e);
    assert_eq!(
        record_count(&e, "earlier_corrections"),
        1,
        "a change is added once"
    );
}

#[test]
fn the_record_refuses_to_change_or_drop_an_earlier_answer() {
    let e = folder_with_earlier_answers();
    attempts(&e);
    let id = older_ids(&e)[0].clone();
    let corrected = v2::tool(
        &e,
        "claude",
        "old",
        "learning_step",
        json!({"schema": "learner-model/v2", "action": "update", "request_id": "fix",
               "attempt_corrections": [{"attempt_id": id, "first_try": "wrong", "reason": "A sign was dropped."}]}),
    );
    assert_eq!(corrected["update_status"], "committed", "{corrected}");
    attempts(&e);
    let before = copied(&e);
    let record = Connection::open(e.workspace.join(".magnesium/record.sqlite")).unwrap();
    for (statement, refusal) in [
        (
            "UPDATE earlier_answers SET mark = 'right'",
            "an earlier answer is written once",
        ),
        (
            "DELETE FROM earlier_answers",
            "the record keeps every earlier answer",
        ),
        (
            "UPDATE earlier_corrections SET mark = 'right'",
            "a correction of an earlier answer is written once",
        ),
        (
            "DELETE FROM earlier_corrections",
            "the record keeps every correction of an earlier answer",
        ),
    ] {
        let refused = record.execute(statement, []).unwrap_err().to_string();
        assert!(refused.contains(refusal), "{statement}: {refused}");
    }
    drop(record);
    assert_eq!(copied(&e), before);
    assert_eq!(record_count(&e, "earlier_corrections"), 1);
}

#[test]
fn copying_earlier_answers_changes_no_mark_no_pass_and_nothing_the_schedule_says() {
    let e = folder_with_earlier_answers();
    let as_of = (chrono::Utc::now() + chrono::Duration::days(1)).to_rfc3339();

    assert_eq!(schedule(&e, &as_of, None), json!({"record": "none"}));
    assert!(copied(&e).is_empty());
    attempts(&e);
    assert_eq!(copied(&e).len(), 4);
    let empty = schedule(&e, &as_of, None);
    assert_eq!(
        (
            &empty["items"],
            &empty["ranked"],
            &empty["sitting"]["checks"],
            &empty["sitting"]["carried"],
            &empty["unchecked"]
        ),
        (&json!([]), &json!([]), &json!([]), &json!([]), &Value::Null),
        "the copy made the record file, as a first lesson does, and its schedule holds nothing: {empty}"
    );

    crate::support::lessons::map(
        &e,
        "m",
        "Midterm",
        &[("se", "Standard error of a mean"), ("pv", "P-values")],
    );
    crate::support::lessons::study(&e, 1, &[("task.se", "right")]);
    answered_before(&e, "o5", "task.pv", "P-values", "right", true);
    answered_before(
        &e,
        "o6",
        "task.se",
        "Standard error of a mean",
        "wrong",
        true,
    );
    assert_eq!(
        copied(&e).len(),
        4,
        "the two late answers are not copied yet"
    );
    let before = (schedule(&e, &as_of, None), schedule(&e, &as_of, Some("m")));
    let marks = (
        record_count(&e, "answers"),
        record_count(&e, "answer_items"),
    );
    assert_eq!(marks, (1, 1));

    let rows = attempts(&e);
    assert_eq!(copied(&e).len(), 6);
    assert_eq!(
        (schedule(&e, &as_of, None), schedule(&e, &as_of, Some("m"))),
        before,
        "an earlier answer, even one named for an item and marked right and cold, moves no check"
    );
    assert_eq!(
        (
            record_count(&e, "answers"),
            record_count(&e, "answer_items")
        ),
        marks
    );
    let items = before.1["items"].as_array().unwrap();
    let pv = items.iter().find(|i| i["item"] == "task.pv");
    assert!(
        pv.is_none_or(|i| i["passes"] == 0 && i["on_list"] != true),
        "an item only ever answered the older way has no pass and is not on the ask-again list: {pv:?}"
    );
    let se = items.iter().find(|i| i["item"] == "task.se").unwrap();
    assert_eq!(se["slips"].as_i64().unwrap_or(0), 0, "{se}");
    assert!(
        rows.iter()
            .filter(|r| r["from"] == "earlier")
            .all(|r| r["pass"].is_null() && r["outcome"].is_null()),
        "{rows:?}"
    );
    assert_eq!(rows.iter().filter(|r| r["from"] == "earlier").count(), 6);
}

#[test]
fn a_placement_written_before_the_answers_were_copied_still_finds_its_answer() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    v2::start(&e, "claude", "old");
    map(
        &e,
        json!({"action": "write", "target": "m", "facts": {"label": "Midterm", "at": "2999-01-02 09:00"},
               "items": [{"kind": "idea", "title": "Standard error of a mean", "ref": "se"},
                         {"kind": "idea", "title": "P-values", "ref": "pvalue"}],
               "scope": [{"ref": "outline.se", "state": "in"}, {"ref": "outline.pvalue", "state": "in"}]}),
    );
    answered_before(
        &e,
        "o1",
        "sem",
        "A sample of 49 has s = 14. Find the standard error.",
        "right",
        true,
    );
    answered_before(
        &e,
        "o2",
        "pval",
        "A test gives p = 0.03 at alpha = 0.05. Conclude.",
        "wrong",
        true,
    );
    answered_before(
        &e,
        "o3",
        "bayes",
        "Two coins, one fair: chance of the fair one given a head.",
        "right",
        true,
    );
    let ids = older_ids(&e);
    assert!(
        copied(&e).is_empty(),
        "the placements below are written before any copy exists"
    );
    let placed = Connection::open(e.workspace.join(".magnesium/map.sqlite")).unwrap();
    for (answer, item) in [
        (&ids[0], Some("outline.se")),
        (&ids[1], Some("outline.pvalue")),
        (&ids[2], None),
    ] {
        placed
            .execute(
                "INSERT INTO earlier_placements(answer, item, made_by, at_ms) VALUES (?1, ?2, 'model', 1)",
                rusqlite::params![answer, item],
            )
            .unwrap();
    }
    drop(placed);

    let view = full_view(&e);
    assert_eq!(copied(&e).len(), 3);
    assert_eq!(view["earlier"]["total"], 3, "{view}");
    assert_eq!(view["earlier"]["placed"], 2, "{view}");
    assert_eq!(
        view["earlier"]["unsorted"].as_array().unwrap().len(),
        1,
        "{view}"
    );
    let se = &item(&view, "outline.se")["evidence"];
    assert_eq!(se["earlier"]["answers"], 1, "{se}");
    assert_eq!(se["earlier"]["right_unaided_cold"], 1, "{se}");
    assert_eq!(se["passes"], 0, "{se}");
    let by: Vec<(Value, Value)> = attempts(&e)
        .iter()
        .map(|r| (r["attempt_id"].clone(), r["item"].clone()))
        .collect();
    assert_eq!(
        by,
        [
            (json!(ids[0]), json!("outline.se")),
            (json!(ids[1]), json!("outline.pvalue")),
            (json!(ids[2]), Value::Null)
        ]
    );
}
