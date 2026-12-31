use crate::support::{
    TestEnvironment, lessons,
    sources::{prepare_text_fixture, source_test_guard, write_source},
    v2,
};
use serde_json::{Value, json};
use std::cell::Cell;

fn id_of(found: &[(String, String, String)], title: &str) -> String {
    let found = found.iter().find(|(.., known)| known == title);
    found.map(|(id, ..)| id.clone()).unwrap_or_default()
}

struct Study {
    e: TestEnvironment,
    said: Cell<u32>,
}

impl Study {
    fn new() -> Self {
        let e = TestEnvironment::study();
        let said = Cell::new(0);
        Self { e, said }
    }

    fn estimators(minutes: u32, tasks: &[&str]) -> Self {
        let study = Self::new();
        study.plan_estimators(minutes, tasks);
        study
    }

    fn plan_estimators(&self, minutes: u32, tasks: &[&str]) {
        let scope = ["bias", "variance", "mse", "consistency"]
            .map(|id| json!({"ref": format!("outline.{id}"), "state": "in"}));
        self.write(json!({
            "facts": {"label": "Midterm", "at": "2999-01-02 09:00"},
            "items": [
                {"kind": "idea", "title": "Bias of an estimator", "ref": "bias"},
                {"kind": "idea", "title": "Variance of an estimator", "ref": "variance"},
                {"kind": "idea", "title": "Mean squared error", "ref": "mse"},
                {"kind": "idea", "title": "Consistency", "ref": "consistency"},
                {"kind": "task", "title": "MSE of a shrunk mean", "ref": "d1"},
                {"kind": "task", "title": "Bias of a shifted mean", "ref": "d2"},
                {"kind": "task", "title": "Variance of a scaled mean", "ref": "d3"},
                {"kind": "task", "title": "Is the shrunk mean consistent", "ref": "d4"}],
            "links": [
                {"item": "task.d1", "uses": ["outline.bias", "outline.variance", "outline.mse"]},
                {"item": "task.d2", "uses": ["outline.bias"]},
                {"item": "task.d3", "uses": ["outline.variance"]},
                {"item": "task.d4", "uses": ["outline.consistency"]}],
            "scope": scope,
            "blocks": [block("Estimators", minutes, tasks)]}));
    }

    fn call(&self, request: Value) -> Value {
        v2::tool(&self.e, "map", "course_map", request)
    }

    fn write(&self, mut request: Value) -> Value {
        request["action"] = json!("write");
        request["target"] = json!("m");
        self.call(request)
    }

    fn refused(&self, mut request: Value) -> String {
        request["action"] = json!("write");
        request["target"] = json!("m");
        let output = v2::tool_output(&self.e, "map", "course_map", request);
        let said = [output.stdout, output.stderr].concat();
        let said = String::from_utf8(said).unwrap();
        let ok = output.status.success() && !said.contains("\"error\"");
        assert!(!ok, "it was accepted: {said}");
        said
    }

    fn read(&self) -> Value {
        self.call(json!({"action": "read", "target": "m"}))
    }

    fn item(&self, id: &str) -> Value {
        self.call(json!({"action": "read", "item": id}))
    }

    fn page(&self, name: &str) -> String {
        std::fs::read_to_string(self.e.workspace.join("Study/m").join(name)).unwrap()
    }

    fn file(&self, path: &str, text: &str) {
        write_source(&self.e.workspace, path, text);
        prepare_text_fixture(&self.e, path, text);
    }

    fn on_file(&self, path: &str) -> Vec<(String, String, String)> {
        let read = self.call(json!({"action": "read", "file": path}));
        let word = |item: &Value, key: &str| item[key].as_str().unwrap().to_owned();
        let items = read["items"].as_array().unwrap().iter();
        items
            .map(|item| (word(item, "id"), word(item, "kind"), word(item, "title")))
            .collect()
    }

    fn turn_in(&self, surface: &str, request: Value) -> Value {
        self.said.set(self.said.get() + 1);
        let id = format!("p{}", self.said.get());
        lessons::prompt(
            &self.e,
            &id,
            "/magnesium:learn my midterm is on the second of January",
        );
        let surface = [("MAGNESIUM_SURFACE", surface)];
        let output = v2::tool_output_with(&self.e, lessons::THREAD, "turn", request, &surface);
        assert!(output.status.success(), "{output:?}");
        let value: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert!(value.get("error").is_none(), "{value}");
        lessons::stop(&self.e, &id, "What the tutor says.");
        value
    }

    fn turn(&self, request: Value) -> Value {
        self.turn_in("terminal", request)
    }

    fn answer(&self, reference: &str, marks: &[(&str, &str)]) -> Value {
        let items = marks.iter();
        let items = items.map(|(item, mark)| json!({"item": item, "mark": mark}));
        self.turn(json!({"message": "answer", "target": "m", "answers": [{
            "items": items.collect::<Vec<_>>(), "ref": reference, "posed": "as_source",
            "help": "none", "confidence": "sure", "source": "closed"}]}))
    }

    fn new_sitting(&self) -> String {
        self.turn(json!({"message": "talk", "end_sitting": true}));
        text(&self.turn(json!({"message": "talk", "target": "m"}))["state"])
    }
}

fn block(title: &str, minutes: u32, tasks: &[&str]) -> Value {
    json!({"title": title, "tasks": tasks, "minutes": minutes})
}

fn text(lines: &Value) -> String {
    let lines = lines.as_array().into_iter().flatten();
    lines
        .filter_map(Value::as_str)
        .collect::<Vec<_>>()
        .join("\n")
}

fn each<'a>(rows: &'a Value, key: &str) -> Vec<&'a str> {
    let rows = rows.as_array().into_iter().flatten();
    rows.filter_map(|row| row[key].as_str()).collect()
}

