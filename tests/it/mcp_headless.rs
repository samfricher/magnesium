use serde_json::{Value, json};

use crate::support::TestEnvironment;
use crate::support::mcp::McpClient;

fn client(e: &TestEnvironment) -> McpClient {
    let mut client = McpClient::spawn(e, &[]);
    client.initialize();
    client
}

#[test]
fn the_server_offers_its_seven_tools_and_each_stage_of_guidance_and_nothing_else() {
    let e = TestEnvironment::study();
    let mut c = client(&e);
    let listed = c.request(2, "tools/list", json!({}));
    let tools = listed["result"]["tools"].as_array().unwrap();
    let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    let seven = "context search_sources sources course_map turn record compute";
    assert_eq!(names.join(" "), seven);
    assert!(listed.to_string().len() < 27_000, "the tools cost too much");
    for tool in tools {
        let writes = ["course_map", "turn", "compute"].contains(&tool["name"].as_str().unwrap());
        assert_eq!(tool["annotations"]["readOnlyHint"], !writes, "{tool}");
        assert_eq!(tool["inputSchema"]["type"], "object", "{tool}");
    }
    for stage in ["lesson", "window", "planning"] {
        let served = c.call_value(3, "context", json!({"stage": stage}));
        assert_eq!(served["status"], "served", "{stage}: {served}");
        assert!(served["text"].as_str().is_some_and(|text| text.len() > 500));
    }
    if cfg!(unix) {
        let sum = c.call_value(3, "compute", json!({"code": "print(equiv('1/2', '0.5'))"}));
        assert_eq!(sum["stdout"], "True\n", "{sum}");
    }
    c.close_cleanly();
}

#[test]
fn a_refused_batch_is_saved_whole_once_only_what_was_wrong_is_sent() {
    let batch = |lists: &str, marks: Value, date: &str| {
        let idea = |name: &str| json!({"kind": "idea", "parent": "outline.lists", "ref": name, "title": name, "note": "n".repeat(600)});
        let fold = format!("{lists}.fold");
        json!({"action": "write", "target": "m",
            "items": [
                {"kind": "section", "ref": "lists", "title": "Lists"}, idea("map"), idea("fold"),
                {"kind": "form", "parent": fold, "ref": "right", "title": "Fold from the right"},
                {"kind": "task", "ref": "d1", "title": "Sum a list", "marks": marks},
                {"kind": "task", "ref": "d2", "title": "Reverse a list"}],
            "links": [
                {"item": "task.d1", "uses": [format!("{fold}.right")]},
                {"item": "task.d2", "uses": [fold]}],
            "scope": [{"ref": "outline.lists", "state": "in"}],
            "blocks": [{"title": "Lists", "tasks": ["task.d1", "task.d2"], "done": date}]})
    };
    let studies = [TestEnvironment::study(), TestEnvironment::study()];
    let [mut c, mut whole] = studies.each_ref().map(client);
    let mut ask = |request: Value| c.try_call(2, "course_map", request);
    let fix = |id: &str, mut changes: Value| {
        changes["batch"] = json!(id);
        json!({"action": "write", "fix": changes})
    };
    let kept = |said: &str| said.split("\"batch\":\"").nth(1).expect(said)[..6].to_owned();
    let bad = batch("outline", json!(5), "Friday");
    let day = json!({"done": "2026-01-02"});

    let said = ask(bad.clone()).unwrap_err();
    for named in [
        "items[3] and 1 more: no item \"outline.fold\" on the map; is it \"outline.lists.fold\"?",
        "links[0]: no item \"outline.fold.right\" on the map; is it \"outline.lists.fold.right\"?",
        "items[4] \"Sum a list\": marks are for a question",
        "blocks[0] \"Lists\": done \"Friday\" must be a date",
    ] {
        assert!(said.contains(named), "{named}: {said}");
    }
    assert_eq!(ask(json!({"action": "read"})).unwrap()["items"], 0);
    for (request, why) in [
        (fix("ffffff", json!({"blocks[0]": day})), "no batch"),
        (
            fix(&kept(&said), json!({"items[5]": {"marks": null}})),
            "was not wrong",
        ),
    ] {
        assert!(ask(request).unwrap_err().contains(why), "{why}");
    }
    let mut with_more = fix(&kept(&said), json!({"blocks[0]": day}));
    with_more["items"] = json!([{"kind": "idea", "title": "Left behind"}]);
    assert!(ask(with_more).unwrap_err().contains("leave out items"));

    let facts = json!({"action": "write", "target": "m", "facts": {"goal": "an A"}});
    ask(facts.clone()).unwrap();
    let all = json!({"items[4]": {"marks": null}, "blocks[0]": day});
    let since = ask(fix(&kept(&said), all)).unwrap_err();
    assert!(since.contains("the map is at revision 1, not 0"), "{since}");

    let again = ask(bad).unwrap_err();
    let half = ask(fix(&kept(&again), json!({"items[4]": {"marks": null}}))).unwrap_err();
    assert!(
        half.starts_with("Magnesium could not invoke course_map: blocks[0] \"Lists\": done"),
        "{half}"
    );
    ask(fix(&kept(&half), json!({"blocks[0]": day}))).unwrap();

    whole.call_value(2, "course_map", facts);
    let right = batch("outline.lists", Value::Null, "2026-01-02");
    whole.call_value(2, "course_map", right);
    for read in [json!({"target": "m"}), json!({"item": "task.d1"})] {
        let mut read = read;
        read["action"] = json!("read");
        let expected = whole.call_value(2, "course_map", read.clone());
        assert_eq!(ask(read).unwrap(), expected);
    }
    c.close_cleanly();
    whole.close_cleanly();
}