#[test]
fn a_heading_becomes_an_exercise_a_question_or_a_place_by_what_it_names() {
    let _one = source_test_guard();
    let study = Study::new();
    let named = [
        ("Exercise 2.31: the taller urn", "exercise"),
        ("1.2 Exercises", "section"),
        ("2.4 Problem 7", "exercise"),
        ("Problem set 3", "section"),
        ("Exercise 4 (b) the bound", "exercise"),
        ("Exercise 4 (c)", "exercise"),
        ("Exercise 5 (a) stands under a whole", "section"),
        ("Exercise 5", "exercise"),
        ("Exercise 2.31 (cont.)", "section"),
        ("Solution to Exercise 2.31", "section"),
        ("Question 2: Short answers", "question"),
        ("Question bank", "section"),
        ("Example: counting paths", "example"),
        ("Example usage", "section"),
    ];
    let headings = named.map(|(title, _)| format!("## {title}\n\nSome words.\n\n"));
    study.file("Materials/week-3.md", &headings.concat());
    study.call(json!({"action": "add_files", "files": [{"path": "Materials/week-3.md"}]}));
    let found = study.on_file("Materials/week-3.md");
    let found = found.iter().map(|(_, kind, title)| (&**title, &**kind));
    assert_eq!(found.collect::<Vec<_>>(), named);
}

#[test]
fn a_changed_file_keeps_the_id_of_every_heading_it_still_has() {
    let _one = source_test_guard();
    let study = Study::new();
    let path = "Materials/lecture-08.md";
    study.file(
        path,
        "# Lecture 8\n\n## Gated units\n\nTwo gates.\n\n## Sampling\n\nOne token.\n",
    );
    study.write(json!({"scope": [{"ref": path, "state": "in"}]}));
    let (gated, sampling) = ("lecture-08.2", "lecture-08.3");
    let before = study.on_file(path);
    assert_eq!(id_of(&before, "Gated units"), gated, "{before:?}");
    assert_eq!(id_of(&before, "Sampling"), sampling, "{before:?}");
    study.write(json!({
        "items": [{"id": gated, "knowledge_type": "causal"},
                  {"kind": "idea", "title": "The reset gate", "parent": gated, "ref": "reset"}],
        "blocks": [block("Gates", 20, &["lecture-08.2.reset"])]}));
    study.file(
        path,
        "# Lecture 8\n\n## Attention\n\nNew.\n\n## Gated units\n\nThree gates.\n",
    );
    let read = study.call(json!({"action": "read", "file": path}));
    assert_eq!(read["changed_since_mapped"], true, "{read}");
    study.call(json!({"action": "add_files", "files": [{"path": path}]}));
    let after = study.on_file(path);
    assert_eq!(id_of(&after, "Gated units"), gated, "{after:?}");
    assert_eq!(id_of(&after, "Sampling"), sampling, "{after:?}");
    assert_eq!(id_of(&after, "Attention"), "lecture-08.4", "{after:?}");
    let kept = study.item(gated);
    assert_eq!(kept["knowledge_type"], "causal", "{kept}");
    assert_eq!(kept["anchor_start"], 7, "{kept}");
    assert_eq!(kept["children"], json!(["lecture-08.2.reset"]), "{kept}");
}

#[test]
fn a_large_map_is_read_in_one_look_and_says_what_it_leaves_out() {
    let _one = source_test_guard();
    let study = Study::new();
    let empty = (0..200).map(|n| format!("## Slide title {n}\n\nWords.\n\n"));
    let text = empty.collect::<String>() + "## The topic asked\n\nWords.\n";
    study.file("Materials/notes.md", &text);
    study.call(json!({"action": "add_files", "target": "m", "files": [{"path": "Materials/notes.md", "code": "notes"}]}));
    let found = study.on_file("Materials/notes.md");
    let topic = id_of(&found, "The topic asked");
    let long = "a way of asking it that takes a long line to tell from the others ".repeat(2);
    let forms = (0..150).map(|n| json!({"parent": format!("{topic}.idea"), "ref": format!("f{n}"), "kind": "form", "title": format!("{n} {long}")}));
    let idea = json!({"parent": topic, "ref": "idea", "kind": "idea", "title": "The idea"});
    study.write(json!({"items": [idea], "facts": {"label": "Midterm", "at": "2999-01-02 09:00"}}));
    study.write(
        json!({"items": forms.collect::<Vec<_>>(), "scope": [{"ref": "notes", "state": "in"}]}),
    );

    let read = study.read();
    let size = read.to_string().len();
    assert!(size < 50_000, "{size} characters go to a file");
    assert_eq!(each(&read["sections"], "id"), [topic]);
    assert_eq!(read["sections_nothing_asked"]["count"], 200);
    assert_eq!(read["coverage"]["never_asked"], 150);
    let asked_as = read["forms"]["ideas"][0]["asked_as"].as_array().unwrap();
    assert_eq!(asked_as.len(), 150);
    let listed = read["never_asked"].as_array().unwrap().len();
    let note = read["note"].as_str().unwrap();
    assert!(note.contains(&format!("first {listed},")), "{note}");
}

#[test]
fn a_file_the_learner_keeps_out_never_reaches_the_map_or_its_search() {
    let _one = source_test_guard();
    let study = Study::new();
    let path = "Materials/spread.md";
    study.file(
        path,
        "# Spread\n\n## Bessel's correction\n\nA denominator one smaller.\n",
    );
    study.write(json!({
        "scope": [{"ref": path, "state": "in"}],
        "items": [{"file": path, "kind": "idea", "title": "Bessel", "ref": "b", "anchor_start": 3,
                   "note": "why the sample variance divides by n − 1 rather than n"}]}));
    let search = |prefix: &str| {
        let query = json!({"query": "why divide sample variance by n-1", "path_prefix": prefix});
        v2::tool(&study.e, "map", "search_sources", query)
    };
    let found = search("Materials");
    assert_eq!(found["on_the_map"][0]["item"], "spread.b", "{found}");
    assert_eq!(found["on_the_map"][0]["anchor_start"], 3, "{found}");
    assert!(search("Study").get("on_the_map").is_none());

    let ignore = study.e.workspace.join(".magnesium/magnesiumignore");
    std::fs::write(ignore, "Materials/spread.md\nMaterials/marks.md\n").unwrap();
    let keep_out = |path: &str| {
        std::fs::write(study.e.workspace.join(path), "# My marks\n").unwrap();
        let refused = study.refused(json!({"files": [{"path": path}]}));
        assert!(refused.contains("left out of reading"), "{refused}");
    };
    keep_out("Materials/marks.md");
    let ignored = search("Materials");
    assert!(ignored.get("on_the_map").is_none(), "{ignored}");
    keep_out("Materials/marks.md");
    let outside = study.refused(json!({"files": [{"path": "../outside.md"}]}));
    assert!(
        outside.contains("not a path inside this study folder"),
        "{outside}"
    );
}

#[test]
fn a_folder_in_scope_brings_its_course_files_and_nothing_else() {
    let _one = source_test_guard();
    let study = Study::new();
    let words = "# Notes\n\n## Bias\n\nSome words.\n";
    for path in [
        "loose.md",
        "Week 1/notes.md",
        "Week 10/notes.md",
        "site/static/page.md",
    ] {
        study.file(path, words);
    }
    let on_disk = |path: &str| {
        let at = study.e.workspace.join(path);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, "words").unwrap();
    };
    for path in [
        "Week 1/.DS_Store",
        "Week 1/figure.svg",
        "site/static/hw1.docx",
    ] {
        on_disk(path);
    }
    study.file("Week 1/more.md", words);
    study.call(json!({"action": "write", "target": "m", "scope": [{"ref": "Week 1/notes.md", "state": "in"}]}));
    assert!(study.e.run(&["_internal", "index"]).status.success());

    let listed = |folder: &str| {
        let inventory = study.call(json!({"action": "inventory", "path_prefix": folder}));
        let files = each(&inventory["listing"], "path");
        files.into_iter().map(str::to_owned).collect::<Vec<_>>()
    };
    let week = ["Week 1/figure.svg", "Week 1/more.md", "Week 1/notes.md"];
    assert_eq!(listed("Week 1"), week);
    assert!(listed(".").contains(&"loose.md".to_owned()));
    let beside = study.read()["beside_scope"]["files"].clone();
    assert_eq!(beside, json!(["Week 1/figure.svg", "Week 1/more.md"]));

    let added = |scope: &str| {
        let written = study.write(json!({"scope": [{"ref": scope, "state": "in"}]}));
        let files = each(&written["files_added"], "path");
        files.into_iter().map(str::to_owned).collect::<Vec<_>>()
    };
    assert_eq!(added("Week 1/"), ["Week 1/figure.svg", "Week 1/more.md"]);
    assert_eq!(added("site/"), ["site/static/hw1.docx"]);
    let all = added("./");
    assert!(all.contains(&"loose.md".to_owned()), "{all:?}");
    assert!(
        !all.iter()
            .any(|path| path.starts_with("Study/m/") || path.starts_with(".claude/")),
        "{all:?}"
    );
}

#[test]
fn the_window_shows_the_map_of_the_nearest_test_ahead_or_of_the_one_asked_for() {
    let study = Study::new();
    for (target, at) in [
        ("final", "2999-04-20"),
        ("quiz", "2001-02-03"),
        ("midterm", "2999-01-02"),
    ] {
        let facts = json!({"label": target, "at": at});
        study.call(json!({"action": "write", "target": target, "facts": facts}));
    }
    let shown = |asked: &str| {
        let map = study.e.json(&["map", &format!("--target={asked}")]);
        assert_eq!(map["targets"].as_array().unwrap().len(), 3, "{map}");
        map["label"].clone()
    };
    assert_eq!(shown("none such"), "midterm");
    assert_eq!(shown("quiz"), "quiz");
}

#[test]
fn a_file_that_is_gone_stays_off_the_map_and_a_changed_one_is_read_again_by_its_code() {
    let _one = source_test_guard();
    let study = Study::new();
    let index = || assert!(study.e.run(&["_internal", "index"]).status.success());
    study.file("Old/gone.md", "# Gone\n");
    study.file("Old/kept-out.md", "# Kept out\n");
    study.file("lec08.md", "# Lecture 8\n\n## Bias\n\nWords.\n");
    study.call(json!({"action": "add_files", "files": [{"path": "lec08.md"}]}));
    study.file("lec08.md", "# Lecture 8\n\n## Variance\n\nOther words.\n");
    std::fs::remove_file(study.e.workspace.join("Old/gone.md")).unwrap();
    index();
    let gone = study.refused(json!({"files": [{"path": "Old/gone.md"}]}));
    assert!(gone.contains("no file"), "{gone}");
    let ignore = study.e.workspace.join(".magnesium/magnesiumignore");
    std::fs::write(ignore, "Old/\n").unwrap();
    index();
    let kept_out = study.refused(json!({"files": [{"path": "Old/kept-out.md"}]}));
    assert!(kept_out.contains("left out of reading"), "{kept_out}");
    study.call(json!({"action": "add_files", "files": [{"path": "lec08"}]}));
    let found = study.on_file("lec08.md");
    assert!(
        found.iter().any(|(.., title)| title == "Variance"),
        "{found:?}"
    );
}

#[test]
fn an_item_can_be_put_in_its_file_later_but_not_given_another_id() {
    let _one = source_test_guard();
    let study = Study::estimators(30, &["task.d1"]);
    study.file("mock.md", "# Mock\n\nFind the MSE.\n");
    study.write(json!({"items": [{"id": "task.d1", "file": "mock.md", "anchor_start": 3}]}));
    let found = study.on_file("mock.md");
    assert!(found.iter().any(|(id, ..)| id == "task.d1"), "{found:?}");
    assert_eq!(study.item("task.d1")["anchor_start"], 3);
    let said = study.refused(json!({"items": [{"id": "task.d1", "ref": "d9"}]}));
    assert!(said.contains("part of the id"), "{said}");
    study.write(json!({"items": [{"id": "task.d1", "ref": "d1"}]}));
}

#[test]
fn no_plan_is_written_or_shown_from_a_record_that_cannot_be_read() {
    let study = Study::estimators(30, &["task.d1", "task.d2"]);
    study.answer("task.d1", &[("outline.bias", "right")]);
    let newer = "UPDATE meta SET value = '999' WHERE key = 'version'";
    v2::record(&study.e).execute_batch(newer).unwrap();
    let before = study.page("plan.md");
    let said = study.refused(json!({"blocks_done": [{"n": 1, "done": "2026-12-01"}]}));
    assert!(said.contains("a newer Magnesium"), "{said}");
    assert_eq!(study.page("plan.md"), before);
    let read = json!({"action": "read", "target": "m"});
    let read = v2::tool_output(&study.e, "map", "course_map", read);
    assert!(!read.status.success(), "{read:?}");
}