#[test]
fn a_refused_batch_cannot_loop_the_map_retitle_what_the_learner_reads_or_link_elsewhere() {
    let e = TestEnvironment::study();
    let mut c = client(&e);
    let mut write = |mut request: Value| {
        request["action"] = json!("write");
        c.try_call(2, "course_map", request)
    };
    let add = |kind: &str, parent: &str, name: &str| json!({"kind": kind, "parent": parent, "ref": name, "title": name});
    write(json!({"items": [
        {"kind": "section", "ref": "a", "title": "A"}, {"kind": "section", "ref": "b", "title": "B"},
        add("idea", "outline.b", "map"), {"kind": "task", "ref": "d1", "title": "Sum a list"}]}))
    .unwrap();

    let inside = |id: &str, parent: &str| json!({"id": id, "parent": parent});
    let new = add("section", "outline.a", "new");
    for items in [
        json!([
            inside("outline.a", "outline.a.new"),
            new,
            add("idea", "outline.a", "j")
        ]),
        json!([
            add("idea", "outline.a.new", "z"),
            inside("outline.a", "outline.a.new.z"),
            new,
            inside("outline.b", "outline.a")
        ]),
    ] {
        let said = write(json!({"items": items})).unwrap_err();
        assert!(said.contains("no item \"outline.a.new\""), "{said}");
    }

    let kept = |said: &str| said.split("\"batch\":\"").nth(1).expect(said)[..6].to_owned();
    let long = "n".repeat(1600);
    let said = write(json!({"target": "m",
        "items": [{"kind": "idea", "ref": "map", "note": long}],
        "links": [{"item": "task.d1", "uses": ["outline.map"]}],
        "scope": [{"ref": "outline.a", "state": "in"}],
        "blocks": [{"title": "Sum", "sections": ["sum"], "tasks": ["task.d1"]}]}))
    .unwrap_err();
    let fix = json!({"batch": kept(&said), "items[0]": {"title": "Map"}, "sum": "outline.a"});
    write(json!({"fix": fix})).unwrap();
    let mut read = |mut request: Value| {
        request["action"] = json!("read");
        c.call_value(2, "course_map", request).to_string()
    };
    let task = read(json!({"item": "task.d1"}));
    assert!(
        task.contains("\"outline.map\"") && !task.contains("outline.b.map"),
        "{task}"
    );
    let plan = read(json!({"target": "m"}));
    assert!(plan.contains("\"title\":\"Sum\""), "{plan}");
    c.close_cleanly();
}