#[test]
fn nothing_is_read_or_written_through_a_link_out_of_the_folder() {
    use std::os::unix::fs::symlink;
    let study = Study::estimators(30, &["task.d1"]);
    let control = study.e.workspace.join(".magnesium");
    let outside = study.e.workspace.parent().unwrap().join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::create_dir_all(control.join("backups")).unwrap();
    symlink(&outside, control.join("backups/map")).unwrap();
    let plan = study.e.workspace.join("Study/m/plan.md");
    std::fs::write(&plan, "by hand").unwrap();
    let written = study.write(json!({"facts": {"goal": "pass"}}));
    let warned = text(&written["page_warnings"]);
    assert!(warned.contains("plan.md was not written"), "{written}");
    assert_eq!(study.page("plan.md"), "by hand");
    let pages = study.e.workspace.join("Study");
    std::fs::rename(&pages, study.e.workspace.join("Moved")).unwrap();
    symlink(&outside, &pages).unwrap();
    study.write(json!({"facts": {"goal": "pass well"}}));
    assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0);

    let store = control.join("map.sqlite");
    std::fs::rename(&store, outside.join("map.sqlite")).unwrap();
    symlink(outside.join("map.sqlite"), &store).unwrap();
    study.refused(json!({"facts": {"goal": "a second one"}}));
}

#[test]
fn a_page_the_learner_edited_is_kept_byte_for_byte_before_it_is_written_again() {
    let study = Study::estimators(30, &["task.d1"]);
    let mine = b"my own notes \xff\xfe";
    std::fs::write(study.e.workspace.join("Study/m/plan.md"), mine).unwrap();
    let written = study.write(json!({"facts": {"goal": "an A"}}));
    let warned = text(&written["page_warnings"]);
    assert!(warned.contains("was saved to .magnesium/backups/map/m-plan-"));
    assert!(study.page("plan.md").contains("| Goal | an A |"));
    let backups = study.e.workspace.join(".magnesium/backups/map");
    let kept = std::fs::read_dir(backups).unwrap();
    let kept = kept.map(|entry| std::fs::read(entry.unwrap().path()).unwrap());
    assert_eq!(kept.collect::<Vec<_>>(), [mine]);
    let again = study.write(json!({"facts": {"goal": "an A+"}}));
    assert!(again.get("page_warnings").is_none(), "{again}");
}

#[test]
fn a_refused_write_changes_nothing() {
    let study = Study::estimators(30, &["task.d1"]);
    let before = (study.read(), study.page("map.md"));
    let revision = &before.0["revision"];
    let new = json!({"kind": "idea", "title": "Sufficiency", "ref": "suff"});
    for (request, why) in [
        (
            json!({"base_revision": 0, "items": [new]}),
            "conflict: the map is at revision",
        ),
        (
            json!({"items": [new, {"kind": "form", "title": "no idea"}]}),
            "items[1]: a form needs parent",
        ),
        (
            json!({"items": [new], "links": [{"item": "outline.suff", "uses": ["outline.nope"]}]}),
            "links[0]: no item",
        ),
        (
            json!({"items": [new], "scope": [{"ref": "outline.mse", "state": "cut"}]}),
            "a cut needs reason",
        ),
        (
            json!({"items": [new], "facts": {"hours": 4}}),
            "hours come only from the learner",
        ),
        (
            json!({"items": [new], "facts": {"at": "next Friday"}}),
            "must start with the date",
        ),
        (
            json!({"items": [new], "blocks": [{"title": "B", "tasks": ["task.d1"], "takes": [5, 5]}]}),
            "1 tasks and 2 takes",
        ),
        (
            json!({"items": [new], "forecast": {"slots": [{"title": "MSE", "marks": 5, "sure": "likely", "items": [], "why": "2024"}]}}),
            "name in items what it may ask",
        ),
    ] {
        let said = study.refused(request);
        assert!(said.contains(why), "{said}");
    }
    let after = (study.read(), study.page("map.md"));
    assert_eq!(before, after);
    let written = study.write(json!({"base_revision": revision, "items": [new]}));
    assert_eq!(written["items_added"][0]["id"], "outline.suff", "{written}");
}

#[test]
fn an_answer_stays_with_the_meaning_it_was_given_for() {
    let study = Study::estimators(30, &["task.d1", "task.d2"]);
    study.answer("task.d2", &[("outline.bias", "right")]);
    study.answer("warm-up", &[("outline.consistency", "wrong")]);
    let renamed = json!({"items": [{"id": "outline.bias", "title": "Bias of a coin"}]});
    let said = study.refused(renamed);
    assert!(said.contains("already has answers recorded"), "{said}");

    let still_there = study.refused(json!({"move_items": {"outline.bias": "outline.mse"}}));
    assert!(still_there.contains("still on the map"), "{still_there}");
    let nowhere =
        json!({"remove_items": ["outline.bias"], "move_items": {"outline.bias": "outline.nope"}});
    let said = study.refused(nowhere);
    assert!(
        said.contains("is not on the map after this write"),
        "{said}"
    );

    let gone = study.write(json!({
        "remove_items": ["outline.bias", "outline.consistency"],
        "move_items": {"outline.bias": "outline.mse"}}));
    let told = &gone["removed_with_answers"];
    assert_eq!(each(told, "id"), ["outline.bias", "outline.consistency"]);
    assert_eq!(told[0]["moved_to"], "outline.mse", "{told}");
    assert_eq!(told[1]["left_the_schedule"], true, "{told}");
    assert!(study.item("outline.mse")["record"] != "never asked");

    let renamed = json!({"items": [{"id": "outline.mse", "title": "Median squared error"}]});
    let said = study.refused(renamed);
    assert!(said.contains("already has answers recorded"), "{said}");

    let again = json!({"items": [{"kind": "idea", "title": "Bias in a survey", "ref": "bias"}]});
    let said = study.refused(again);
    assert!(said.contains("its answers stay with it"), "{said}");
}

#[test]
fn answers_under_a_name_the_map_never_had_count_for_the_item_they_are_moved_to() {
    let study = Study::new();
    study.answer("warm-up", &[("estimator-bias", "right")]);
    study.plan_estimators(40, &["task.d1", "task.d2"]);
    study.answer("shifted-mean", &[("outline.consistency", "right")]);
    assert_eq!(study.item("outline.bias")["record"], "never asked");
    let unknown = study.refused(json!({"move_items": {"nobody-used": "outline.bias"}}));
    assert!(unknown.contains("was never on the map and the record has no answers on it"));
    study.write(json!({
        "move_items": {"estimator-bias": "outline.bias", "shifted-mean": "task.d2"}}));
    assert_ne!(study.item("outline.bias")["record"], "never asked");
    let closed = study.write(json!({"blocks_done": [{"n": 1, "done": "2026-12-01"}]}));
    let rolled = &closed["rolled_forward"]["tasks"];
    assert_eq!(each(rolled, "task"), ["task.d1"], "{closed}");
}

#[test]
fn a_cut_names_what_it_takes_out_until_the_learner_agrees_to_it() {
    let _one = source_test_guard();
    let study = Study::estimators(30, &["task.d1", "task.d2"]);
    let words = "Gated units. Text generation.";
    study.file("Materials/lecture-08.txt", words);
    study.file(
        "Materials/lecture-08.md",
        "# Lecture 8\n\n## Gated units\n\nTwo.\n\n## Text generation\n\nOne.\n",
    );
    let written =
        study.write(json!({"scope": [{"ref": "Materials/lecture-08.txt", "state": "in"}]}));
    let warned = text(&written["warnings"]);
    assert!(warned.contains("Materials/lecture-08.md is in scope in its place"));

    let why = "Lecture 8: no past test has asked it";
    let page = "Study/m/plan.md";
    let written = study.write(json!({
        "files": [{"path": page}],
        "scope": [{"ref": page, "state": "cut", "reason": "the generated page"},
                  {"ref": "Materials/lecture-08.md", "state": "cut", "reason": why}]}));
    assert_eq!(written["coverage"]["unconfirmed_cuts"], 1, "{written}");
    let read = study.read();
    let groups = json!([{"reason": why, "cuts": 1,
        "takes_out": ["Materials/lecture-08.md: Gated units; Text generation"]}]);
    assert_eq!(read["cuts_to_agree"]["groups"], groups, "{read}");
    let line = "It takes out: Gated units; Text generation. Not yet agreed with you.";
    assert!(study.page("plan.md").contains(line));
    let opening = study.turn(json!({"message": "talk", "target": "m"}));
    let opening = text(&opening["state"]);
    assert!(opening.contains(&format!("has not agreed to it: {why}")));
    assert!(!opening.contains("the generated page"), "{opening}");

    study.write(json!({"scope": [{"ref": "Materials/lecture-08.md", "state": "confirm"}]}));
    assert!(study.read().get("cuts_to_agree").is_none());
    assert!(
        study
            .page("plan.md")
            .contains(&format!("{why}. Agreed with you."))
    );
    assert!(!study.new_sitting().contains("not agreed"));
}

#[test]
fn every_way_an_idea_is_asked_has_a_task_or_is_named_as_missing() {
    let study = Study::estimators(30, &["task.d1"]);
    let written = study.write(json!({
        "items": [
            {"parent": "outline.bias", "kind": "form", "title": "run backwards", "ref": "back"},
            {"parent": "outline.bias", "kind": "form", "title": "from a table", "ref": "table"},
            {"kind": "bridge", "title": "Bias and consistency together", "ref": "both"},
            {"kind": "exercise", "title": "Bias of the sample maximum", "ref": "x1"},
            {"kind": "task", "title": "Which shift gives this bias", "ref": "d5"}],
        "links": [
            {"item": "bridge.both", "uses": ["outline.bias.table", "outline.consistency"]},
            {"item": "outline.x1", "uses": ["outline.bias"]},
            {"item": "task.d5", "uses": ["outline.bias.back"]}],
        "scope": [{"ref": "outline.x1", "state": "in"}],
        "blocks": [block("Estimators", 30, &["task.d1", "task.d5"])]}));
    let missing = json!(["outline.bias.table", "bridge.both"]);
    assert_eq!(written["forms_with_no_task"], missing, "{written}");
    let read = study.read();
    assert_eq!(read["forms"]["no_task"], missing, "{read}");
    assert_eq!(
        read["forms"]["no_form_link"]["items"],
        json!(["outline.x1"])
    );
    let no_task = each(&read["asked_by_no_planned_task"], "id");
    let named = ["bridge.both", "outline.bias.table", "outline.consistency"];
    assert!(named.iter().all(|id| no_task.contains(id)), "{read}");
    assert_eq!(no_task.len(), named.len(), "{read}");

    study.answer("shift", &[("bridge.both", "right")]);
    let read = study.read();
    assert_eq!(read["forms"]["tried"], 2, "{read}");
    assert!(
        study
            .write(json!({"blocks": [block("B", 9, &["task.d5"])]}))
            .get("forms_with_no_task")
            .is_none()
    );
    let page = study.page("map.md");
    let row = page
        .lines()
        .find(|line| line.contains("- `outline.bias.table` "));
    assert!(
        row.is_some_and(|row| row.contains("Asked: tried")),
        "{page}"
    );
}

#[test]
fn what_a_new_plan_drops_is_named_until_it_is_placed_or_cut() {
    let study = Study::estimators(30, &["task.d1", "task.d2", "task.d4"]);
    study.answer("task.d2", &[("outline.bias", "wrong")]);
    let replanned = study.write(json!({"blocks": [block("Estimators", 20, &["task.d2"])]}));
    assert_eq!(replanned["coverage"]["asked_by_no_planned_task"], 3);
    let dropped = ["outline.variance", "outline.mse", "outline.consistency"];
    assert_eq!(
        each(&study.read()["asked_by_no_planned_task"], "id"),
        dropped
    );

    study.write(json!({
        "blocks": [block("Estimators", 20, &["task.d2", "task.d1"])],
        "scope": [{"ref": "outline.consistency", "state": "cut", "reason": "not asked"}]}));
    let left = study.read()["asked_by_no_planned_task"].clone();
    assert_eq!(left, json!([]));
}

#[test]
fn a_new_plan_that_drops_a_course_question_never_answered_says_so() {
    let study = Study::estimators(30, &["task.d1"]);
    let first = block(
        "Estimators",
        40,
        &["outline.x1", "outline.x2", "outline.q1", "outline.bias.q2"],
    );
    let planned = study.write(json!({
        "items": [
            {"kind": "exercise", "title": "Bias of the maximum", "ref": "x1"},
            {"kind": "exercise", "title": "Bias of the minimum", "ref": "x2"},
            {"kind": "question", "title": "Last year's question 1", "ref": "q1"},
            {"kind": "question", "parent": "outline.bias", "title": "Last year's question 2", "ref": "q2"},
            {"kind": "task", "title": "The minimum again", "ref": "d9"}],
        "links": [{"item": "task.d9", "uses": ["outline.x2"]}],
        "blocks": [first]}));
    assert!(planned.get("warnings").is_none(), "{planned}");
    study.answer("outline.x1", &[("outline.bias", "right")]);
    let blocks = json!([block("Estimators", 20, &["task.d9", "task.d1"])]);
    let dropped = study.write(json!({"blocks": blocks}));
    let warned = text(&dropped["warnings"]);
    assert!(warned.contains("Last year's question 1 (outline.q1)"));
    assert!(warned.contains("Last year's question 2 (outline.bias.q2)"));
    assert!(!warned.contains("outline.x"), "{warned}");
}

#[test]
fn a_block_closed_in_a_new_plan_hands_on_what_was_never_done() {
    let study = Study::estimators(30, &["task.d1", "task.d2"]);
    study.answer("task.d3", &[("outline.variance", "wrong")]);
    let mut done = block("Estimators", 30, &["task.d1", "task.d2", "task.d3"]);
    done["done"] = json!("2026-12-01");
    let blocks = json!([done, block("Consistency", 10, &["task.d4"])]);
    let closed = study.write(json!({"blocks": blocks}));
    let moved = &closed["rolled_forward"]["tasks"];
    assert_eq!(each(moved, "task"), ["task.d1", "task.d2"], "{closed}");
    let schedule = study.read()["schedule"].clone();
    assert_eq!(schedule[0]["tasks"], json!(["task.d3"]), "{schedule}");
    let next = ["task.d1", "task.d2", "task.d4"];
    assert_eq!(schedule[1]["tasks"], json!(next), "{schedule}");

    let blocks = json!([
        block("Estimators", 10, &["task.d3"]),
        block("Consistency", 30, &next)
    ]);
    let again = study.write(json!({"blocks": blocks}));
    assert!(again.get("rolled_forward").is_none(), "{again}");
}

#[test]
fn a_block_that_closes_hands_on_only_what_was_never_done() {
    let study = Study::estimators(30, &["task.d1", "task.d2", "task.d3"]);
    let first = block("Estimators", 30, &["task.d1", "task.d2", "task.d3"]);
    study.write(json!({
        "scope": [{"ref": "task.d3", "state": "cut", "reason": "too long"}],
        "blocks": [first, block("Consistency", 10, &["task.d4"])]}));
    study.answer("task.d2", &[("outline.bias", "wrong")]);
    let closed = study.write(json!({"blocks_done": [{"n": 1, "done": "2026-12-01", "spent": 25}]}));
    let moved = &closed["rolled_forward"]["tasks"];
    assert_eq!(each(moved, "task"), ["task.d1"], "{closed}");
    let schedule = study.read()["schedule"].clone();
    assert_eq!(schedule[0]["tasks"], json!(["task.d2", "task.d3"]));
    assert_eq!(schedule[0]["minutes"], 20, "{schedule}");
    assert_eq!(schedule[1]["tasks"], json!(["task.d1", "task.d4"]));
    assert_eq!(schedule[1]["minutes"], 20, "{schedule}");

    let again = study.write(json!({"blocks": [
        block("estimators", 20, &["task.d2"]), block("Consistency", 30, &["task.d1", "task.d4"])]}));
    assert!(again.get("warnings").is_none(), "{again}");
    let schedule = study.read()["schedule"].clone();
    assert_eq!(schedule[0]["done"], "2026-12-01", "{schedule}");
    assert_eq!(schedule[0]["spent"], 25, "{schedule}");
    let dropped =
        study.write(json!({"blocks": [block("Consistency", 30, &["task.d1", "task.d4"])]}));
    let warned = text(&dropped["warnings"]);
    assert!(
        warned.contains("the block \"estimators\", done 2026-12-01, is not in the new schedule")
    );
}

#[test]
fn a_planned_task_is_skipped_while_everything_it_asks_has_a_later_pass() {
    let study = Study::estimators(40, &["task.d1", "task.d2", "task.d3", "task.d4"]);
    lessons::answered_before(&study.e, "outline.consistency", 9, "right", "pass");
    let all = [
        ("outline.bias", "right"),
        ("outline.variance", "right"),
        ("outline.mse", "right"),
    ];
    let answered = study.answer("task.d1", &all);
    let told = answered["skipped"].as_str().unwrap_or_default();
    assert!(
        told.contains("task.d2") && told.contains("task.d3"),
        "{answered}"
    );
    let skipped = |read: &Value| {
        let tasks = &read["skipped_on_evidence"]["tasks"];
        each(tasks, "task").join(" ")
    };
    assert_eq!(
        skipped(&study.read()),
        "task.d2 task.d3",
        "d4's pass came before the plan"
    );
    let state = study.new_sitting();
    assert!(
        state.contains("new: task.d4 (Is the shrunk mean consistent)"),
        "{state}"
    );

    study.write(json!({"blocks": [
        block("Again", 40, &["task.d2", "task.d3", "task.d4"])]}));
    assert_eq!(
        skipped(&study.read()),
        "task.d2 task.d3",
        "a kept task keeps its time"
    );
    study.answer("one more", &[("outline.variance", "wrong")]);
    assert_eq!(
        skipped(&study.read()),
        "task.d2",
        "a miss brings its task back"
    );
}

fn shares(read: &Value) -> Vec<f64> {
    let rows = read["sections"].as_array().unwrap().iter();
    rows.map(|row| row["share_percent"].as_f64().unwrap())
        .collect()
}

#[test]
fn time_goes_where_the_instructor_puts_the_marks_and_no_section_gets_none() {
    let study = Study::estimators(40, &["task.d1"]);
    assert_eq!(shares(&study.read()), [25.0, 25.0, 25.0, 25.0]);
    study.write(json!({
        "items": [
            {"kind": "exercise", "title": "Bias of the sample maximum", "ref": "x1"},
            {"kind": "question", "title": "Variance of a pooled estimator", "ref": "q1", "marks": 6},
            {"kind": "question", "title": "Bias of a ratio", "ref": "q2", "marks": 2}],
        "links": [
            {"item": "outline.x1", "uses": ["outline.bias"]},
            {"item": "outline.q1", "uses": ["outline.variance"]},
            {"item": "outline.q2", "uses": ["outline.bias"]}],
        "scope": [{"ref": "outline.x1", "state": "in"}]}));
    let read = study.read();
    assert_eq!(shares(&read), [50.0, 33.3, 8.3, 8.3], "{read}");
    assert_eq!(read["sections"][1]["paper_marks"], 6.0, "{read}");
    assert_eq!(read["listed_exercises"]["in_reserve"], 1, "{read}");

    let slot = |title: &str, marks: u32, id: &str| json!({"title": title, "marks": marks, "sure": "certain", "items": [id], "why": "on every paper"});
    study.write(json!({"forecast": {"marks": 20, "slots": [
        slot("Is it consistent", 8, "outline.consistency"),
        slot("Find the MSE", 2, "outline.mse")]}}));
    let read = study.read();
    let forecast = &read["forecast"];
    assert_eq!(forecast["marks"], 20.0, "{read}");
    assert_eq!(forecast["slots_with_no_task"], json!(["Is it consistent"]));
    assert_eq!(read["sections"][3]["expected_marks"], 7.2, "{read}");
    let shares = shares(&read);
    assert!(shares[3] > shares[0] && shares[2] > 8.3, "{shares:?}");
    let covers = "That covers 10 of the paper's 20 marks.";
    assert!(study.page("plan.md").contains(covers));
}

#[test]
fn a_question_on_a_bridge_gives_its_marks_to_each_idea_the_bridge_joins() {
    let study = Study::estimators(40, &["task.d1"]);
    study.write(json!({
        "items": [
            {"kind": "bridge", "title": "Bias and variance together", "ref": "both"},
            {"kind": "question", "title": "Last year's question 1", "ref": "q1", "marks": 6}],
        "links": [
            {"item": "bridge.both", "uses": ["outline.bias", "outline.variance"]},
            {"item": "outline.q1", "uses": ["bridge.both"]}]}));
    let read = study.read();
    let marks = [0, 1, 2].map(|at| read["sections"][at]["paper_marks"].as_f64().unwrap());
    assert_eq!(marks, [3.0, 3.0, 0.0], "{read}");

    study.write(json!({
        "items": [
            {"kind": "exercise", "title": "Homework 2", "ref": "x1"},
            {"kind": "question", "title": "Homework 2, changed", "ref": "q2", "marks": 4}],
        "links": [
            {"item": "outline.x1", "uses": ["outline.mse"]},
            {"item": "outline.q2", "uses": ["outline.x1"]}]}));
    let read = study.read();
    assert_eq!(read["sections"][2]["paper_marks"], 4.0, "{read}");
}

#[test]
fn parts_set_from_a_question_stand_on_its_page_and_add_nothing_to_its_sections_share() {
    let _one = source_test_guard();
    let study = Study::estimators(40, &["task.d1"]);
    let path = "Materials/list.md";
    study.file(
        path,
        "# List\n\n## Exercise 1\n\n(a) Find the bias.\n(b) Is it consistent?\n\n## Exercise 2\n\nFind the variance.\n",
    );
    study.call(json!({"action": "add_files", "files": [{"path": path}]}));
    let found = study.on_file(path);
    let (one, two) = (id_of(&found, "Exercise 1"), id_of(&found, "Exercise 2"));
    study.write(json!({
        "scope": [{"ref": path, "state": "in"}],
        "items": [
            {"kind": "question", "title": "Last year's question 1", "ref": "q1", "marks": 4},
            {"kind": "question", "title": "Last year's question 2", "ref": "q2", "marks": 6}],
        "links": [
            {"item": one, "uses": ["outline.bias"]},
            {"item": two, "uses": ["outline.variance"]},
            {"item": "outline.q1", "uses": ["outline.bias"]},
            {"item": "outline.q2", "uses": ["outline.variance"]}]}));
    let whole = shares(&study.read());
    let part = format!("{one}.b");
    study.write(json!({
        "items": [
            {"parent": one, "kind": "exercise", "title": "Exercise 1, part (b)", "ref": "b"},
            {"parent": "outline.q2", "kind": "question", "title": "Last year's question 2, part (a)", "ref": "a", "marks": 3}],
        "links": [
            {"item": part, "uses": ["outline.bias"]},
            {"item": "outline.q2.a", "uses": ["outline.variance"]}]}));
    assert_eq!(shares(&study.read()), whole);
    study.write(json!({
        "items": [
            {"parent": "outline.q1", "kind": "question", "title": "Last year's question 1, part (a)", "ref": "a"},
            {"parent": "outline.q1.a", "kind": "question", "title": "Last year's question 1, part (a)(i)", "ref": "i", "marks": 2}],
        "links": [{"item": "outline.q1.a.i", "uses": ["outline.bias"]}]}));
    assert_eq!(shares(&study.read()), whole);
    let page = study.item(&one)["anchor_start"].clone();
    assert!(page.is_number(), "{page}");
    assert_eq!(study.item(&part)["anchor_start"], page);
}

#[test]
fn a_plan_is_held_to_the_time_the_learner_has() {
    let study = Study::estimators(800, &["task.d1", "task.d2", "task.d3"]);
    let check = study.read()["time_check"].clone();
    assert_eq!(
        check["hours_minutes"], 720,
        "twelve hours is the most assumed"
    );
    assert_eq!(check["over_by_minutes"], 80, "{check}");
    study.write(json!({
        "facts": {"hours": 2, "hours_said": "two hours"},
        "items": [{"kind": "question", "title": "Last year's question 3", "ref": "q3"}],
        "blocks": [{"title": "All", "tasks": ["task.d1", "outline.q3"], "takes": [15, 30], "minutes": 40}]}));
    let read = study.read();
    let check = &read["time_check"];
    assert_eq!(check["planned_minutes"], 68, "{check}");
    assert_eq!(check["spare_minutes"], 52, "{check}");
    assert_eq!(check["blocks_short"][0]["needs_about"], 68, "{check}");
    let no_words = &read["tasks_with_no_words"]["tasks"];
    assert_eq!(each(no_words, "task"), ["outline.q3"], "{read}");
}

#[test]
fn the_date_a_test_had_is_kept_with_the_time_it_changed() {
    let study = Study::estimators(30, &["task.d1"]);
    study.turn(json!({"message": "talk", "target": "m"}));
    assert!(study.read().get("earlier_values").is_none());
    study.write(json!({"facts": {"at": "2999-01-09 09:00"}}));
    let (was, now) = ("2999-01-02 09:00", "2999-01-09 09:00");
    assert_eq!(study.read()["earlier_values"][0]["was"], was);
    let page = study.page("map.md");
    assert!(page.contains("on 2999-01-09 (Wed) 09:00: "), "{page}");
    assert!(page.contains(" days from "), "{page}");

    let search = json!({"action": "search", "words": "midterm second January"});
    let found = v2::tool(&study.e, lessons::THREAD, "record", search);
    let changed = &found["changed_since_the_oldest_hit"][0];
    assert_eq!(
        (&changed["was"], &changed["now"]),
        (&json!(was), &json!(now))
    );
}

fn past_twice_its_minutes() -> Study {
    let study = Study::estimators(10, &["task.d1", "task.d2", "task.d3", "task.d4"]);
    study.turn(
        json!({"message": "talk", "target": "m", "reply": {"explained": [], "task":
        {"ref": "task.d1", "items": ["outline.variance"], "posed": "as_source"}}}),
    );
    let later = (25 * 60_000).to_string();
    std::fs::write(study.e.root.join("ahead"), later).unwrap();
    study.turn(json!({"message": "talk"}));
    study
}

fn closes_the_task() -> Value {
    json!({"message": "answer", "reply": {"explained": []}, "answers": [{
        "items": [{"item": "outline.variance", "mark": "right"}], "help": "hint", "source": "closed"}]})
}

#[test]
fn a_long_block_is_planned_again_once_and_never_in_the_middle_of_a_task() {
    let study = past_twice_its_minutes();
    let asked = json!({"message": "question", "reply": {"explained": [{"item": "outline.variance", "form": ""}]}});
    let stuck = study.turn_in("window", asked);
    assert!(stuck.get("planning").is_none(), "a task is open: {stuck}");
    let closed = study.turn_in("window", closes_the_task());
    assert_eq!(closed["planning"]["by"], "runtime", "{closed}");
    let brief = closed["planning"]["brief"].as_str().unwrap();
    let why = "block 1, Estimators, was planned for 10 minutes and has taken about 25";
    assert!(brief.contains(why), "{brief}");
    let again = study.turn_in("window", json!({"message": "talk"}));
    assert!(again.get("planning").is_none(), "once a sitting: {again}");

    let terminal = past_twice_its_minutes();
    let closed = terminal.turn(closes_the_task());
    assert!(closed.get("planning").is_none(), "{closed}");
    let ended = terminal.turn(json!({"message": "talk", "end_sitting": true}));
    let note = ended["planning"]["note"].as_str().unwrap();
    assert!(note.contains("Start the magnesium:planner agent"), "{note}");
}

#[test]
fn a_plan_written_during_a_lesson_reaches_its_next_turn_once() {
    let study = Study::estimators(30, &["task.d1", "task.d2"]);
    let first = study.turn(json!({"message": "talk", "target": "m"}));
    assert!(first.get("plan_written").is_none(), "{first}");
    study.write(json!({"blocks": [block("Estimators", 20, &["task.d3", "task.d1"])]}));
    let next = study.turn(
        json!({"message": "talk", "reply": {"explained": [], "task": {
        "ref": "task.d3", "items": ["outline.variance"], "posed": "as_source"}}}),
    );
    let told = next["plan_written"].as_str().unwrap_or_default();
    assert!(told.contains("Next in line: new task.d1"), "{next}");
    let after = study.turn(json!({"message": "talk"}));
    assert!(after.get("plan_written").is_none(), "{after}");
}

#[test]
fn a_cut_made_in_the_turn_that_hears_of_a_new_plan_changes_what_is_next() {
    let study = Study::estimators(30, &["task.d1", "task.d2"]);
    study.turn(json!({"message": "talk", "target": "m"}));
    study.write(json!({"blocks": [block("Estimators", 20, &["task.d2", "task.d3"])]}));
    let cut = json!([{"item": "outline.bias", "choice": "cut"}]);
    let next = study.turn(json!({"message": "talk", "leave": cut}));
    let told = next["plan_written"].as_str().unwrap_or_default();
    assert!(told.contains("Next in line: new task.d3"), "{next}");
}

#[test]
fn a_lesson_goes_on_beside_a_map_this_version_cannot_read_and_leaves_it_as_it_is() {
    for unreadable in [
        "UPDATE map SET document = json_remove(document, '$.targets[0].forecast')",
        "UPDATE map SET document = '{\"another\": \"shape\"}'",
        "DROP TABLE map",
    ] {
        let study = Study::estimators(30, &["task.d1"]);
        let map = study.e.control("map.sqlite");
        let conn = rusqlite::Connection::open(&map).unwrap();
        conn.execute_batch(&format!("{unreadable}; PRAGMA wal_checkpoint(TRUNCATE);"))
            .unwrap();
        drop(conn);
        let before = std::fs::read(&map).unwrap();
        let warned = v2::context(&v2::prompt(&study.e, lessons::THREAD, None, "x = 3"));
        assert!(
            warned.contains("course map cannot be read by this Magnesium"),
            "{unreadable}: {warned}"
        );
        let answer = json!({"message": "answer", "answers": [{"items": [{"item": "task.d1", "mark": "right"}], "help": "none", "posed": "as_source"}]});
        let told = v2::tool(&study.e, lessons::THREAD, "turn", answer).to_string();
        assert!(told.contains("course map cannot be read"), "{told}");
        let kept = v2::rows(&study.e, "SELECT mark FROM marks WHERE item = 'task.d1'");
        assert_eq!(kept, [["right"]], "{unreadable}");
        assert_eq!(std::fs::read(&map).unwrap(), before);
    }
}
