use std::path::PathBuf;

use chrono::NaiveDate;
use serde_json::json;

use super::facts::{Evidence, Map, Record, reach_of};
use super::request::CourseMapRequest;
use super::store::MapStore;
use super::write::{Source, apply, insert_sections};
use crate::retrieval::SectionFact;

struct Folder {
    root: PathBuf,
}

impl Folder {
    fn new(files: &[&str]) -> Self {
        let root = std::env::temp_dir().join(crate::ids::new_id("map-test").unwrap());
        for file in files {
            let path = root.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, "x").unwrap();
        }
        Self { root }
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn request(value: serde_json::Value) -> CourseMapRequest {
    serde_json::from_value(value).unwrap()
}

fn write(
    store: &mut MapStore,
    folder: &Folder,
    value: serde_json::Value,
) -> Result<serde_json::Value, String> {
    write_at(store, folder, 1, value)
}

fn write_at(
    store: &mut MapStore,
    folder: &Folder,
    now_ms: i64,
    value: serde_json::Value,
) -> Result<serde_json::Value, String> {
    write_knowing(store, folder, now_ms, &Default::default(), value)
}

fn write_knowing(
    store: &mut MapStore,
    folder: &Folder,
    now_ms: i64,
    marks: &crate::record::PlanEvidence,
    value: serde_json::Value,
) -> Result<serde_json::Value, String> {
    let index = folder.root.join(".magnesium/index/none.sqlite");
    let source = Source {
        root: &folder.root,
        index: &index,
        now_ms,
        marks: marks.clone(),
    };
    let tx = store.write()?;
    let (report, revision) = apply(&tx, &source, &request(value))?;
    tx.commit().unwrap();
    Ok(report.to_json(revision))
}

fn section(heading: &str, start: u32, end: u32) -> SectionFact {
    SectionFact {
        heading: heading.into(),
        start,
        end,
    }
}

fn day() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 11, 18).unwrap()
}

fn course() -> (MapStore, Folder) {
    let folder = Folder::new(&[
        "Materials/lecture-08.html",
        "Materials/week8-list.png",
        "Materials/old-test.pdf",
    ]);
    let mut store = MapStore::in_memory().unwrap();
    {
        let tx = store.write().unwrap();
        tx.execute(
            "INSERT INTO files(code, path, readable, added_ms) VALUES ('lec08', 'Materials/lecture-08.html', 1, 1)",
            [],
        )
        .unwrap();
        insert_sections(
            &tx,
            "lec08",
            None,
            &[
                section(
                    "Lecture 8 > Language models > RNN for language modelling",
                    10,
                    40,
                ),
                section("Lecture 8 > Language models > Teacher forcing", 41, 60),
                section("Lecture 8 > LSTM > LSTM Math", 61, 90),
                section("Lecture 8 > Text generation", 91, 120),
            ],
            1,
        )
        .unwrap();
        tx.commit().unwrap();
    }
    (store, folder)
}

#[test]
fn sections_from_heading_paths_nest_under_their_parents_and_drop_a_shared_title() {
    let (store, _folder) = course();
    let map = Map::load(&store.conn).unwrap();
    let rows = map
        .items
        .iter()
        .map(|i| {
            (
                i.id.as_str(),
                i.parent.as_deref(),
                i.title.as_str(),
                i.start,
                i.end,
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        rows,
        vec![
            ("lec08.1", None, "Language models", Some(10), Some(60)),
            (
                "lec08.2",
                Some("lec08.1"),
                "RNN for language modelling",
                Some(10),
                Some(40)
            ),
            (
                "lec08.3",
                Some("lec08.1"),
                "Teacher forcing",
                Some(41),
                Some(60)
            ),
            ("lec08.4", None, "LSTM", Some(61), Some(90)),
            ("lec08.5", Some("lec08.4"), "LSTM Math", Some(61), Some(90)),
            ("lec08.6", None, "Text generation", Some(91), Some(120)),
        ]
    );
}

#[test]
fn items_read_by_eye_take_the_file_code_and_their_ref() {
    let (mut store, folder) = course();
    let report = write(
        &mut store,
        &folder,
        json!({"action": "write", "items": [
            {"file": "Materials/week8-list.png", "kind": "exercise", "title": "the maximum of two uniforms", "ref": "6.63"},
            {"file": "Materials/week8-list.png", "kind": "exercise", "title": "Exercise 6.72"},
            {"parent": "lec08.5", "kind": "idea", "title": "Forget gate keeps or clears the cell"}
        ]}),
    )
    .unwrap();
    assert_eq!(
        report["items_added"],
        json!([
            {"id": "week8-list.6.63", "title": "the maximum of two uniforms"},
            {"id": "week8-list.1", "title": "Exercise 6.72"},
            {"id": "lec08.5.1", "title": "Forget gate keeps or clears the cell"},
        ])
    );
    assert_eq!(report["files_added"][0]["code"], "week8-list");
    let map = Map::load(&store.conn).unwrap();
    assert_eq!(
        map.title("week8-list.6.63"),
        "Exercise 6.63: the maximum of two uniforms"
    );
    assert_eq!(map.title("week8-list.1"), "Exercise 6.72");
    let after_math = map.items.iter().position(|i| i.id == "lec08.5.1").unwrap();
    assert_eq!(map.items[after_math - 1].id, "lec08.5");
    assert_eq!(map.items[after_math + 1].id, "lec08.6");
    let again = write(
        &mut store,
        &folder,
        json!({"action": "write", "items": [{"file": "week8-list", "kind": "exercise", "title": "Again", "ref": "6.63"}]}),
    );
    assert!(again.unwrap_err().contains("already on the map"));
}

#[test]
fn scope_keeps_the_instructors_order_and_a_cut_needs_its_reason() {
    let (mut store, folder) = course();
    write(
        &mut store,
        &folder,
        json!({"action": "write", "target": "midterm-2",
               "items": [{"file": "Materials/week8-list.png", "kind": "exercise", "title": "Exercise 1", "ref": "1"}],
               "facts": {"label": "Midterm 2", "at": "2026-11-20 16:00"},
               "scope": [{"ref": "week8-list", "state": "in"}, {"ref": "lec08", "state": "in"}]}),
    )
    .unwrap();
    let missing = write(
        &mut store,
        &folder,
        json!({"action": "write", "target": "midterm-2", "scope": [{"ref": "lec08.4", "state": "cut"}]}),
    );
    assert!(missing.unwrap_err().contains("reason"));
    write(
        &mut store,
        &folder,
        json!({"action": "write", "target": "midterm-2", "scope": [{"ref": "lec08.4", "state": "cut", "reason": "the LSTM gates, not on this test"}]}),
    )
    .unwrap();
    let map = Map::load(&store.conn).unwrap();
    let scoped = map.in_scope("midterm-2");
    assert_eq!(
        scoped.items,
        vec!["week8-list.1", "lec08.1", "lec08.2", "lec08.3", "lec08.6"]
    );
    assert_eq!(scoped.cut, vec!["lec08.4", "lec08.5"]);
    assert!(!scoped.cuts[0].confirmed);
    write(
        &mut store,
        &folder,
        json!({"action": "write", "target": "midterm-2", "scope": [{"ref": "lec08.4", "state": "confirm"}]}),
    )
    .unwrap();
    assert!(Map::load(&store.conn).unwrap().in_scope("midterm-2").cuts[0].confirmed);
}

#[test]
fn an_item_is_asked_by_the_plan_only_through_a_task_or_a_carrier() {
    let (mut store, folder) = course();
    write(
        &mut store,
        &folder,
        json!({"action": "write", "target": "midterm-2",
               "items": [
                   {"kind": "task", "title": "Write a sampling loop", "ref": "d1"},
                   {"parent": "lec08.2", "kind": "idea", "title": "the recurrence", "ref": "step"},
                   {"parent": "lec08.3", "kind": "idea", "title": "forced inputs", "ref": "force"},
                   {"parent": "lec08.5", "kind": "idea", "title": "the forget gate", "ref": "gate"}],
               "links": [{"item": "task.d1", "uses": ["lec08.6", "lec08.2.step"]}],
               "scope": [{"ref": "lec08", "state": "in"}],
               "blocks": [{"title": "Language models", "sections": ["lec08.1"], "tasks": ["task.d1"], "minutes": 30, "opens_with": "test"}],
               "carried": [{"idea": "lec08.3.force", "by": "task.d1"}]}),
    )
    .unwrap();
    let map = Map::load(&store.conn).unwrap();
    let plan = super::facts::planned(&map, "midterm-2", &Default::default());
    let unasked = map
        .in_scope("midterm-2")
        .items
        .into_iter()
        .filter(|id| map.counted(id) && !plan.asked(id))
        .collect::<Vec<_>>();
    assert_eq!(unasked, vec!["lec08.5.gate"]);
    let bad = write(
        &mut store,
        &folder,
        json!({"action": "write", "target": "midterm-2", "blocks": [{"title": "x", "tasks": ["task.d9"]}]}),
    );
    assert!(bad.unwrap_err().contains("task.d9"));
    write(
        &mut store,
        &folder,
        json!({"action": "write", "remove_items": ["task.d1"]}),
    )
    .unwrap();
    let map = Map::load(&store.conn).unwrap();
    assert!(map.blocks["midterm-2"][0].tasks.is_empty());
    assert!(!map.carried.contains_key("midterm-2"));
}

#[test]
fn reach_counts_used_items_by_their_record_and_passes_nothing_along_a_link() {
    let (mut store, folder) = course();
    write(
        &mut store,
        &folder,
        json!({"action": "write", "links": [
            {"item": "lec08.6", "uses": ["lec08.2", "lec08.3", "lec08.5"]},
            {"item": "lec08.3", "uses": ["lec08.2"]}
        ]}),
    )
    .unwrap();
    let map = Map::load(&store.conn).unwrap();
    let mut evidence = Evidence::default();
    evidence.by_label.insert(
        "lec08.2".into(),
        Record {
            asked: 2,
            passes: 1,
        },
    );
    evidence.by_label.insert(
        "lec08.6".into(),
        Record {
            asked: 1,
            passes: 1,
        },
    );
    evidence.due.insert("lec08.3".into());
    let reach = reach_of(&map, &evidence, "lec08.6");
    assert_eq!(reach["uses"], 3);
    assert_eq!(reach["never_asked"], 2);
    assert_eq!(reach["no_blank_page_pass"], 2);
    assert_eq!(reach["due"], 1);
    assert_eq!(reach_of(&map, &evidence, "lec08.3")["never_asked"], 0);
    assert_eq!(evidence.phrase("lec08.5"), "never asked");
    assert_eq!(evidence.phrase("lec08.3"), "never asked; due");
}

#[test]
fn the_plan_page_keeps_the_rows_the_digest_and_the_window_read() {
    let (mut store, folder) = course();
    write(
        &mut store,
        &folder,
        json!({"action": "write", "target": "midterm-2",
               "facts": {"label": "Midterm 2", "at": "2026-11-20 16:00", "length_minutes": 50, "hours": 6, "hours_said": "six hours this week",
                         "sessions": ["If it is Monday to Friday at 08:00, then I work the next block at my desk.", "If I miss a morning, then I work it after dinner."]},
               "items": [{"parent": "lec08.5", "kind": "idea", "title": "the forget gate", "ref": "gate"}],
               "scope": [{"ref": "lec08", "state": "in"}],
               "blocks": [{"title": "Language models", "sections": ["lec08.1"], "minutes": 30}]}),
    )
    .unwrap();
    let map = Map::load(&store.conn).unwrap();
    let target = map.target("midterm-2").unwrap();
    let page = super::render::plan_page(&map, &Evidence::default(), target, day());
    assert!(page.contains("| When | 2026-11-20 (Fri) 16:00 |"));
    assert!(page.contains("| 1 | Language models |"));
    assert!(
        page.contains(
            "- If it is Monday to Friday at 08:00, then I work the next block at my desk."
        )
    );
    assert!(
        page.contains(
            "| `lec08.5.gate` | the forget gate | `lec08.4` LSTM | no task yet | never asked |"
        ),
        "{page}"
    );
}

#[test]
fn a_hand_edit_of_a_page_is_kept_as_a_backup_before_it_is_replaced() {
    let folder = Folder::new(&[]);
    std::fs::create_dir_all(folder.root.join(".magnesium")).unwrap();
    let workspace = crate::workspace::Workspace::discover(&folder.root)
        .unwrap()
        .unwrap();
    let store = MapStore::open(&workspace).unwrap();
    let first = super::write_page(&workspace, &store, "t", "plan.md", "one\n").unwrap();
    assert_eq!(
        (first.page.as_str(), first.backup),
        ("Study/t/plan.md", None)
    );
    std::fs::write(folder.root.join("Study/t/plan.md"), "edited by hand\n").unwrap();
    let second = super::write_page(&workspace, &store, "t", "plan.md", "two\n").unwrap();
    assert!(
        second
            .backup
            .unwrap()
            .starts_with(".magnesium/backups/map/t-plan-")
    );
    assert_eq!(
        std::fs::read_to_string(folder.root.join("Study/t/plan.md")).unwrap(),
        "two\n"
    );
    let backups = std::fs::read_dir(folder.root.join(".magnesium/backups/map"))
        .unwrap()
        .map(|e| std::fs::read_to_string(e.unwrap().path()).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(backups, vec!["edited by hand\n"]);
}

#[test]
fn file_codes_keep_the_first_and_last_words_of_a_long_name() {
    for (path, code) in [
        (
            "Materials/Week09/Exercises/optional-exercises-w08.html",
            "optional-w08",
        ),
        ("Materials/lecture-08.html", "lecture-08"),
        (
            "Materials/Week09/Readings/exploding-vanishing-gradients-L07b.pdf",
            "exploding-l07b",
        ),
        (
            "Materials/Lecture Slides/week1-suggested.png",
            "week1-suggested",
        ),
        (
            "Materials/course101w18-test2-lec0101-V2.pdf",
            "course101w18-v2",
        ),
    ] {
        assert_eq!(super::write::code_from_path(path), code, "{path}");
    }
}

#[test]
fn a_symlinked_store_is_refused() {
    let folder = Folder::new(&[]);
    std::fs::create_dir_all(folder.root.join(".magnesium")).unwrap();
    let elsewhere = folder.root.join("elsewhere.sqlite");
    std::fs::write(&elsewhere, b"").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&elsewhere, folder.root.join(".magnesium/map.sqlite")).unwrap();
    let workspace = crate::workspace::Workspace::discover(&folder.root)
        .unwrap()
        .unwrap();
    #[cfg(unix)]
    assert!(MapStore::open(&workspace).is_err());
}

fn workspace_folder(files: &[&str]) -> Folder {
    let folder = Folder::new(files);
    std::fs::create_dir_all(folder.root.join(".magnesium")).unwrap();
    folder
}

#[test]
fn a_write_that_commits_reports_a_page_it_could_not_write_and_a_retry_adds_nothing_twice() {
    let folder = workspace_folder(&[]);
    std::fs::create_dir_all(folder.root.join("Study/t/plan.md")).unwrap();
    let first = super::handle(
        &folder.root,
        request(json!({"action": "write", "target": "t", "facts": {"label": "T"}, "items": [{"kind": "task", "title": "one", "ref": "a"}]})),
    )
    .unwrap();
    assert!(
        first["page_warnings"][0]
            .as_str()
            .unwrap()
            .contains("Study/t/plan.md"),
        "{first}"
    );
    let again = super::handle(
        &folder.root,
        request(
            json!({"action": "write", "target": "t", "items": [{"kind": "task", "title": "one", "ref": "a"}]}),
        ),
    );
    assert!(again.unwrap_err().contains("already on the map"));
}

#[test]
fn a_removed_id_is_never_given_to_a_new_item() {
    let (mut store, folder) = course();
    write(
        &mut store,
        &folder,
        json!({"action": "write", "items": [
        {"kind": "task", "title": "one"}, {"kind": "task", "title": "two"}]}),
    )
    .unwrap();
    write(
        &mut store,
        &folder,
        json!({"action": "write", "remove_items": ["task.2"]}),
    )
    .unwrap();
    let added = write(
        &mut store,
        &folder,
        json!({"action": "write", "items": [{"kind": "task", "title": "three"}]}),
    )
    .unwrap();
    assert_eq!(added["items_added"][0]["id"], "task.3");
    let refused = write(
        &mut store,
        &folder,
        json!({"action": "write", "items": [{"kind": "task", "title": "x", "ref": "2"}]}),
    );
    assert!(refused.unwrap_err().contains("removed"));
    write(
        &mut store,
        &folder,
        json!({"action": "write", "remove_items": ["lec08.4"]}),
    )
    .unwrap();
    let section = write(
        &mut store,
        &folder,
        json!({"action": "write", "items": [{"file": "lec08", "kind": "section", "title": "new"}]}),
    )
    .unwrap();
    assert_eq!(section["items_added"][0]["id"], "lec08.7");
}

#[test]
fn removing_an_item_takes_the_cut_rows_of_the_items_inside_it() {
    let (mut store, folder) = course();
    write(&mut store, &folder, json!({"action": "write", "target": "m",
        "scope": [{"ref": "lec08", "state": "in"}, {"ref": "lec08.3", "state": "cut", "reason": "teacher forcing, not on this test"}]}))
    .unwrap();
    write(
        &mut store,
        &folder,
        json!({"action": "write", "remove_items": ["lec08.1"]}),
    )
    .unwrap();
    let map = Map::load(&store.conn).unwrap();
    assert!(map.in_scope("m").cuts.is_empty());
}

#[test]
fn only_what_can_be_asked_is_counted_and_a_section_keeps_its_place_and_its_share() {
    let (mut store, folder) = course();
    write(
        &mut store,
        &folder,
        json!({"action": "write", "target": "m", "scope": [{"ref": "lec08", "state": "in"}],
        "items": [
            {"parent": "lec08.6", "kind": "idea", "title": "sampling", "ref": "sample"},
            {"parent": "lec08.6", "kind": "task", "title": "sample a sequence"},
            {"parent": "lec08.6.sample", "kind": "exercise", "title": "sample by hand", "ref": "e1"}]}),
    )
    .unwrap();
    let map = Map::load(&store.conn).unwrap();
    let counted = map
        .in_scope("m")
        .items
        .into_iter()
        .filter(|id| map.counted(id))
        .collect::<Vec<_>>();
    assert_eq!(
        counted,
        vec!["lec08.6.sample", "lec08.6.sample.e1"],
        "an idea that holds an exercise is still asked itself"
    );
    let counts = super::target_counts(&map, &Evidence::default(), "m");
    assert_eq!(counts["items"], 2, "{counts}");
    assert_eq!(counts["never_asked"], 2, "{counts}");
    assert_eq!(
        shares(&store)
            .into_iter()
            .map(|(id, ..)| id)
            .collect::<Vec<_>>(),
        vec!["lec08.1", "lec08.4", "lec08.6"]
    );
    let page =
        super::render::plan_page(&map, &Evidence::default(), map.target("m").unwrap(), day());
    assert!(
        page.contains("| Coverage | 2 items in scope; 2 never asked;"),
        "{page}"
    );
}

#[test]
fn an_empty_schedule_writes_no_block_row() {
    let (mut store, folder) = course();
    write(
        &mut store,
        &folder,
        json!({"action": "write", "target": "m", "facts": {"label": "M"}}),
    )
    .unwrap();
    let map = Map::load(&store.conn).unwrap();
    let page =
        super::render::plan_page(&map, &Evidence::default(), map.target("m").unwrap(), day());
    let blocks = page
        .split("## Blocks")
        .nth(1)
        .unwrap()
        .split("\n## ")
        .next()
        .unwrap();
    assert_eq!(
        blocks
            .lines()
            .filter(|l| l.starts_with("| ") && !l.starts_with("| #"))
            .count(),
        0,
        "{blocks}"
    );
}

#[test]
fn an_idea_counts_as_carried_only_when_its_carrier_is_in_the_schedule() {
    let (mut store, folder) = course();
    write(
        &mut store,
        &folder,
        json!({"action": "write", "target": "m", "scope": [{"ref": "lec08", "state": "in"}],
        "items": [{"kind": "task", "title": "a", "ref": "a"}],
        "carried": [{"idea": "lec08.2", "by": "task.a"}]}),
    )
    .unwrap();
    let map = Map::load(&store.conn).unwrap();
    assert!(!super::facts::planned(&map, "m", &Default::default()).asked("lec08.2"));
    write(
        &mut store,
        &folder,
        json!({"action": "write", "target": "m", "blocks": [{"title": "b", "tasks": ["task.a"]}]}),
    )
    .unwrap();
    let map = Map::load(&store.conn).unwrap();
    assert!(super::facts::planned(&map, "m", &Default::default()).asked("lec08.2"));
}

#[test]
fn a_heading_repeated_later_in_a_file_is_a_new_item_with_its_own_span() {
    let (store, _folder) = course();
    let mut store = store;
    let tx = store.write().unwrap();
    tx.execute(
        "INSERT INTO files(code, path, readable, added_ms) VALUES ('s', 'Materials/s.pdf', 1, 1)",
        [],
    )
    .unwrap();
    insert_sections(
        &tx,
        "s",
        None,
        &[
            section("Intro", 1, 2),
            section("Example", 3, 3),
            section("Bayes", 4, 10),
            section("Example", 11, 11),
            section("MLE", 12, 30),
            section("Example", 31, 31),
        ],
        1,
    )
    .unwrap();
    tx.commit().unwrap();
    let map = Map::load(&store.conn).unwrap();
    let examples = map
        .items
        .iter()
        .filter(|i| i.title == "Example")
        .map(|i| (i.start, i.end))
        .collect::<Vec<_>>();
    assert_eq!(
        examples,
        vec![
            (Some(3), Some(3)),
            (Some(11), Some(11)),
            (Some(31), Some(31))
        ]
    );
}

#[test]
fn a_child_of_an_item_with_no_file_comes_right_after_its_parent() {
    let (mut store, folder) = course();
    let items = (1..=10)
        .map(|n| json!({"kind": "idea", "title": format!("idea {n}")}))
        .collect::<Vec<_>>();
    write(
        &mut store,
        &folder,
        json!({"action": "write", "items": items}),
    )
    .unwrap();
    write(&mut store, &folder, json!({"action": "write", "items": [{"parent": "outline.9", "kind": "idea", "title": "inside 9"}]})).unwrap();
    let map = Map::load(&store.conn).unwrap();
    let order = map
        .items
        .iter()
        .filter(|i| i.file.is_none())
        .map(|i| i.id.as_str())
        .collect::<Vec<_>>();
    let at = order.iter().position(|id| *id == "outline.9").unwrap();
    assert_eq!(
        &order[at..at + 3],
        &["outline.9", "outline.9.1", "outline.10"]
    );
}

#[test]
fn a_whole_file_cut_counts_as_cut() {
    let (mut store, folder) = course();
    write(
        &mut store,
        &folder,
        json!({"action": "write", "target": "m", "scope": [
        {"ref": "Materials/week8-list.png", "state": "in"},
        {"ref": "lec08", "state": "cut", "reason": "lecture 8, after this test"}],
        "items": [
            {"parent": "lec08.2", "kind": "idea", "title": "the recurrence"},
            {"parent": "lec08.5", "kind": "idea", "title": "the forget gate"}]}),
    )
    .unwrap();
    let map = Map::load(&store.conn).unwrap();
    let cut = map
        .in_scope("m")
        .cut
        .into_iter()
        .filter(|id| map.counted(id))
        .count();
    assert_eq!(cut, 2);
}

#[test]
fn cuts_made_for_one_reason_are_read_as_one_row() {
    let (mut store, folder) = course();
    write(
        &mut store,
        &folder,
        json!({"action": "write", "target": "m", "scope": [
        {"ref": "Materials/week8-list.png", "state": "in"},
        {"ref": "lec08.2", "state": "cut", "reason": "after this test"},
        {"ref": "lec08.5", "state": "cut", "reason": "after this test"},
        {"ref": "lec08.6", "state": "cut", "reason": "the learner set it aside", "confirmed": true}]}),
    )
    .unwrap();
    let map = Map::load(&store.conn).unwrap();
    let scoped = map.in_scope("m");
    assert_eq!(
        json!(super::cuts_by_reason(&scoped)),
        json!([
            {"reason": "after this test", "agreed": false, "cuts": 2, "refs": ["lec08.2", "lec08.5"]},
            {"reason": "the learner set it aside", "agreed": true, "cuts": 1, "refs": ["lec08.6"]}
        ])
    );
    assert_eq!(super::every_cut(&map, &scoped).len(), 3);
}

#[test]
fn reach_counts_what_a_section_and_the_items_inside_it_use_from_elsewhere() {
    let (mut store, folder) = course();
    write(
        &mut store,
        &folder,
        json!({"action": "write", "links": [
        {"item": "lec08.6", "uses": ["lec08.5"]},
        {"item": "lec08.3", "uses": ["lec08.2", "lec08.5"]}]}),
    )
    .unwrap();
    let map = Map::load(&store.conn).unwrap();
    let reach = reach_of(&map, &Evidence::default(), "lec08.1");
    assert_eq!(
        (reach["inside"].as_u64(), reach["uses"].as_u64()),
        (Some(2), Some(1))
    );
}

#[cfg(unix)]
#[test]
fn a_backup_is_never_written_through_a_symlinked_backups_folder() {
    let folder = workspace_folder(&[]);
    let outside = std::env::temp_dir().join(crate::ids::new_id("map-outside").unwrap());
    std::fs::create_dir_all(&outside).unwrap();
    std::os::unix::fs::symlink(&outside, folder.root.join(".magnesium/backups")).unwrap();
    let workspace = crate::workspace::Workspace::discover(&folder.root)
        .unwrap()
        .unwrap();
    let store = MapStore::open(&workspace).unwrap();
    super::write_page(&workspace, &store, "t", "plan.md", "one\n").unwrap();
    std::fs::write(folder.root.join("Study/t/plan.md"), "edited\n").unwrap();
    assert!(super::write_page(&workspace, &store, "t", "plan.md", "two\n").is_err());
    assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0);
    let _ = std::fs::remove_dir_all(outside);
}

#[test]
fn a_page_that_is_not_utf8_is_backed_up_byte_for_byte_before_it_is_replaced() {
    let folder = workspace_folder(&[]);
    let workspace = crate::workspace::Workspace::discover(&folder.root)
        .unwrap()
        .unwrap();
    let store = MapStore::open(&workspace).unwrap();
    std::fs::create_dir_all(folder.root.join("Study/t")).unwrap();
    let odd = vec![0xff, 0xfe, b'p', b'l', b'a', b'n'];
    std::fs::write(folder.root.join("Study/t/plan.md"), &odd).unwrap();
    let written = super::write_page(&workspace, &store, "t", "plan.md", "new\n").unwrap();
    let backup = folder.root.join(written.backup.unwrap());
    assert_eq!(std::fs::read(backup).unwrap(), odd);
}

#[test]
fn the_first_write_for_a_target_keeps_a_hand_kept_plans_title_date_and_sessions() {
    let folder = workspace_folder(&[]);
    std::fs::create_dir_all(folder.root.join("Study/midterm-1")).unwrap();
    std::fs::write(
        folder.root.join("Study/midterm-1/plan.md"),
        "# Midterm 1: study plan\n\n## 1. Facts\n\n| Item | Value |\n|---|---|\n| Target | Midterm 1 |\n| When | 2999-01-02 (Sat) 09:00 |\n\n## 7. Sessions\n\n- If it is Monday at 08:00, then I work at my desk.\n- If I miss it, then I work after dinner.\n",
    )
    .unwrap();
    let value = super::handle(
        &folder.root,
        request(json!({"action": "write", "target": "midterm-1", "items": [{"kind": "idea", "title": "x"}]})),
    )
    .unwrap();
    assert_eq!(
        value["carried_from_hand_plan"]["carried"],
        json!(["its title", "the test date", "its session lines"]),
        "{value}"
    );
    assert!(
        value["page_warnings"]
            .to_string()
            .contains("saved to .magnesium/backups/map/"),
        "{value}"
    );
    let page = std::fs::read_to_string(folder.root.join("Study/midterm-1/plan.md")).unwrap();
    assert!(page.contains("| When | 2999-01-02 (Wed) |"), "{page}");
    assert!(
        page.contains("- If it is Monday at 08:00, then I work at my desk."),
        "{page}"
    );
}

#[test]
fn a_new_schedule_keeps_the_done_marks_of_blocks_it_still_has() {
    let (mut store, folder) = course();
    write(&mut store, &folder, json!({"action": "write", "target": "m", "items": [{"kind": "task", "title": "a", "ref": "a"}],
        "blocks": [{"title": "Language models", "tasks": ["task.a"]}, {"title": "LSTM"}]}))
    .unwrap();
    write(&mut store, &folder, json!({"action": "write", "target": "m", "blocks_done": [{"n": 1, "done": "2026-11-20", "spent": 35}]})).unwrap();
    let report = write(
        &mut store,
        &folder,
        json!({"action": "write", "target": "m",
        "blocks": [{"title": "LSTM"}, {"title": "language models", "tasks": ["task.a"]}]}),
    )
    .unwrap();
    assert!(report.get("warnings").is_none(), "{report}");
    let map = Map::load(&store.conn).unwrap();
    let blocks = &map.blocks["m"];
    assert_eq!(
        (blocks[1].done.as_deref(), blocks[1].spent),
        (Some("2026-11-20"), Some(35))
    );
    assert_eq!(blocks[0].done, None);
}

#[test]
fn a_write_made_on_an_older_revision_is_refused() {
    let (mut store, folder) = course();
    let first = write(
        &mut store,
        &folder,
        json!({"action": "write", "target": "m", "facts": {"label": "M"}}),
    )
    .unwrap();
    let revision = first["revision"].as_i64().unwrap();
    write(
        &mut store,
        &folder,
        json!({"action": "write", "target": "m", "base_revision": revision, "facts": {"hours": 4, "hours_said": "four hours"}}),
    )
    .unwrap();
    let stale = write(
        &mut store,
        &folder,
        json!({"action": "write", "target": "m", "base_revision": revision, "blocks": []}),
    );
    assert!(stale.unwrap_err().starts_with("conflict"));
}

#[test]
fn an_extracted_section_keeps_its_files_heading_as_its_title() {
    let (mut store, folder) = course();
    let refused = write(
        &mut store,
        &folder,
        json!({"action": "write", "items": [{"id": "lec08.6", "title": "Sampling"}]}),
    );
    assert!(refused.unwrap_err().contains("heading"));
    write(
        &mut store,
        &folder,
        json!({"action": "write", "items": [{"kind": "idea", "title": "first words", "ref": "w"}]}),
    )
    .unwrap();
    write(
        &mut store,
        &folder,
        json!({"action": "write", "items": [{"id": "outline.w", "title": "better words"}]}),
    )
    .unwrap();
}

#[test]
fn a_changed_file_keeps_its_section_ids_and_adds_new_headings() {
    let (mut store, _folder) = course();
    let tx = store.write().unwrap();
    let mut earlier = super::write::extracted_paths_for_test(&tx, "lec08");
    let before = earlier.clone();
    let (made, kept) = super::write::sync_sections_for_test(
        &tx,
        "lec08",
        &[
            section(
                "Lecture 8 > Language models > RNN for language modelling",
                10,
                40,
            ),
            section("Lecture 8 > Language models > Teacher forcing", 41, 60),
            section("Lecture 8 > GRU", 61, 70),
            section("Lecture 8 > Text generation", 91, 120),
        ],
        &mut earlier,
    );
    tx.commit().unwrap();
    assert_eq!(made, 1);
    assert!(
        kept.contains(&"lec08.6".to_owned()) && kept.contains(&"lec08.3".to_owned()),
        "{kept:?} {before:?}"
    );
    let map = Map::load(&store.conn).unwrap();
    assert_eq!(map.item("lec08.7").unwrap().title, "GRU");
    let order = map
        .items
        .iter()
        .filter(|i| i.file.as_deref() == Some("lec08"))
        .map(|i| i.id.as_str())
        .collect::<Vec<_>>();
    assert_eq!(
        order,
        vec![
            "lec08.1", "lec08.2", "lec08.3", "lec08.7", "lec08.6", "lec08.4", "lec08.5"
        ]
    );
}

#[test]
fn a_file_left_out_for_privacy_is_not_put_on_the_map_even_by_path() {
    let folder = workspace_folder(&["Materials/api-token.txt", "Materials/notes.md"]);
    let mut store = MapStore::in_memory().unwrap();
    let refused = write(
        &mut store,
        &folder,
        json!({"action": "write", "files": [{"path": "Materials/api-token.txt"}]}),
    );
    assert!(refused.unwrap_err().contains("privacy"));
    write(
        &mut store,
        &folder,
        json!({"action": "write", "files": [{"path": "Materials/notes.md"}]}),
    )
    .unwrap();
}

#[test]
fn the_learners_pace_is_the_median_gap_between_marked_answers() {
    let mut evidence = Evidence::default();
    assert_eq!(evidence.pace(), None);
    let minute = 60_000;
    evidence.answered_at = vec![
        0,
        4 * minute,
        10 * minute,
        16 * minute,
        30 * minute,
        37 * minute,
        500 * minute,
    ];
    assert_eq!(evidence.pace(), Some((6.0, 5)));
}

#[test]
fn an_items_knowledge_type_is_kept_and_counted_until_every_item_has_one() {
    let (mut store, folder) = course();
    let first = write(&mut store, &folder, json!({"action": "write", "target": "m", "scope": [{"ref": "lec08", "state": "in"}],
        "items": [{"id": "lec08.5", "knowledge_type": "causal"}, {"id": "lec08.6", "knowledge_type": "skill"}]}))
    .unwrap();
    assert_eq!(first["items_changed"], 2);
    let map = Map::load(&store.conn).unwrap();
    assert_eq!(
        map.item("lec08.5").unwrap().knowledge_type.as_deref(),
        Some("causal")
    );
    let page = super::render::map_page(&map, &Evidence::default(), map.target("m").unwrap(), day());
    assert!(page.contains("`lec08.5` LSTM Math (causal)"), "{page}");
    let bad = serde_json::from_value::<CourseMapRequest>(
        json!({"action": "write", "items": [{"id": "lec08.2", "knowledge_type": "vibe"}]}),
    );
    assert!(bad.is_err());
}

#[test]
fn a_cut_names_the_headings_it_takes_out() {
    let (mut store, folder) = course();
    write(
        &mut store,
        &folder,
        json!({"action": "write", "target": "m",
            "scope": [{"ref": "lec08", "state": "cut", "reason": "no time for lecture 8"}]}),
    )
    .unwrap();
    let map = Map::load(&store.conn).unwrap();
    assert_eq!(
        map.takes_out("lec08"),
        vec!["Language models", "LSTM", "Text generation"]
    );
    let language = map
        .items
        .iter()
        .find(|i| i.title == "Language models")
        .unwrap()
        .id
        .clone();
    assert_eq!(
        map.takes_out(&language),
        vec![
            "Language models",
            "RNN for language modelling",
            "Teacher forcing"
        ]
    );
    let page =
        super::render::plan_page(&map, &Evidence::default(), map.target("m").unwrap(), day());
    assert!(
        page.contains("It takes out: Language models; LSTM; Text generation."),
        "{page}"
    );
}

#[test]
fn a_block_with_more_tasks_than_its_minutes_allow_is_named() {
    let (mut store, folder) = course();
    let tasks = (1..=6)
        .map(|n| json!({"kind": "task", "title": format!("drill {n}"), "ref": format!("d{n}")}))
        .collect::<Vec<_>>();
    write(
        &mut store,
        &folder,
        json!({"action": "write", "target": "m", "items": tasks,
            "blocks": [
                {"title": "Packed", "tasks": ["task.d1", "task.d2", "task.d3", "task.d4", "task.d5", "task.d6"], "minutes": 30},
                {"title": "Room", "tasks": ["task.d1", "task.d2"], "minutes": 25}]}),
    )
    .unwrap();
    let map = Map::load(&store.conn).unwrap();
    let (per_task, short) = super::short_blocks(&map, &Evidence::default(), "m");
    assert_eq!(per_task, 10.7);
    assert_eq!(short.len(), 1, "{short:?}");
    assert_eq!(short[0]["title"], "Packed");
    assert_eq!(short[0]["needs_about"], 64);
}

#[test]
fn hours_with_no_words_from_the_learner_are_refused() {
    let mut store = MapStore::in_memory().unwrap();
    let source = Source {
        root: std::path::Path::new("/nowhere"),
        index: std::path::Path::new("/nowhere/index.sqlite"),
        now_ms: 0,
        marks: Default::default(),
    };
    let request: CourseMapRequest = serde_json::from_value(json!({
        "action": "write", "target": "m",
        "facts": {"label": "Midterm", "at": "2999-01-02 09:00", "hours": 6}
    }))
    .unwrap();
    let tx = store.write().unwrap();
    let Err(refused) = apply(&tx, &source, &request) else {
        panic!("hours with no words were written");
    };
    assert!(refused.contains("hours_said"), "{refused}");
}

#[test]
fn a_file_read_by_eye_beside_the_scope_is_named_until_it_is_in_or_cut_once_read() {
    let folder = workspace_folder(&[
        "Slides/lecture-08.md",
        "Slides/notes.md",
        "Slides/week8-list.png",
        "Slides/week9-list.png",
        "Slides/board.heic",
        "Slides/talk.mp4",
        "Tutorials/week1-list.png",
    ]);
    std::fs::write(folder.root.join("Slides/talk.mp4"), b"\0\0\0\x20ftypmp42").unwrap();
    std::fs::write(
        folder.root.join("Slides/lecture-08.md"),
        "# Recurrent networks\n\n## Gates\n\nbody\n",
    )
    .unwrap();
    let index = crate::workspace::source_index_path(&folder.root);
    std::fs::create_dir_all(index.parent().unwrap()).unwrap();
    drop(
        crate::retrieval::initialize_index(
            &index,
            std::time::Duration::from_secs(5),
            &crate::retrieval::OperationCancellation::none(),
        )
        .unwrap(),
    );
    crate::retrieval::catch_up::index_folder(&folder.root, std::time::Duration::from_secs(60))
        .unwrap();
    let map = |value: serde_json::Value| super::handle(&folder.root, request(value)).unwrap();
    let listed = |key: &str| {
        let read = map(json!({"action": "read", "target": "m"}));
        read[key]["files"]
            .as_array()
            .map(|files| {
                files
                    .iter()
                    .map(|f| f.as_str().unwrap().to_owned())
                    .collect()
            })
            .unwrap_or_else(Vec::<String>::new)
    };
    let beside = || listed("beside_scope");
    map(json!({"action": "write", "target": "m",
        "facts": {"label": "Midterm"},
        "files": [{"path": "Slides/lecture-08.md"}, {"path": "Slides/week8-list.png"}],
        "items": [{"file": "Slides/week8-list.png", "kind": "exercise", "title": "gate values", "ref": "1", "parent": "lecture-08.2"}]}));
    map(json!({"action": "write", "target": "m",
        "scope": [{"ref": "lecture-08.2", "state": "in"}]}));
    assert_eq!(
        beside(),
        vec![
            "Slides/board.heic",
            "Slides/notes.md",
            "Slides/week9-list.png"
        ]
    );
    map(json!({"action": "write", "target": "m",
        "files": [{"path": "Slides/week9-list.png"}]}));
    assert_eq!(
        beside(),
        vec![
            "Slides/board.heic",
            "Slides/notes.md",
            "Slides/week9-list.png"
        ]
    );
    map(json!({"action": "write", "target": "m",
        "files": [{"path": "Slides/board.heic"}, {"path": "Slides/notes.md"}],
        "scope": [{"ref": "lecture-08.2", "state": "in"},
                  {"ref": "week9-list", "state": "in"},
                  {"ref": "board", "state": "cut", "reason": "a photo of the week 1 board: test 1 material"},
                  {"ref": "notes", "state": "cut", "reason": "the learner's own notes on week 1"}]}));
    assert_eq!(beside(), Vec::<String>::new());
    assert_eq!(listed("cut_unread"), vec!["Slides/board.heic"]);
    map(json!({"action": "write", "target": "m",
        "items": [{"file": "Slides/board.heic", "kind": "exercise", "title": "inverse transform of a uniform", "ref": "b1"}]}));
    let read = map(json!({"action": "read", "target": "m"}));
    assert!(
        read.get("beside_scope").is_none() && read.get("cut_unread").is_none(),
        "{read}"
    );

    for name in ["drills.md", "drills-key.md", "notes.md"] {
        std::fs::write(
            folder.root.join("Study/m").join(name),
            "# Drills\n\n## Drill 1\n\nTake one step by hand.\n",
        )
        .unwrap();
    }
    crate::retrieval::catch_up::index_folder(&folder.root, std::time::Duration::from_secs(60))
        .unwrap();
    map(
        json!({"action": "write", "target": "m", "files": [{"path": "Study/m/drills.md"}],
        "scope": [{"ref": "Study/m/drills.md", "state": "in"}]}),
    );
    assert!(folder.root.join("Study/m/plan.md").is_file());
    assert_eq!(
        beside(),
        vec!["Study/m/notes.md"],
        "the plan's own pages and its key are never files left out of the scope"
    );
}

fn shares(store: &MapStore) -> Vec<(String, u32, usize, f64, f64)> {
    let map = Map::load(&store.conn).unwrap();
    super::facts::weights(&map, "m")
        .into_iter()
        .map(|w| (w.id, w.material, w.listed, w.paper_marks, w.share))
        .collect()
}

fn listed_course() -> (MapStore, Folder) {
    let (mut store, folder) = course();
    write(&mut store, &folder, json!({"action": "write", "target": "m",
        "items": [
            {"file": "Materials/week8-list.png", "kind": "exercise", "title": "sample a sentence", "ref": "1"},
            {"file": "Materials/week8-list.png", "kind": "exercise", "title": "gate values", "ref": "2"},
            {"file": "Materials/week8-list.png", "kind": "exercise", "title": "forced inputs", "ref": "3"}],
        "links": [
            {"item": "week8-list.1", "uses": ["lec08.6"]},
            {"item": "week8-list.2", "uses": ["lec08.5"]},
            {"item": "week8-list.3", "uses": ["lec08.3", "lec08.6"]}],
        "scope": [{"ref": "lec08", "state": "in"}, {"ref": "week8-list", "state": "in"}]}))
    .unwrap();
    (store, folder)
}

#[test]
fn a_sections_share_is_a_floor_plus_the_listed_exercises_that_use_it() {
    let (store, _folder) = listed_course();
    assert_eq!(
        shares(&store),
        vec![
            ("lec08.1".to_owned(), 3, 1, 0.0, 27.8),
            ("lec08.4".to_owned(), 2, 1, 0.0, 27.8),
            ("lec08.6".to_owned(), 1, 2, 0.0, 44.4),
        ]
    );
}

#[test]
fn an_exercise_nobody_put_in_scope_still_weighs_on_what_it_asks_until_it_is_cut() {
    let (mut store, folder) = course();
    write(&mut store, &folder, json!({"action": "write", "target": "m",
        "items": [{"file": "Materials/week8-list.png", "kind": "exercise", "title": "gate values", "ref": "2"}],
        "links": [{"item": "week8-list.2", "uses": ["lec08.5"]}],
        "scope": [{"ref": "lec08", "state": "in"}]}))
    .unwrap();
    let listed = |store: &MapStore| {
        shares(store)
            .into_iter()
            .map(|(id, _, listed, ..)| (id, listed))
            .collect::<Vec<_>>()
    };
    assert_eq!(listed(&store)[1], ("lec08.4".to_owned(), 1));
    write(
        &mut store,
        &folder,
        json!({"action": "write", "target": "m", "scope": [
            {"ref": "week8-list.2", "state": "cut", "reason": "not on this test"}]}),
    )
    .unwrap();
    assert_eq!(listed(&store)[1], ("lec08.4".to_owned(), 0));
}

#[test]
fn an_exercise_that_also_needs_a_later_tests_material_weighs_on_that_test_alone() {
    let (mut store, folder) = course();
    write(&mut store, &folder, json!({"action": "write", "target": "m",
        "items": [
            {"file": "Materials/week8-list.png", "kind": "exercise", "title": "gate values", "ref": "1"},
            {"file": "Materials/week8-list.png", "kind": "exercise", "title": "a gated sampler", "ref": "2"}],
        "links": [
            {"item": "week8-list.1", "uses": ["lec08.5"]},
            {"item": "week8-list.2", "uses": ["lec08.5", "lec08.6"]}],
        "scope": [{"ref": "lec08.4", "state": "in"}]}))
    .unwrap();
    let listed = |store: &MapStore| shares(store)[0].2;
    assert_eq!(listed(&store), 2);
    write(
        &mut store,
        &folder,
        json!({"action": "write", "target": "final", "scope": [{"ref": "lec08", "state": "in"}]}),
    )
    .unwrap();
    assert_eq!(listed(&store), 1);
}

fn forecast(sure: &str) -> serde_json::Value {
    json!({"action": "write", "target": "m", "forecast": {
        "habits": ["Four of the last five questions were homework with a new constant"],
        "slots": [
            {"title": "Trace a cell through its gates", "marks": 30, "sure": sure, "items": ["lec08.5"], "why": "On both earlier papers"},
            {"title": "Say what a gate forgets", "marks": 10, "sure": sure, "items": ["lec08.6"], "why": "Exercise left open on the slides"}]}})
}

#[test]
fn a_forecast_moves_the_shares_as_far_as_it_is_sure() {
    let (mut store, folder) = course();
    write(
        &mut store,
        &folder,
        json!({"action": "write", "target": "m", "scope": [{"ref": "lec08", "state": "in"}]}),
    )
    .unwrap();
    let share = |store: &MapStore| {
        super::facts::weights(&Map::load(&store.conn).unwrap(), "m")
            .into_iter()
            .map(|w| w.share)
            .collect::<Vec<_>>()
    };
    let before = share(&store);
    write(&mut store, &folder, forecast("possible")).unwrap();
    let possible = share(&store);
    write(&mut store, &folder, forecast("certain")).unwrap();
    let certain = share(&store);
    assert!(before[0] > possible[0] && possible[0] > certain[0]);
    assert!(before[1] < possible[1] && possible[1] < certain[1]);
    assert!(certain[1] > certain[2] && certain[2] > certain[0]);
    assert!(certain[0] >= 11.1, "no section falls to zero: {certain:?}");
    let slots = super::facts::slots(&Map::load(&store.conn).unwrap(), "m");
    assert_eq!(slots.len(), 2);
    let mut ordered = forecast("certain");
    ordered["forecast"]["slots"][0]["items"] = json!(["lec08.4", "lec08.3", "lec08.2"]);
    write(&mut store, &folder, ordered).unwrap();
    let ranked = super::facts::slots(&Map::load(&store.conn).unwrap(), "m");
    let likely = |item: &str| ranked[0].asks[item];
    assert_eq!(
        [likely("lec08.4"), likely("lec08.3"), likely("lec08.2")],
        [1.5, 1.0, 0.5]
    );
    assert!((slots[0].share - 67.5).abs() < 0.01, "{slots:?}");
    write(
        &mut store,
        &folder,
        json!({"action": "write", "target": "m", "forecast": {}}),
    )
    .unwrap();
    assert_eq!(share(&store), before, "an empty forecast takes it back");
}

#[test]
fn the_plan_shows_the_forecast_and_the_planner_is_told_what_no_task_reaches() {
    let (mut store, folder) = planned_course(100, &["task.d1"]);
    let told = |store: &MapStore| {
        let map = Map::load(&store.conn).unwrap();
        let mut target = map.target("m").unwrap().clone();
        target.at = Some("2026-12-20 18:00".into());
        super::forecast_value(&map, &Evidence::default(), &target).unwrap()
    };
    assert!(
        told(&store)["note"]
            .as_str()
            .unwrap()
            .contains("No predicted paper yet")
    );
    let used = Map::load(&store.conn).unwrap().uses["task.d1"][0].clone();
    let mut request = forecast("likely");
    request["forecast"]["slots"][0]["items"] = json!([used]);
    request["forecast"]["slots"][1]["items"] = json!(["lec08.4"]);
    write(&mut store, &folder, request).unwrap();
    let value = told(&store);
    assert_eq!(value["marks"], 40.0);
    assert_eq!(
        value["slots_with_no_task"],
        json!(["Say what a gate forgets"])
    );
    let map = Map::load(&store.conn).unwrap();
    let page =
        super::render::plan_page(&map, &Evidence::default(), map.target("m").unwrap(), day());
    for shown in [
        "## The test to expect",
        "a prediction",
        "| Trace a cell through its gates | 30 | likely | On both earlier papers |",
        "- Four of the last five questions were homework with a new constant",
    ] {
        assert!(
            page.to_lowercase().contains(&shown.to_lowercase()),
            "{shown}: {page}"
        );
    }
    write(
        &mut store,
        &folder,
        json!({"action": "write", "target": "m", "scope": [
            {"ref": "lec08.4", "state": "cut", "reason": "not on this test"}]}),
    )
    .unwrap();
    assert_eq!(
        told(&store)["slots_with_nothing_in_scope"],
        json!(["Say what a gate forgets"])
    );
}

#[test]
fn a_forecast_of_part_of_the_paper_weighs_only_the_marks_it_covers() {
    let (mut store, folder) = course();
    write(
        &mut store,
        &folder,
        json!({"action": "write", "target": "m", "scope": [{"ref": "lec08", "state": "in"}]}),
    )
    .unwrap();
    let read = |store: &MapStore| {
        let map = Map::load(&store.conn).unwrap();
        (
            super::facts::weights(&map, "m"),
            super::facts::slots(&map, "m"),
        )
    };
    let (before, _) = read(&store);
    write(&mut store, &folder, forecast("certain")).unwrap();
    let (whole, slots) = read(&store);
    assert!((slots[0].share - 67.5).abs() < 0.01, "{slots:?}");
    let mut part = forecast("certain");
    part["forecast"]["marks"] = json!(100);
    write(&mut store, &folder, part).unwrap();
    let (covered, slots) = read(&store);
    assert!((slots[0].share - 27.0).abs() < 0.01, "{slots:?}");
    assert!(
        before[1].share < covered[1].share && covered[1].share < whole[1].share,
        "{before:?} {covered:?} {whole:?}"
    );
    write(&mut store, &folder, forecast("certain")).unwrap();
    write(
        &mut store,
        &folder,
        json!({"action": "write", "target": "m", "scope": [
            {"ref": "lec08.5", "state": "cut", "reason": "not on this test"}]}),
    )
    .unwrap();
    let (_, slots) = read(&store);
    assert_eq!(slots.len(), 1);
    assert!(
        (slots[0].share - 22.5).abs() < 0.01,
        "ten of forty marks, though the other thirty now ask nothing in scope: {slots:?}"
    );
}

#[test]
fn what_a_forecast_already_counts_is_not_counted_again_in_its_topic() {
    let (mut store, folder) = course();
    write(
        &mut store,
        &folder,
        json!({"action": "write", "target": "m", "scope": [{"ref": "lec08", "state": "in"}]}),
    )
    .unwrap();
    let weights = |store: &MapStore| super::facts::weights(&Map::load(&store.conn).unwrap(), "m");
    for row in weights(&store) {
        assert!((row.beyond - row.share).abs() < f64::EPSILON, "{row:?}");
    }
    let before = weights(&store)[1].share;
    write(&mut store, &folder, forecast("certain")).unwrap();
    let gates = &weights(&store)[1];
    assert!(
        gates.beyond < before && before < gates.share,
        "{before} {gates:?}"
    );
    let map = Map::load(&store.conn).unwrap();
    let target = &super::view_of(&map).targets[0];
    assert!((target.beyond_forecast["lec08.5"] - gates.beyond).abs() < f64::EPSILON);
}

#[test]
fn a_slot_that_asks_nothing_in_scope_is_named_and_a_past_question_that_asks_a_form_in_scope_is_not()
{
    let (mut store, folder) = course();
    let written = write(
        &mut store,
        &folder,
        json!({"action": "write", "target": "m",
        "items": [
            {"file": "Materials/old-test.pdf", "kind": "question", "title": "trace a gate", "ref": "1"},
            {"file": "Materials/old-test.pdf", "kind": "question", "title": "something else", "ref": "2"}],
        "links": [{"item": "old-test.1", "uses": ["lec08.5"]}],
        "scope": [{"ref": "lec08", "state": "in"}]}),
    );
    written.unwrap();
    let mut request = forecast("likely");
    request["forecast"]["slots"][0]["items"] = json!(["old-test.1"]);
    request["forecast"]["slots"][1]["items"] = json!(["old-test.2"]);
    write(&mut store, &folder, request).unwrap();
    let map = Map::load(&store.conn).unwrap();
    let value =
        super::forecast_value(&map, &Evidence::default(), map.target("m").unwrap()).unwrap();
    assert_eq!(
        value["slots_with_nothing_in_scope"],
        json!(["Say what a gate forgets"])
    );
}

#[test]
fn an_item_that_moves_takes_its_place_in_the_forecast_with_it() {
    let (mut store, folder) = course();
    write(&mut store, &folder, json!({"action": "write", "target": "m",
        "items": [{"parent": "lec08.5", "kind": "idea", "title": "What a gate keeps", "ref": "old"}, {"parent": "lec08.5", "kind": "idea", "title": "What a gate lets through", "ref": "new"}],
        "scope": [{"ref": "lec08", "state": "in"}]}))
    .unwrap();
    let mut request = forecast("likely");
    request["forecast"]["slots"][0]["items"] = json!(["lec08.5.old", "lec08.5.new", "lec08.6"]);
    write(&mut store, &folder, request).unwrap();
    write(
        &mut store,
        &folder,
        json!({"action": "write", "remove_items": ["lec08.5.old"], "move_items": {"lec08.5.old": "lec08.5.new"}}),
    )
    .unwrap();
    let map = Map::load(&store.conn).unwrap();
    assert_eq!(
        map.target("m").unwrap().forecast.slots[0].items,
        ["lec08.5.new", "lec08.6"]
    );
}

#[test]
fn a_forecast_needs_evidence_marks_and_something_the_lesson_can_set() {
    let (mut store, folder) = course();
    let mut slot = |change: serde_json::Value| {
        let mut row = json!({"title": "Trace a cell", "marks": 5, "sure": "likely", "items": ["lec08.5"], "why": "Both papers"});
        for (key, value) in change.as_object().unwrap() {
            row[key] = value.clone();
        }
        write(
            &mut store,
            &folder,
            json!({"action": "write", "target": "m", "facts": {"label": "M"}, "forecast": {"slots": [row]}}),
        )
        .map(drop)
        .unwrap_err()
    };
    assert!(slot(json!({"why": " "})).contains("evidence"));
    assert!(slot(json!({"marks": 0})).contains("above zero"));
    assert!(slot(json!({"items": []})).contains("what it may ask"));
    assert!(slot(json!({"items": ["lec08.99"]})).contains("lec08.99"));
}

#[test]
fn a_sections_share_falls_back_to_its_headings_only_when_nothing_else_is_on_the_map() {
    let (mut store, folder) = course();
    write(
        &mut store,
        &folder,
        json!({"action": "write", "target": "m", "scope": [{"ref": "lec08", "state": "in"}]}),
    )
    .unwrap();
    assert_eq!(
        shares(&store),
        vec![
            ("lec08.1".to_owned(), 3, 0, 0.0, 44.4),
            ("lec08.4".to_owned(), 2, 0, 0.0, 33.3),
            ("lec08.6".to_owned(), 1, 0, 0.0, 22.2),
        ]
    );
    let map = Map::load(&store.conn).unwrap();
    let basis = super::facts::share_basis(&super::facts::weights(&map, "m"));
    assert!(basis.contains("no listed exercise"), "{basis}");
}

#[test]
fn a_past_papers_marks_follow_its_uses_and_its_trace_and_leave_no_section_at_zero() {
    let (mut store, folder) = course();
    write(&mut store, &folder, json!({"action": "write", "target": "m",
        "items": [{"file": "Materials/old-test.pdf", "kind": "question", "title": "gate arithmetic", "ref": "1", "marks": 6}],
        "links": [{"item": "old-test.1", "uses": ["lec08.5"]}],
        "scope": [{"ref": "lec08", "state": "in"}]}))
    .unwrap();
    assert_eq!(
        shares(&store),
        vec![
            ("lec08.1".to_owned(), 3, 0, 0.0, 11.1),
            ("lec08.4".to_owned(), 2, 0, 6.0, 77.8),
            ("lec08.6".to_owned(), 1, 0, 0.0, 11.1),
        ]
    );

    let (mut store, folder) = listed_course();
    write(&mut store, &folder, json!({"action": "write", "target": "m",
        "items": [
            {"file": "Materials/old-test.pdf", "kind": "question", "title": "gate arithmetic", "ref": "1", "marks": 6},
            {"file": "Materials/old-test.pdf", "kind": "question", "title": "sample a new sentence", "ref": "2", "marks": 4},
            {"file": "Materials/old-test.pdf", "kind": "question", "title": "generate with a forced start", "ref": "3", "marks": 2},
            {"file": "Materials/old-test.pdf", "kind": "question", "title": "bonus", "ref": "4"}],
        "links": [
            {"item": "old-test.1", "uses": ["lec08.5"]},
            {"item": "old-test.3", "uses": ["lec08.2", "lec08.6"]},
            {"item": "old-test.4", "uses": ["lec08.2"]}],
        "traces": [{"question": "old-test.2", "source": "week8-list.1", "changed": "a new sentence"}]}))
    .unwrap();
    assert_eq!(
        shares(&store),
        vec![
            ("lec08.1".to_owned(), 3, 1, 1.0, 22.2),
            ("lec08.4".to_owned(), 2, 1, 6.0, 36.1),
            ("lec08.6".to_owned(), 1, 2, 5.0, 41.7),
        ]
    );
}

#[test]
fn once_ideas_are_mapped_a_heading_that_asks_nothing_takes_no_share_from_what_is_asked() {
    let (mut store, folder) = course();
    write(&mut store, &folder, json!({"action": "write", "target": "m",
        "items": [{"file": "lec08", "kind": "idea", "title": "what a gate does", "ref": "gate", "parent": "lec08.4"}],
        "scope": [{"ref": "lec08", "state": "in"}]}))
    .unwrap();
    let found = shares(&store);
    let share = |id: &str| found.iter().find(|row| row.0 == id).unwrap().4;
    assert!(share("lec08.4") > share("lec08.1"), "{found:?}");
    assert!(share("lec08.4") > 100.0 / 3.0, "{found:?}");
}

#[test]
fn marks_are_kept_on_a_question_and_refused_on_anything_else() {
    let (mut store, folder) = course();
    write(&mut store, &folder, json!({"action": "write",
        "items": [{"file": "Materials/old-test.pdf", "kind": "question", "title": "gate arithmetic", "ref": "1", "marks": 6}]}))
    .unwrap();
    let map = Map::load(&store.conn).unwrap();
    assert_eq!(map.item("old-test.1").unwrap().marks, Some(6.0));
    write(
        &mut store,
        &folder,
        json!({"action": "write", "items": [{"id": "old-test.1", "marks": 8}]}),
    )
    .unwrap();
    let map = Map::load(&store.conn).unwrap();
    assert_eq!(map.item("old-test.1").unwrap().marks, Some(8.0));
    let on_an_exercise = write(
        &mut store,
        &folder,
        json!({"action": "write",
        "items": [{"file": "Materials/week8-list.png", "kind": "exercise", "title": "gate values", "ref": "2", "marks": 3}]}),
    );
    assert!(
        on_an_exercise.unwrap_err().contains("kind question"),
        "marks on a listed exercise are refused"
    );
    let below_zero = write(
        &mut store,
        &folder,
        json!({"action": "write",
        "items": [{"file": "Materials/old-test.pdf", "kind": "question", "title": "q", "ref": "2", "marks": -1}]}),
    );
    assert!(below_zero.unwrap_err().contains("zero or more"));
}

#[test]
fn a_listed_exercise_no_block_sets_is_in_reserve_once_it_uses_an_idea_in_scope() {
    let (mut store, folder) = course();
    write(&mut store, &folder, json!({"action": "write", "target": "m",
        "items": [
            {"file": "Materials/week8-list.png", "kind": "exercise", "title": "sample a sentence", "ref": "1"},
            {"file": "Materials/week8-list.png", "kind": "exercise", "title": "gate values", "ref": "2"},
            {"file": "Materials/week8-list.png", "kind": "exercise", "title": "forced inputs", "ref": "3"},
            {"file": "Materials/week8-list.png", "kind": "exercise", "title": "a topic no heading names", "ref": "4"},
            {"file": "Materials/week8-list.png", "kind": "exercise", "title": "more gate values", "ref": "5"},
            {"kind": "task", "title": "drill one", "ref": "d1"}],
        "links": [
            {"item": "week8-list.1", "uses": ["lec08.6"]},
            {"item": "week8-list.2", "uses": ["lec08.5"]},
            {"item": "week8-list.3", "uses": ["lec08.3"]},
            {"item": "week8-list.5", "uses": ["week8-list.2"]},
            {"item": "task.d1", "uses": ["lec08.5", "lec08.3"]}],
        "scope": [{"ref": "lec08", "state": "in"}, {"ref": "week8-list", "state": "in"}],
        "blocks": [{"title": "Generation", "tasks": ["week8-list.1", "task.d1"], "minutes": 25}],
        "carried": [{"idea": "week8-list.3", "by": "task.d1"}]}))
    .unwrap();
    let map = Map::load(&store.conn).unwrap();
    let listed = super::facts::listed(&map, "m", &Default::default());
    assert_eq!(
        (listed.in_scope, listed.set, listed.carried),
        (5, 1, 1),
        "one is set and one is carried"
    );
    assert_eq!(listed.in_reserve, vec!["week8-list.2"]);
    assert_eq!(
        listed.no_use_links,
        vec!["week8-list.4", "week8-list.5"],
        "an exercise linked to no idea in scope may be the only thing naming its content"
    );
    let counts = super::target_counts(&map, &Evidence::default(), "m");
    assert_eq!(
        counts["asked_by_no_planned_task"], 2,
        "the two unlinked exercises: {counts}"
    );
    let page =
        super::render::plan_page(&map, &Evidence::default(), map.target("m").unwrap(), day());
    assert!(
        page.contains("in reserve: a spare problem for what it uses"),
        "{page}"
    );
}

fn marks(latest: &[(&str, bool, i64)], answered: &[(&str, i64)]) -> crate::record::PlanEvidence {
    let mut evidence = crate::record::PlanEvidence::default();
    for (item, pass, at) in latest {
        evidence.latest.insert((*item).to_owned(), (*pass, *at));
        evidence.marked.insert((*item).to_owned(), *at);
    }
    for (reference, at) in answered {
        evidence.answered.insert((*reference).to_owned(), *at);
    }
    evidence
}

fn drills() -> serde_json::Value {
    json!({
        "items": [
            {"kind": "task", "title": "the whole pipeline", "ref": "d1"},
            {"kind": "task", "title": "one recurrence step", "ref": "d2"},
            {"kind": "task", "title": "force one input", "ref": "d3"},
            {"kind": "task", "title": "one gate", "ref": "d4"}],
        "links": [
            {"item": "task.d1", "uses": ["lec08.2", "lec08.3", "lec08.6"]},
            {"item": "task.d2", "uses": ["lec08.2"]},
            {"item": "task.d3", "uses": ["lec08.3"]},
            {"item": "task.d4", "uses": ["lec08.5"]}],
        "scope": [{"ref": "lec08", "state": "in"}]
    })
}

fn planned_course(now_ms: i64, tasks: &[&str]) -> (MapStore, Folder) {
    let (mut store, folder) = course();
    let mut request = drills();
    request["action"] = json!("write");
    request["target"] = json!("m");
    request["blocks"] =
        json!([{"title": "Language models", "tasks": tasks, "minutes": 40, "opens_with": "test"}]);
    write_at(&mut store, &folder, now_ms, request).unwrap();
    (store, folder)
}

#[test]
fn a_planned_task_is_skipped_only_while_every_item_it_asks_has_a_pass_since_it_was_planned() {
    use super::facts::{TaskState, ahead, task_state};
    let (store, _folder) = planned_course(100, &["task.d1", "task.d2", "task.d3", "task.d4"]);
    let map = Map::load(&store.conn).unwrap();
    let state =
        |task: &str, evidence: &crate::record::PlanEvidence| task_state(&map, "m", task, evidence);

    let nothing = marks(&[], &[]);
    let before = ahead(&map, "m", &nothing);
    assert_eq!(before.next, Some(1));
    assert_eq!(
        before.left,
        vec!["task.d1", "task.d2", "task.d3", "task.d4"]
    );
    assert!(before.skipped.is_empty() && before.broke.is_empty());

    let earlier = marks(&[("lec08.2", true, 50)], &[]);
    assert_eq!(
        state("task.d2", &earlier),
        TaskState::Left,
        "a pass from before the task was planned skips nothing"
    );

    let top = marks(
        &[
            ("lec08.2", true, 200),
            ("lec08.3", true, 200),
            ("lec08.6", true, 200),
        ],
        &[("task.d1", 200)],
    );
    assert_eq!(state("task.d1", &top), TaskState::Done);
    assert_eq!(state("task.d2", &top), TaskState::Skipped);
    assert_eq!(state("task.d3", &top), TaskState::Skipped);
    assert_eq!(state("task.d4", &top), TaskState::Left);
    let after = ahead(&map, "m", &top);
    assert_eq!(after.left, vec!["task.d4"]);
    assert_eq!(
        after.skipped,
        vec![(1, "task.d2".to_owned()), (1, "task.d3".to_owned())]
    );
    assert!(after.broke.is_empty());

    let part = marks(
        &[
            ("lec08.2", true, 200),
            ("lec08.3", false, 200),
            ("lec08.6", true, 200),
        ],
        &[("task.d1", 200)],
    );
    let after = ahead(&map, "m", &part);
    assert_eq!(
        after.left,
        vec!["task.d3", "task.d4"],
        "the task on the item that broke stays"
    );
    assert_eq!(after.skipped, vec![(1, "task.d2".to_owned())]);
    assert_eq!(after.broke, vec!["lec08.3"]);

    let missed_later = marks(
        &[
            ("lec08.2", true, 200),
            ("lec08.3", false, 300),
            ("lec08.6", true, 200),
        ],
        &[("task.d1", 200)],
    );
    assert_eq!(
        state("task.d3", &missed_later),
        TaskState::Left,
        "a later miss brings the task back"
    );

    let all = marks(
        &[
            ("lec08.2", true, 200),
            ("lec08.3", true, 200),
            ("lec08.6", true, 200),
        ],
        &[("task.d1", 200), ("d4", 250)],
    );
    assert_eq!(
        state("task.d4", &all),
        TaskState::Done,
        "a drill answered under its short ref is done"
    );
    assert_eq!(ahead(&map, "m", &all).next, None);
}

#[test]
fn a_block_with_no_task_stays_next_until_it_is_marked_done() {
    use super::facts::ahead;
    let (mut store, folder) = course();
    let mut request = drills();
    request["action"] = json!("write");
    request["target"] = json!("m");
    request["blocks"] = json!([
        {"title": "Read the slides", "sections": ["lec08.1"], "minutes": 20},
        {"title": "Language models", "tasks": ["task.d2"], "minutes": 20}]);
    write_at(&mut store, &folder, 100, request).unwrap();
    let passed = marks(&[("lec08.2", true, 200)], &[]);
    let map = Map::load(&store.conn).unwrap();
    let first = ahead(&map, "m", &passed);
    assert_eq!(first.next, Some(1));
    assert_eq!(first.skipped, vec![(2, "task.d2".to_owned())]);
    write(
        &mut store,
        &folder,
        json!({"action": "write", "target": "m", "blocks_done": [{"n": 1, "done": "2026-11-20", "spent": 20}]}),
    )
    .unwrap();
    let map = Map::load(&store.conn).unwrap();
    assert_eq!(ahead(&map, "m", &passed).next, None);
}

#[test]
fn a_task_a_new_schedule_keeps_keeps_the_time_it_was_first_planned() {
    let (mut store, folder) = planned_course(100, &["task.d1", "task.d2"]);
    store
        .conn
        .execute("UPDATE schedules SET replan_asked_ms = 150", [])
        .unwrap();
    let map = Map::load(&store.conn).unwrap();
    assert_eq!(map.written["m"].replan_asked_ms, Some(150));
    let rewrite = |store: &mut MapStore, now_ms: i64, tasks: &[&str]| {
        write_at(
            store,
            &folder,
            now_ms,
            json!({"action": "write", "target": "m",
                   "blocks": [{"title": "Language models", "tasks": tasks, "minutes": 40}]}),
        )
        .unwrap();
        Map::load(&store.conn).unwrap()
    };
    let map = rewrite(&mut store, 500, &["task.d2"]);
    assert_eq!(map.planned["m"].get("task.d2"), Some(&100));
    assert_eq!(map.planned["m"].get("task.d1"), None);
    assert_eq!(
        (map.written["m"].at_ms, map.written["m"].replan_asked_ms),
        (500, None),
        "a schedule written again starts its clock again"
    );
    let map = rewrite(&mut store, 900, &["task.d1", "task.d2"]);
    assert_eq!(
        (map.planned["m"]["task.d1"], map.planned["m"]["task.d2"]),
        (900, 100),
        "a task that left the schedule and came back is planned afresh"
    );
}

#[test]
fn a_map_made_before_tasks_were_stamped_gets_their_planned_time_when_it_is_opened() {
    let folder = workspace_folder(&[]);
    let workspace = crate::workspace::Workspace::discover(&folder.root)
        .unwrap()
        .unwrap();
    {
        let mut store = MapStore::open(&workspace).unwrap();
        write_at(
            &mut store,
            &folder,
            7_000,
            json!({"action": "write", "target": "m",
                   "items": [{"kind": "task", "title": "a", "ref": "a"}],
                   "blocks": [{"title": "One", "tasks": ["task.a"], "minutes": 20}]}),
        )
        .unwrap();
        store
            .conn
            .execute_batch("DELETE FROM planned; DELETE FROM schedules;")
            .unwrap();
    }
    let store = MapStore::open(&workspace).unwrap();
    let map = Map::load(&store.conn).unwrap();
    assert_eq!(
        map.planned["m"]["task.a"], 7_000,
        "a task from before counts as planned when it was put on the map"
    );
    assert!(
        map.written["m"].at_ms > 7_000,
        "the schedule's clock starts when the map is first opened after the update"
    );
    let asked = map.written["m"].at_ms;
    drop(store);
    let store = MapStore::open(&workspace).unwrap();
    assert_eq!(Map::load(&store.conn).unwrap().written["m"].at_ms, asked);
}

#[test]
fn two_items_marked_easily_confused_are_one_row_whichever_is_named_first() {
    let (mut store, folder) = course();
    let first = write(
        &mut store,
        &folder,
        json!({"action": "write", "links": [
            {"item": "lec08.5", "confusable_with": ["lec08.2", "lec08.5"]},
            {"item": "lec08.2", "confusable_with": ["lec08.5"]}
        ]}),
    )
    .unwrap();
    assert_eq!(first["confusable_added"], 1);
    let rows: Vec<(String, String)> = store
        .conn
        .prepare("SELECT a, b FROM confusable_with")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(rows, [("lec08.2".to_owned(), "lec08.5".to_owned())]);
    assert!(
        store
            .conn
            .execute(
                "INSERT INTO confusable_with(a, b) VALUES ('lec08.5', 'lec08.2')",
                []
            )
            .is_err()
    );
    let map = Map::load(&store.conn).unwrap();
    assert_eq!(map.confusable["lec08.2"], ["lec08.5"]);
    assert_eq!(map.confusable["lec08.5"], ["lec08.2"]);
    let view = super::view_of(&map);
    assert_eq!(view.confusable["lec08.5"], ["lec08.2"]);
    let unknown = write(
        &mut store,
        &folder,
        json!({"action": "write", "links": [{"item": "lec08.5", "confusable_with": ["no.such"]}]}),
    );
    assert!(unknown.is_err());
    let gone = write(
        &mut store,
        &folder,
        json!({"action": "write", "unlink": [{"item": "lec08.5", "confusable_with": ["lec08.2"]}]}),
    )
    .unwrap();
    assert_eq!(gone["confusable_removed"], 1);
    assert!(Map::load(&store.conn).unwrap().confusable.is_empty());
}

#[test]
fn a_rule_the_learner_set_after_a_test_is_kept_once_and_read_back_for_the_next_plan() {
    let (mut store, folder) = course();
    let rule = "If a question gives the result and asks why, then I list the assumptions first.";
    for at in [5, 9] {
        write_at(
            &mut store,
            &folder,
            at,
            json!({"action": "write", "target": "midterm", "facts": {"label": "Midterm", "study_rule": rule}}),
        )
        .unwrap();
    }
    let map = Map::load(&store.conn).unwrap();
    assert_eq!(map.rules.len(), 1);
    assert_eq!(map.rules[0].rule, rule);
    let view = super::view_of(&map);
    let target = view.targets.iter().find(|t| t.slug == "midterm").unwrap();
    assert_eq!(target.rule_at, Some(5));
    let read = super::study_rules(&map).unwrap();
    assert_eq!(read["rules"][0]["rule"], rule);
    assert_eq!(read["rules"][0]["after"], "midterm");
}

fn spans(store: &MapStore, target: &str, fact: &str) -> Vec<(Option<String>, i64, Option<i64>)> {
    store
        .conn
        .prepare(
            "SELECT value, valid_from_ms, valid_until_ms FROM facts_valid
              WHERE target = ?1 AND fact = ?2 ORDER BY fact_no",
        )
        .unwrap()
        .query_map([target, fact], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

fn held(store: &MapStore, at_ms: i64, target: &str, fact: &str) -> Option<String> {
    super::history::as_of(&store.conn, at_ms)
        .unwrap()
        .into_iter()
        .find(|row| row["target"] == target && row["fact"] == fact)
        .and_then(|row| row["value"].as_str().map(str::to_owned))
}

#[test]
fn a_changed_test_date_keeps_the_earlier_one_closed_at_the_time_it_changed() {
    let (mut store, folder) = course();
    write_at(
        &mut store,
        &folder,
        1_000,
        json!({"action": "write", "target": "m",
               "facts": {"label": "Midterm", "at": "2026-12-10 09:00", "hours": 12, "hours_said": "twelve hours"}}),
    )
    .unwrap();
    write_at(
        &mut store,
        &folder,
        5_000,
        json!({"action": "write", "target": "m", "facts": {"at": "2026-12-14 09:00"}}),
    )
    .unwrap();
    write_at(
        &mut store,
        &folder,
        9_000,
        json!({"action": "write", "target": "m", "facts": {"hours": 8, "hours_said": "eight now"}}),
    )
    .unwrap();

    assert_eq!(
        spans(&store, "m", "at"),
        vec![
            (Some("2026-12-10 09:00".into()), 1_000, Some(5_000)),
            (Some("2026-12-14 09:00".into()), 5_000, None),
        ]
    );
    assert_eq!(
        spans(&store, "m", "hours"),
        vec![
            (Some("12".into()), 1_000, Some(9_000)),
            (Some("8".into()), 9_000, None),
        ]
    );
    assert_eq!(spans(&store, "m", "label").len(), 1);

    assert_eq!(held(&store, 999, "m", "at"), None);
    assert_eq!(
        held(&store, 1_000, "m", "at").as_deref(),
        Some("2026-12-10 09:00")
    );
    assert_eq!(
        held(&store, 4_999, "m", "at").as_deref(),
        Some("2026-12-10 09:00")
    );
    assert_eq!(
        held(&store, 5_000, "m", "at").as_deref(),
        Some("2026-12-14 09:00")
    );
    assert_eq!(held(&store, 6_000, "m", "hours").as_deref(), Some("12"));
    assert_eq!(held(&store, 9_500, "m", "hours").as_deref(), Some("8"));

    let now = super::history::as_of(&store.conn, 20_000).unwrap();
    assert!(
        now.iter().all(|row| row["valid_until_ms"].is_null()),
        "a value that stopped holding is not among those that hold now: {now:?}"
    );
    assert!(
        !now.iter().any(|row| row["value"] == "2026-12-10 09:00"),
        "{now:?}"
    );
}

#[test]
fn a_write_that_changes_nothing_adds_no_row_and_a_fact_that_ends_is_closed() {
    let (mut store, folder) = course();
    let scoped = json!({"action": "write", "target": "m", "facts": {"label": "Midterm"},
        "scope": [{"ref": "lec08", "state": "in"},
                  {"ref": "lec08.3", "state": "cut", "reason": "the LSTM gates, not on this test"}]});
    write_at(&mut store, &folder, 1_000, scoped.clone()).unwrap();
    let rows = |store: &MapStore| -> i64 {
        store
            .conn
            .query_row("SELECT count(*) FROM fact_history", [], |r| r.get(0))
            .unwrap()
    };
    let first = rows(&store);
    write_at(&mut store, &folder, 2_000, scoped).unwrap();
    assert_eq!(rows(&store), first);
    assert_eq!(
        spans(&store, "m", "scope:lec08.3"),
        vec![(
            Some("cut: the LSTM gates, not on this test".into()),
            1_000,
            None
        )]
    );

    write_at(
        &mut store,
        &folder,
        3_000,
        json!({"action": "write", "target": "m", "scope": [{"ref": "lec08.3", "state": "clear"}]}),
    )
    .unwrap();
    assert_eq!(
        spans(&store, "m", "scope:lec08.3"),
        vec![
            (
                Some("cut: the LSTM gates, not on this test".into()),
                1_000,
                Some(3_000)
            ),
            (None, 3_000, None),
        ]
    );
    assert_eq!(
        held(&store, 2_500, "m", "scope:lec08.3").as_deref(),
        Some("cut: the LSTM gates, not on this test")
    );
    assert_eq!(held(&store, 3_500, "m", "scope:lec08.3"), None);

    write_at(
        &mut store,
        &folder,
        4_000,
        json!({"action": "write", "target": "m",
               "scope": [{"ref": "lec08.3", "state": "cut", "reason": "back out, the instructor said so"}]}),
    )
    .unwrap();
    assert_eq!(
        held(&store, 4_500, "m", "scope:lec08.3").as_deref(),
        Some("cut: back out, the instructor said so")
    );
}

#[test]
fn the_values_a_fact_had_cannot_be_rewritten_or_removed() {
    let (mut store, folder) = course();
    write_at(
        &mut store,
        &folder,
        1_000,
        json!({"action": "write", "target": "m", "facts": {"label": "Midterm", "at": "2026-12-10 09:00"}}),
    )
    .unwrap();
    let changed = store
        .conn
        .execute("UPDATE fact_history SET value = '2027-01-01'", [])
        .unwrap_err()
        .to_string();
    assert!(changed.contains("written once"), "{changed}");
    let removed = store
        .conn
        .execute("DELETE FROM fact_history", [])
        .unwrap_err()
        .to_string();
    assert!(removed.contains("keeps every value"), "{removed}");
    assert_eq!(spans(&store, "m", "at").len(), 1);
}

#[test]
fn a_map_written_before_values_were_kept_starts_its_history_at_the_next_write() {
    let (mut store, folder) = course();
    {
        let tx = store.write().unwrap();
        tx.execute(
            "INSERT INTO targets(slug, label, at, hours, updated_ms) VALUES ('old', 'Old test', '2026-11-20 16:00', 6, 1)",
            [],
        )
        .unwrap();
        tx.commit().unwrap();
    }
    assert!(spans(&store, "old", "at").is_empty());
    write_at(
        &mut store,
        &folder,
        7_000,
        json!({"action": "write", "target": "m", "facts": {"label": "Midterm"}}),
    )
    .unwrap();
    assert_eq!(
        spans(&store, "old", "at"),
        vec![(Some("2026-11-20 16:00".into()), 7_000, None)]
    );
    assert_eq!(held(&store, 6_999, "old", "at"), None);
}

#[test]
fn a_read_of_a_target_and_a_look_back_from_a_time_both_name_what_changed() {
    let (mut store, folder) = course();
    let day_ms = 24 * 60 * 60 * 1000;
    let first = 1_800_000_000_000_i64;
    write_at(
        &mut store,
        &folder,
        first,
        json!({"action": "write", "target": "m", "facts": {"label": "Midterm", "at": "2026-12-10 09:00"}}),
    )
    .unwrap();
    write_at(
        &mut store,
        &folder,
        first + 3 * day_ms,
        json!({"action": "write", "target": "m", "facts": {"at": "2026-12-14 09:00"}}),
    )
    .unwrap();

    let map = Map::load(&store.conn).unwrap();
    let earlier = &map.earlier_values["m"];
    assert_eq!(earlier.len(), 1, "{earlier:?}");
    assert_eq!(earlier[0]["fact"], "at");
    assert_eq!(earlier[0]["was"], "2026-12-10 09:00");
    assert_eq!(
        earlier[0]["from"],
        crate::sittings::local_day(first).to_string()
    );
    assert_eq!(
        earlier[0]["until"],
        crate::sittings::local_day(first + 3 * day_ms).to_string()
    );

    let since = super::history::changed_since(&store.conn, first + day_ms);
    assert_eq!(
        since,
        vec![
            json!({"target": "m", "fact": "at", "was": "2026-12-10 09:00",
                    "changed": crate::sittings::local_day(first + 3 * day_ms).to_string(),
                    "now": "2026-12-14 09:00"})
        ]
    );
    assert!(super::history::changed_since(&store.conn, first + 4 * day_ms).is_empty());
}

#[test]
fn a_look_back_names_a_fact_first_written_after_the_message_and_changed_since() {
    let (mut store, folder) = course();
    let day_ms = 24 * 60 * 60 * 1000;
    let first = 1_800_000_000_000_i64;
    write_at(
        &mut store,
        &folder,
        first,
        json!({"action": "write", "target": "m", "facts": {"label": "Midterm", "at": "2026-12-10 09:00"}}),
    )
    .unwrap();
    assert!(
        super::history::changed_since(&store.conn, first - 1).is_empty(),
        "a fact written once has not changed"
    );
    write_at(
        &mut store,
        &folder,
        first + 3 * day_ms,
        json!({"action": "write", "target": "m", "facts": {"at": "2026-12-14 09:00"}}),
    )
    .unwrap();

    assert_eq!(
        super::history::changed_since(&store.conn, first - 1),
        vec![
            json!({"target": "m", "fact": "at", "was": "2026-12-10 09:00",
                    "changed": crate::sittings::local_day(first + 3 * day_ms).to_string(),
                    "now": "2026-12-14 09:00"})
        ]
    );
}

#[test]
fn a_look_back_over_two_changes_names_when_todays_value_began_and_skips_one_put_back() {
    let (mut store, folder) = course();
    let day_ms = 24 * 60 * 60 * 1000;
    let first = 1_800_000_000_000_i64;
    for (after, at) in [
        (0, "2026-12-10 09:00"),
        (3, "2026-12-14 09:00"),
        (6, "2026-12-16 09:00"),
    ] {
        write_at(
            &mut store,
            &folder,
            first + after * day_ms,
            json!({"action": "write", "target": "m", "facts": {"label": "Midterm", "at": at}}),
        )
        .unwrap();
    }

    assert_eq!(
        super::history::changed_since(&store.conn, first + day_ms),
        vec![
            json!({"target": "m", "fact": "at", "was": "2026-12-10 09:00",
                    "changed": crate::sittings::local_day(first + 6 * day_ms).to_string(),
                    "now": "2026-12-16 09:00"})
        ]
    );

    write_at(
        &mut store,
        &folder,
        first + 8 * day_ms,
        json!({"action": "write", "target": "m", "facts": {"at": "2026-12-10 09:00"}}),
    )
    .unwrap();
    assert!(
        super::history::changed_since(&store.conn, first + day_ms).is_empty(),
        "the date the learner heard is the date again"
    );
    assert_eq!(
        super::history::changed_since(&store.conn, first + 4 * day_ms)[0]["was"],
        "2026-12-14 09:00"
    );
}

#[test]
fn the_hour_the_study_day_turns_over_is_kept_with_the_time_it_changed() {
    let (store, _folder) = course();
    super::history::keep_rollover(&store.conn, 4, 1_000).unwrap();
    super::history::keep_rollover(&store.conn, 4, 2_000).unwrap();
    super::history::keep_rollover(&store.conn, 2, 3_000).unwrap();
    assert_eq!(
        spans(&store, super::history::FOLDER, super::history::ROLLOVER),
        vec![
            (Some("4".into()), 1_000, Some(3_000)),
            (Some("2".into()), 3_000, None)
        ]
    );
    super::history::keep(&store.conn, 4_000).unwrap();
    assert_eq!(
        held(
            &store,
            4_500,
            super::history::FOLDER,
            super::history::ROLLOVER
        )
        .as_deref(),
        Some("2")
    );
}

fn open(paths: &[&str]) -> std::collections::BTreeSet<String> {
    paths.iter().map(|path| (*path).to_owned()).collect()
}

fn with_ideas() -> (MapStore, Folder) {
    let (mut store, folder) = course();
    write(
        &mut store,
        &folder,
        json!({"action": "write", "items": [
            {"file": "lec08", "kind": "idea", "ref": "bessel", "title": "Bessel's correction",
             "note": "why the sample variance divides by n − 1 rather than n",
             "knowledge_type": "causal", "anchor_start": 44, "anchor_end": 52},
            {"file": "lec08", "kind": "idea", "ref": "mean", "title": "Sample mean",
             "note": "the average of the n draws", "anchor_start": 12, "anchor_end": 18},
        ]}),
    )
    .unwrap();
    (store, folder)
}

#[test]
fn a_search_finds_an_idea_by_the_planners_words_for_it_and_gives_its_file_and_anchor() {
    let (store, _folder) = with_ideas();
    let lecture = open(&["Materials/lecture-08.html"]);
    let found = super::find::found_in(
        &store.conn,
        "why divide sample variance by n-1",
        "",
        &lecture,
    );
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(
        found[0],
        json!({"item": "lec08.bessel", "kind": "idea", "title": "Bessel's correction",
               "note": "why the sample variance divides by n − 1 rather than n",
               "knowledge_type": "causal", "path": "Materials/lecture-08.html",
               "anchor_start": 44, "anchor_end": 52})
    );

    let by_title = super::find::found_in(&store.conn, "teacher forcing", "", &lecture);
    assert_eq!(by_title[0]["kind"], "section", "{by_title:?}");
    assert_eq!(by_title[0]["anchor_start"], 41, "{by_title:?}");

    assert!(
        super::find::found_in(&store.conn, "the gradient of a loss", "", &lecture).is_empty(),
        "an item that holds no more than half the words is not a hit"
    );
    let two = super::find::found_in(&store.conn, "sample variance", "", &lecture);
    assert_eq!(two.len(), 1, "{two:?}");
    assert_eq!(two[0]["item"], "lec08.bessel");
    let stemmed = super::find::found_in(&store.conn, "averaging draws", "", &lecture);
    assert_eq!(stemmed[0]["item"], "lec08.mean", "{stemmed:?}");
    assert!(super::find::found_in(&store.conn, " -- ", "", &lecture).is_empty());
}

#[test]
fn a_question_asked_in_a_full_sentence_finds_the_idea_its_telling_words_name() {
    let (store, _folder) = with_ideas();
    let lecture = open(&["Materials/lecture-08.html"]);
    let asked = super::find::found_in(
        &store.conn,
        "where is the part about what the sample variance is divided by",
        "",
        &lecture,
    );
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert_eq!(asked[0]["item"], "lec08.bessel", "{asked:?}");

    assert!(
        super::find::found_in(
            &store.conn,
            "what is the mean of the midterm and the quiz",
            "",
            &lecture
        )
        .is_empty(),
        "the common words an item holds do not make it a hit"
    );
    let only_common = super::find::found_in(&store.conn, "the of", "", &lecture);
    assert_eq!(only_common.len(), 1, "{only_common:?}");
    assert_eq!(only_common[0]["item"], "lec08.mean", "{only_common:?}");
}

#[test]
fn a_search_of_the_map_gives_nothing_from_a_file_that_is_no_longer_open_to_search() {
    let (store, _folder) = with_ideas();
    assert!(
        super::find::found_in(&store.conn, "sample variance", "", &open(&[])).is_empty(),
        "an item whose file is ignored, private or gone is not shown"
    );
    let lecture = open(&["Materials/lecture-08.html"]);
    assert_eq!(
        super::find::found_in(&store.conn, "sample variance", "Materials", &lecture).len(),
        1
    );
    assert!(super::find::found_in(&store.conn, "sample variance", "Mat", &lecture).is_empty());
    assert!(super::find::found_in(&store.conn, "sample variance", "Notes", &lecture).is_empty());
    for reason in [
        "sensitive",
        "sensitive_content",
        "sensitive_extracted",
        "magnesiumignore",
        "symlink",
        "private_export",
    ] {
        assert!(super::find::kept_private(Some(reason)), "{reason}");
    }
    assert!(!super::find::kept_private(Some("unsupported")));
    assert!(!super::find::kept_private(None));
}

#[test]
fn a_heading_that_names_an_exercise_is_told_from_one_that_names_a_place() {
    use super::headings::names;
    for (title, kind, number) in [
        ("Exercise 4", "exercise", Some("4")),
        ("Exercise 2.31: the taller urn", "exercise", Some("2.31")),
        ("Exercise 4b", "exercise", Some("4b")),
        ("2.3 Problem 7", "exercise", Some("7")),
        ("Problem 3 (10 points)", "exercise", Some("3")),
        ("Practice Problem A", "exercise", Some("a")),
        ("Ex. 5", "exercise", Some("5")),
        ("**Question 2**", "question", Some("2")),
        ("Q1. [5 pts]", "question", Some("1")),
        ("Q3: Sorting a list [4]", "question", Some("3")),
        ("Question II", "question", Some("ii")),
        ("Question 2: Short answers", "question", Some("2")),
        ("Example 1", "example", Some("1")),
        ("Example: counting paths", "example", None),
        ("Example 2 — a proof by contradiction", "example", Some("2")),
        ("Worked example: two stacks", "example", None),
    ] {
        let named = names(title).unwrap_or_else(|| panic!("{title} names nothing"));
        assert_eq!(
            (named.kind, named.number.as_deref()),
            (kind, number),
            "{title}"
        );
    }
    for title in [
        "Outline",
        "Recap",
        "Exercises",
        "1.2 Exercises",
        "Exercises 4 to 9",
        "Example",
        "Problem",
        "Toy Problem",
        "Problem statement",
        "Problem: gradients vanish",
        "Problem set 3",
        "Example usage",
        "Example-based learning",
        "Question bank",
        "Exercise 4 (cont.)",
        "Exercise 4: solution",
        "Solution to Exercise 4",
        "Example 2 continued",
        "Quality 3",
    ] {
        assert_eq!(names(title), None, "{title}");
    }
}

#[test]
fn a_heading_that_names_one_part_of_a_question_says_which() {
    use super::headings::names;
    for (title, number, part) in [
        ("Q1 (a)", "1", Some("a")),
        ("Question 1 (b) Find the mean", "1", Some("b")),
        ("Question 1: (ii) the variance", "1", Some("ii")),
        ("Exercise 4, part (c)", "4", Some("c")),
        ("Exercise 4 Part B", "4", Some("b")),
        ("Problem 3 d) the bound", "3", Some("d")),
        ("Exercise 2.31 (a)(i)", "2.31", Some("a.i")),
        ("Q2.b", "2", Some("b")),
        ("Exercise 4b", "4b", None),
        ("Problem 3 (10 points)", "3", None),
        ("Problem 3 (a proof)", "3", None),
        ("Question 2. A bag of sweets", "2", None),
        ("Question 2: Partial derivatives", "2", None),
        ("Question 5 (i.e. the mean)", "5", None),
    ] {
        let named = names(title).unwrap_or_else(|| panic!("{title} names nothing"));
        assert_eq!(
            (named.number.as_deref(), named.part.as_deref()),
            (Some(number), part),
            "{title}"
        );
    }
    assert_eq!(names("Question 1 (a): solution"), None);
    assert_eq!(names("Exercise 4 (b) (cont.)"), None);
}

fn kinds_after(headings: &[SectionFact], by_hand: serde_json::Value) -> Vec<(String, String)> {
    let (mut store, folder) = course();
    if by_hand != json!([]) {
        write(
            &mut store,
            &folder,
            json!({"action": "write", "items": by_hand}),
        )
        .unwrap();
    }
    let tx = store.write().unwrap();
    tx.execute(
        "INSERT OR IGNORE INTO files(code, path, readable, added_ms) VALUES ('week8-list', 'Materials/week8-list.png', 1, 1)",
        [],
    )
    .unwrap();
    insert_sections(&tx, "week8-list", None, headings, 1).unwrap();
    tx.commit().unwrap();
    Map::load(&store.conn)
        .unwrap()
        .items
        .iter()
        .filter(|i| i.file.as_deref() == Some("week8-list") && i.origin == "extracted")
        .map(|i| (i.title.clone(), i.kind.clone()))
        .collect()
}

fn named(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .map(|(title, kind)| ((*title).to_owned(), (*kind).to_owned()))
        .collect()
}

#[test]
fn every_part_of_a_question_is_an_item_unless_the_whole_question_has_its_own_heading() {
    assert_eq!(
        kinds_after(
            &[
                section("Q1 (a)", 1, 1),
                section("Q1 (b)", 2, 2),
                section("Q2 (a)", 3, 3),
                section("Q2", 4, 4),
                section("Q1 (b)", 5, 5),
                section("Q3", 6, 8),
                section("Q3 > Q3 (a)", 7, 7),
                section("Q3 > Q3 (b)", 8, 8),
            ],
            json!([])
        ),
        named(&[
            ("Q1 (a)", "question"),
            ("Q1 (b)", "question"),
            ("Q2 (a)", "section"),
            ("Q2", "question"),
            ("Q1 (b)", "section"),
            ("Q3", "question"),
            ("Q3 (a)", "section"),
            ("Q3 (b)", "section"),
        ])
    );
}

#[test]
fn an_exercise_read_by_hand_stands_for_its_own_heading_and_no_other_of_that_number() {
    let file = "Materials/week8-list.png";
    let list = [
        section("Urns", 1, 4),
        section("Urns > Example 1", 2, 2),
        section("Urns > Exercise 1", 3, 3),
        section("Cards", 5, 8),
        section("Cards > Exercise 1", 6, 6),
        section("Question 2 (a)", 9, 9),
        section("Question 2 (b)", 10, 10),
    ];
    let kinds = |example, urns, cards, part_a, part_b| {
        named(&[
            ("Urns", "section"),
            ("Example 1", example),
            ("Exercise 1", urns),
            ("Cards", "section"),
            ("Exercise 1", cards),
            ("Question 2 (a)", part_a),
            ("Question 2 (b)", part_b),
        ])
    };
    assert_eq!(
        kinds_after(
            &list,
            json!([{"file": file, "kind": "exercise", "title": "the taller urn", "ref": "1", "anchor_start": 3}])
        ),
        kinds("example", "section", "exercise", "question", "question"),
        "the exercise beside it in the file is its heading; the example and the other part's exercise are not"
    );
    assert_eq!(
        kinds_after(
            &list,
            json!([{"file": file, "kind": "exercise", "title": "the taller urn", "ref": "1"},
                   {"file": file, "kind": "exercise", "title": "Exercise 1: two cards"}])
        ),
        kinds("example", "section", "section", "question", "question"),
        "two read by hand stand for two headings"
    );
    assert_eq!(
        kinds_after(
            &list,
            json!([{"file": file, "kind": "question", "title": "Question 2"}])
        ),
        kinds("example", "exercise", "exercise", "section", "section"),
        "a whole question stands for its parts when no heading names the whole"
    );
    assert_eq!(
        kinds_after(
            &list,
            json!([{"file": file, "kind": "question", "title": "Question 2(b)"}])
        ),
        kinds("example", "exercise", "exercise", "question", "section")
    );
}

#[test]
fn a_heading_that_names_an_exercise_is_an_item_once_and_not_beside_one_read_by_hand() {
    let (mut store, folder) = course();
    {
        let tx = store.write().unwrap();
        tx.execute(
            "INSERT INTO files(code, path, readable, added_ms) VALUES ('s', 'Materials/s.pdf', 1, 1)",
            [],
        )
        .unwrap();
        let headings = [
            section("Urns", 1, 2),
            section("Urns > Exercise 2.31", 3, 3),
            section("Urns > Example 1", 4, 4),
            section("Urns > Outline", 5, 5),
            section("Cards", 6, 7),
            section("Cards > Exercise 2.31", 8, 8),
            section("Cards > Example 1", 9, 9),
        ];
        insert_sections(&tx, "s", None, &headings, 1).unwrap();
        tx.commit().unwrap();
    }
    let kinds = |store: &MapStore| {
        Map::load(&store.conn)
            .unwrap()
            .items
            .iter()
            .filter(|i| i.file.as_deref() == Some("s"))
            .map(|i| (i.id.clone(), i.kind.clone()))
            .collect::<Vec<_>>()
    };
    let expected = [
        ("s.1", "section"),
        ("s.2", "exercise"),
        ("s.3", "example"),
        ("s.4", "section"),
        ("s.5", "section"),
        ("s.6", "section"),
        ("s.7", "example"),
    ]
    .map(|(id, kind)| (id.to_owned(), kind.to_owned()));
    assert_eq!(
        kinds(&store),
        expected,
        "a number used once in the whole file is one exercise; a plain number starts again in each part"
    );
    write(&mut store, &folder, json!({"action": "write", "items": [
        {"file": "Materials/week8-list.png", "kind": "exercise", "title": "the taller urn", "ref": "2.31"}]}))
    .unwrap();
    let tx = store.write().unwrap();
    insert_sections(
        &tx,
        "week8-list",
        None,
        &[
            section("Exercise 2.31", 1, 1),
            section("Exercise 2.32", 2, 2),
        ],
        1,
    )
    .unwrap();
    tx.commit().unwrap();
    let map = Map::load(&store.conn).unwrap();
    assert_eq!(map.kind("week8-list.1"), "section");
    assert_eq!(map.kind("week8-list.2"), "exercise");
}

const ITEMS_BEFORE_FORMS: &str = r#"
PRAGMA foreign_keys=OFF;
CREATE TABLE items_old(
    id TEXT PRIMARY KEY,
    file TEXT REFERENCES files(code) ON DELETE CASCADE,
    parent TEXT REFERENCES items(id) ON DELETE CASCADE,
    kind TEXT NOT NULL CHECK (kind IN ('section', 'idea', 'exercise', 'question', 'example', 'reading', 'foundation', 'task')),
    origin TEXT NOT NULL CHECK (origin IN ('extracted', 'read', 'outline', 'written', 'lesson')),
    title TEXT NOT NULL CHECK (length(trim(title)) > 0),
    ref TEXT,
    knowledge_type TEXT,
    note TEXT,
    anchor_start INTEGER,
    anchor_end INTEGER,
    position INTEGER NOT NULL,
    content_sha256 TEXT,
    added_ms INTEGER NOT NULL,
    marks REAL
) STRICT;
INSERT INTO items_old SELECT id, file, parent, CASE WHEN origin = 'extracted' THEN 'section' ELSE kind END,
    origin, title, ref, knowledge_type, note, anchor_start, anchor_end, position, content_sha256, added_ms, marks FROM items;
DROP TABLE items;
ALTER TABLE items_old RENAME TO items;
DROP TABLE rolled;
DROP TABLE left_out;
"#;

#[test]
fn a_map_from_before_forms_opens_with_its_ids_and_links_and_its_exercise_headings_as_exercises() {
    let folder = Folder::new(&["Materials/s.md"]);
    std::fs::create_dir_all(folder.root.join(".magnesium")).unwrap();
    let workspace = crate::workspace::Workspace::discover(&folder.root)
        .unwrap()
        .unwrap();
    {
        let mut store = MapStore::open(&workspace).unwrap();
        let tx = store.write().unwrap();
        tx.execute(
            "INSERT INTO files(code, path, readable, added_ms) VALUES ('s', 'Materials/s.md', 1, 1)",
            [],
        )
        .unwrap();
        insert_sections(
            &tx,
            "s",
            None,
            &[
                section("Urns > Exercise 2.31", 3, 3),
                section("Urns > Exercise 2.32", 4, 4),
                section("Cards", 5, 5),
            ],
            1,
        )
        .unwrap();
        tx.commit().unwrap();
        write_at(
            &mut store,
            &folder,
            7,
            json!({"action": "write", "target": "m", "facts": {"label": "Midterm"},
                "items": [{"parent": "s.1", "kind": "idea", "title": "drawing twice", "ref": "twice"},
                          {"kind": "task", "title": "draw twice", "ref": "d1"}],
                "links": [{"item": "s.2", "uses": ["s.1.twice"]}, {"item": "task.d1", "uses": ["s.1.twice"]}],
                "scope": [{"ref": "s", "state": "in"}, {"ref": "s.4", "state": "cut", "reason": "cards are not on this test"}],
                "blocks": [{"title": "Urns", "sections": ["s.1"], "tasks": ["task.d1"], "minutes": 30}]}),
        )
        .unwrap();
        store.conn.execute_batch(ITEMS_BEFORE_FORMS).unwrap();
        let refused = store.conn.execute(
            "INSERT INTO items(id, kind, origin, title, position, added_ms) VALUES ('x', 'form', 'read', 'x', 1, 1)",
            [],
        );
        assert!(refused.is_err(), "the old table knows no form");
    }
    let mut store = MapStore::open_existing(&workspace).unwrap().unwrap();
    let map = Map::load(&store.conn).unwrap();
    assert_eq!(
        map.items
            .iter()
            .map(|i| (i.id.as_str(), i.kind.as_str(), i.parent.as_deref()))
            .collect::<Vec<_>>(),
        vec![
            ("s.1", "section", None),
            ("s.2", "exercise", Some("s.1")),
            ("s.3", "exercise", Some("s.1")),
            ("s.1.twice", "idea", Some("s.1")),
            ("s.4", "section", None),
            ("task.d1", "task", None),
        ]
    );
    assert_eq!(map.uses["s.2"], ["s.1.twice"]);
    assert_eq!(map.planned["m"]["task.d1"], 7);
    assert_eq!(map.blocks["m"][0].tasks, ["task.d1"]);
    assert_eq!(map.in_scope("m").cut, ["s.4"]);
    write(
        &mut store,
        &folder,
        json!({"action": "write", "items": [
            {"parent": "s.1.twice", "kind": "form", "title": "the second draw is asked", "ref": "second"},
            {"id": "s.3", "kind": "section"}]}),
    )
    .unwrap();
    drop(store);
    let store = MapStore::open_existing(&workspace).unwrap().unwrap();
    let map = Map::load(&store.conn).unwrap();
    assert_eq!(map.kind("s.1.twice.second"), "form");
    assert_eq!(
        map.kind("s.3"),
        "section",
        "a heading the planner put back as a place stays one"
    );
    store
        .conn
        .execute("DELETE FROM items WHERE id = 's.1'", [])
        .unwrap();
    assert!(
        Map::load(&store.conn).unwrap().item("s.2").is_none(),
        "the links between rows still hold after the table was made again"
    );
}

fn ways() -> (MapStore, Folder) {
    let (mut store, folder) = course();
    write_at(
        &mut store,
        &folder,
        100,
        json!({"action": "write", "target": "m", "facts": {"label": "Midterm"},
            "items": [
                {"parent": "lec08.2", "kind": "idea", "title": "one recurrence step", "ref": "step"},
                {"parent": "lec08.2.step", "kind": "form", "title": "the next state is asked", "ref": "state"},
                {"parent": "lec08.2.step", "kind": "form", "title": "an input weight is asked", "ref": "weight"},
                {"parent": "lec08.2.step", "kind": "form", "title": "two steps in a row", "ref": "two"},
                {"parent": "lec08.5", "kind": "idea", "title": "the forget gate", "ref": "gate"},
                {"kind": "bridge", "title": "a gate inside a recurrence step", "ref": "gated"},
                {"kind": "task", "title": "find the next state", "ref": "d1"},
                {"kind": "task", "title": "find the weight", "ref": "d2"},
                {"kind": "task", "title": "a gated step", "ref": "d3"},
                {"file": "Materials/week8-list.png", "kind": "exercise", "title": "a step by hand", "ref": "1"},
                {"file": "Materials/week8-list.png", "kind": "exercise", "title": "a step with no form named", "ref": "2"}],
            "links": [
                {"item": "bridge.gated", "uses": ["lec08.2.step", "lec08.5.gate"]},
                {"item": "task.d1", "uses": ["lec08.2.step.state"]},
                {"item": "task.d2", "uses": ["lec08.2.step.weight"]},
                {"item": "task.d3", "uses": ["bridge.gated"]},
                {"item": "week8-list.1", "uses": ["lec08.2.step.state"]},
                {"item": "week8-list.2", "uses": ["lec08.2.step"]}],
            "scope": [{"ref": "lec08", "state": "in"}, {"ref": "week8-list", "state": "in"}]}),
    )
    .unwrap();
    (store, folder)
}

fn plan_ways(store: &mut MapStore, folder: &Folder, blocks: serde_json::Value) {
    write_at(
        store,
        folder,
        100,
        json!({"action": "write", "target": "m", "blocks": blocks}),
    )
    .unwrap();
}

fn knowing(marks: crate::record::PlanEvidence) -> Evidence {
    Evidence {
        marks,
        ..Evidence::default()
    }
}

#[test]
fn every_way_an_idea_is_asked_is_listed_with_whether_it_was_tried_and_which_task_asks_it() {
    let (mut store, folder) = ways();
    plan_ways(
        &mut store,
        &folder,
        json!([{"title": "Steps", "tasks": ["task.d3"], "minutes": 20}]),
    );
    let map = Map::load(&store.conn).unwrap();
    let none = knowing(marks(&[], &[]));
    let read = super::forms_value(&map, &none, "m", true).unwrap();
    assert_eq!((&read["forms"], &read["bridges"]), (&json!(3), &json!(1)));
    assert_eq!(
        read["no_task"],
        json!([
            "lec08.2.step.state",
            "lec08.2.step.weight",
            "lec08.2.step.two"
        ])
    );
    assert_eq!(read["no_form_link"]["items"], json!(["week8-list.2"]));
    assert_eq!(read["ideas_with_one_form"], json!([]));
    let gate = read["ideas"]
        .as_array()
        .unwrap()
        .iter()
        .find(|idea| idea["id"] == "lec08.5.gate")
        .unwrap();
    assert_eq!(
        gate["asked_as"],
        json!([{"id": "bridge.gated", "title": "a gate inside a recurrence step", "state": "in task.d3 (block 1)"}]),
        "a bridge stands under each idea it joins"
    );

    let short = super::forms_value(&map, &none, "m", false).unwrap();
    let rows = short["ideas"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|idea| idea["asked_as"].as_array().unwrap());
    for row in rows {
        let waits = short["no_task"].as_array().unwrap().contains(&row["id"]);
        assert_eq!(
            row["title"].is_string(),
            waits,
            "the tutor's read names only the forms still without a task: {row}"
        );
    }

    let through = knowing(marks(&[("lec08.2", true, 50)], &[("week8-list.1", 60)]));
    let read = super::forms_value(&map, &through, "m", true).unwrap();
    assert_eq!(read["tried"], 1, "{read}");
    assert_eq!(
        read["no_task"],
        json!(["lec08.2.step.weight", "lec08.2.step.two"]),
        "an answer to an exercise that uses a form tries the form, and nothing else"
    );
    let counts = super::target_counts(&map, &through, "m");
    assert_eq!(
        counts["items"], 7,
        "three forms, the bridge, the gate and two exercises: {counts}"
    );
    assert_eq!(counts["asked_by_no_planned_task"], 2, "{counts}");
    write(
        &mut store,
        &folder,
        json!({"action": "write", "items": [
            {"id": "lec08.2.step", "knowledge_type": "skill"},
            {"id": "lec08.2.step.two", "knowledge_type": "causal"}]}),
    )
    .unwrap();
    let typed = Map::load(&store.conn).unwrap();
    assert_eq!(
        ["lec08.2.step.weight", "lec08.2.step.two"].map(|id| typed.knowledge_type(id)),
        [Some("skill"), Some("causal")],
        "a form is the kind of knowledge its idea is unless it says otherwise"
    );

    write(
        &mut store,
        &folder,
        json!({"action": "write", "target": "m", "scope": [
            {"ref": "lec08.2.step.two", "state": "cut", "reason": "two steps in a row, said to be off this test"}]}),
    )
    .unwrap();
    let map = Map::load(&store.conn).unwrap();
    let read = super::forms_value(&map, &through, "m", true).unwrap();
    assert_eq!(read["no_task"], json!(["lec08.2.step.weight"]));
    assert_eq!(read["cut"], 1);

    let target = map.target("m").unwrap();
    let plan = super::render::plan_page(&map, &through, target, day());
    for line in [
        "Ways the ideas are asked: 3 forms and 1 bridge. Tried: 1. Cut: 1. Never tried and in no open block: 1.",
        "| `lec08.2.step` | one recurrence step | `lec08.1` Language models | in 4 ways below |",
        "| `lec08.2.step.state` | Form: the next state is asked | `lec08.1` Language models | tried | tried through `week8-list.1` |",
        "| `lec08.2.step.weight` | Form: an input weight is asked | `lec08.1` Language models | no task yet | never asked |",
        "| `bridge.gated` | Bridge: a gate inside a recurrence step |",
    ] {
        assert!(plan.contains(line), "{line}\n{plan}");
    }
    let page = super::render::map_page(&map, &through, target, day());
    for line in [
        "    - `lec08.2.step` one recurrence step (idea, skill)",
        "      - `lec08.2.step.weight` an input weight is asked (form). never asked, no task",
    ] {
        assert!(page.contains(line), "{line}\n{page}");
    }
}

#[test]
fn an_answer_to_a_problem_that_joins_two_forms_tries_both_and_an_answer_on_an_idea_tries_no_other()
{
    let (mut store, folder) = ways();
    write(
        &mut store,
        &folder,
        json!({"action": "write",
               "items": [{"kind": "bridge", "title": "a weight, then two steps", "ref": "both"},
                         {"kind": "task", "title": "both at once", "ref": "d5"}],
               "links": [{"item": "bridge.both", "uses": ["lec08.2.step.weight", "lec08.2.step.two"]},
                         {"item": "task.d5", "uses": ["bridge.both"]},
                         {"item": "lec08.5.gate", "uses": ["lec08.2.step.state"]}]}),
    )
    .unwrap();
    let map = Map::load(&store.conn).unwrap();
    let on_both = marks(&[], &[("task.d5", 60)]);
    for form in ["bridge.both", "lec08.2.step.weight", "lec08.2.step.two"] {
        assert_eq!(
            super::facts::tried_by(&map, &on_both, form),
            ["task.d5"],
            "{form}"
        );
    }
    let on_the_gate = marks(&[("lec08.5.gate", false, 60)], &[]);
    assert!(
        super::facts::tried_by(&map, &on_the_gate, "lec08.2.step.state").is_empty(),
        "a form the gate rests on was not asked when the gate was"
    );
}

#[test]
fn a_task_is_dropped_for_another_only_when_everything_it_asks_is_asked() {
    let (mut store, folder) = ways();
    write(
        &mut store,
        &folder,
        json!({"action": "write",
               "items": [{"kind": "task", "title": "a weight and a gate", "ref": "d6"},
                         {"kind": "task", "title": "another weight", "ref": "d7"}],
               "links": [{"item": "task.d6", "uses": ["lec08.2.step.weight", "lec08.5.gate", "lec08.2.step"]},
                         {"item": "task.d7", "uses": ["lec08.2.step.weight"]}]}),
    )
    .unwrap();
    plan_ways(
        &mut store,
        &folder,
        json!([{"title": "Steps", "tasks": ["task.d7"], "minutes": 20}]),
    );
    let none = marks(&[], &[]);
    let covered = |store: &MapStore, marks: &crate::record::PlanEvidence| {
        super::facts::asked_by_others(&Map::load(&store.conn).unwrap(), "m", marks, "task.d6")
    };
    assert!(
        !covered(&store, &none),
        "the other task asks the weight and never the gate, an idea with no form of its own"
    );
    assert!(covered(&store, &marks(&[("lec08.5.gate", false, 60)], &[])));
    plan_ways(
        &mut store,
        &folder,
        json!([{"title": "Steps", "tasks": ["task.d7", "task.d3"], "minutes": 40}]),
    );
    assert!(
        covered(&store, &none),
        "the gated step asks the gate through its bridge, and the idea a form belongs to needs no task of its own"
    );
}

#[test]
fn a_bridge_is_in_scope_with_the_ideas_it_joins_and_has_their_larger_share() {
    let (mut store, folder) = ways();
    let map = Map::load(&store.conn).unwrap();
    assert!(map.in_scope("m").items.contains(&"bridge.gated".to_owned()));
    let topics = super::facts::topics(&map, "m");
    let share = |item: &str| topics[item].share;
    assert_eq!(
        share("bridge.gated"),
        share("lec08.1").max(share("lec08.4"))
    );
    assert_eq!(share("week8-list.1"), share("lec08.1"));
    assert_eq!(topics["week8-list.1"].id, topics["lec08.1"].id);
    write(
        &mut store,
        &folder,
        json!({"action": "write", "target": "m", "scope": [
            {"ref": "lec08.4", "state": "cut", "reason": "the gates are not on this test"}]}),
    )
    .unwrap();
    let map = Map::load(&store.conn).unwrap();
    assert!(!map.in_scope("m").items.contains(&"bridge.gated".to_owned()));
    let alone = write(
        &mut store,
        &folder,
        json!({"action": "write", "items": [{"file": "lec08", "kind": "form", "title": "a form of nothing"}]}),
    );
    assert!(
        alone
            .unwrap_err()
            .contains("the idea it is one way of asking")
    );
}

#[test]
fn a_block_that_closes_with_a_task_never_answered_hands_it_to_the_next_open_block() {
    let (mut store, folder) = ways();
    plan_ways(
        &mut store,
        &folder,
        json!([
            {"title": "Steps", "tasks": ["task.d1", "task.d2", "week8-list.1"], "minutes": 45},
            {"title": "Gates", "tasks": ["task.d3"], "minutes": 20, "opens_with": "question"}]),
    );
    let known = marks(
        &[("lec08.2.step.state", true, 200)],
        &[("task.d1", 200), ("week8-list.1", 210)],
    );
    let close = |store: &mut MapStore, n: u32, known: &crate::record::PlanEvidence| {
        write_knowing(
            store,
            &folder,
            300,
            known,
            json!({"action": "write", "target": "m", "blocks_done": [{"n": n, "done": "2026-11-20", "spent": 30}]}),
        )
        .unwrap()
    };
    let first = close(&mut store, 1, &known);
    assert_eq!(
        first["rolled_forward"]["tasks"],
        json!([{"task": "task.d2", "title": "find the weight", "from": "Steps", "to_block": 2, "to": "Gates"}])
    );
    let map = Map::load(&store.conn).unwrap();
    let blocks = &map.blocks["m"];
    assert_eq!(blocks[0].tasks, ["task.d1", "week8-list.1"]);
    assert_eq!(blocks[1].tasks, ["task.d2", "task.d3"]);
    assert_eq!((blocks[0].minutes, blocks[1].minutes), (Some(30), Some(35)));
    assert_eq!(
        map.planned["m"]["task.d2"], 100,
        "it keeps the time it was planned"
    );
    let page = super::render::plan_page(
        &map,
        &knowing(known.clone()),
        map.target("m").unwrap(),
        day(),
    );
    assert!(
        page.contains("`task.d2` find the weight. Uses `lec08.2.step.weight`. Moved here from \"Steps\", which closed on 2026-11-20 without it"),
        "{page}"
    );

    let last = close(&mut store, 2, &known);
    assert_eq!(last["rolled_forward"]["tasks"][0]["to_block"], 3, "{last}");
    let map = Map::load(&store.conn).unwrap();
    let added = &map.blocks["m"][2];
    assert_eq!(added.title, "Not done yet: Gates");
    assert_eq!(added.tasks, ["task.d2", "task.d3"]);
    assert_eq!(added.minutes, Some(35));
    assert_eq!(added.opens_with.as_deref(), Some("question"));
    assert!(added.done.is_none());
}

#[test]
fn a_block_nobody_timed_is_not_given_the_minutes_of_one_task_as_its_own() {
    let (mut store, folder) = ways();
    plan_ways(
        &mut store,
        &folder,
        json!([
            {"title": "Steps", "tasks": ["task.d1", "task.d2"], "minutes": 40},
            {"title": "Gates", "tasks": ["task.d3"]}]),
    );
    write_knowing(
        &mut store,
        &folder,
        300,
        &marks(&[("lec08.2.step.state", true, 200)], &[("task.d1", 200)]),
        json!({"action": "write", "target": "m", "blocks_done": [{"n": 1, "done": "2026-11-20"}]}),
    )
    .unwrap();
    let map = Map::load(&store.conn).unwrap();
    assert_eq!(map.blocks["m"][1].tasks, ["task.d2", "task.d3"]);
    assert_eq!(
        map.blocks["m"][1].minutes, None,
        "twenty minutes for both tasks would read as an estimate and start a re-plan at forty"
    );
}

#[test]
fn a_task_cut_or_passed_on_evidence_stays_in_the_block_that_closed() {
    let (mut store, folder) = ways();
    plan_ways(
        &mut store,
        &folder,
        json!([{"title": "Steps", "tasks": ["task.d1", "task.d2"], "minutes": 40}]),
    );
    write(
        &mut store,
        &folder,
        json!({"action": "write", "target": "m", "scope": [
            {"ref": "lec08.2.step.weight", "state": "cut", "reason": "finding a weight is off this test"}]}),
    )
    .unwrap();
    let closed = write_knowing(
        &mut store,
        &folder,
        300,
        &marks(&[("lec08.2.step.state", true, 200)], &[]),
        json!({"action": "write", "target": "m", "blocks_done": [{"n": 1, "done": "2026-11-20"}]}),
    )
    .unwrap();
    assert!(closed.get("rolled_forward").is_none(), "{closed}");
    assert_eq!(Map::load(&store.conn).unwrap().blocks["m"].len(), 1);
}

#[test]
fn what_a_new_schedule_leaves_out_is_named_until_it_is_placed_or_cut() {
    let (mut store, folder) = ways();
    plan_ways(
        &mut store,
        &folder,
        json!([
            {"title": "Steps", "sections": ["lec08.1"], "tasks": ["task.d1", "task.d2"], "minutes": 40},
            {"title": "Generation", "sections": ["lec08.6"], "minutes": 20},
            {"title": "Gates", "tasks": ["task.d3"], "minutes": 20}]),
    );
    let known = marks(&[], &[("task.d1", 200)]);
    let left = |store: &MapStore, known: &crate::record::PlanEvidence| {
        let map = Map::load(&store.conn).unwrap();
        super::left_out(&map, &knowing(known.clone()), "m", Vec::new())
            .map(|value| {
                value["items"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|row| {
                        format!(
                            "{} {} {}",
                            row["what"].as_str().unwrap(),
                            row["id"].as_str().unwrap(),
                            row["from"].as_str().unwrap()
                        )
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
    };
    assert_eq!(left(&store, &known), Vec::<String>::new());
    let replan = |store: &mut MapStore, value: serde_json::Value| {
        let mut request = json!({"action": "write", "target": "m"});
        for (key, part) in value.as_object().unwrap() {
            request[key] = part.clone();
        }
        write_knowing(store, &folder, 300, &known, request).unwrap()
    };
    replan(
        &mut store,
        json!({"blocks": [{"title": "Gates", "tasks": ["task.d3"], "minutes": 30}]}),
    );
    let missing = [
        "task task.d2 Steps",
        "form lec08.2.step.weight Steps",
        "section lec08.1 Steps",
        "section lec08.6 Generation",
    ];
    assert_eq!(left(&store, &known), missing);
    replan(
        &mut store,
        json!({"blocks": [{"title": "Gates again", "tasks": ["task.d3"], "minutes": 30}]}),
    );
    assert_eq!(
        left(&store, &known),
        missing,
        "a second schedule forgets nothing"
    );

    replan(
        &mut store,
        json!({"items": [{"kind": "task", "title": "another weight", "ref": "d4"}],
               "links": [{"item": "task.d4", "uses": ["lec08.2.step.weight"]}],
               "blocks": [{"title": "Gates", "tasks": ["task.d3", "task.d4"], "minutes": 30}]}),
    );
    assert_eq!(
        left(&store, &known),
        ["section lec08.6 Generation"],
        "another task on the same form takes the place of the old one"
    );
    let page = super::render::plan_page(
        &Map::load(&store.conn).unwrap(),
        &knowing(known.clone()),
        Map::load(&store.conn).unwrap().target("m").unwrap(),
        day(),
    );
    assert!(
        page.contains("- `lec08.6` Text generation (section, from \"Generation\")"),
        "{page}"
    );
    write(
        &mut store,
        &folder,
        json!({"action": "write", "target": "m", "scope": [
            {"ref": "lec08.6", "state": "cut", "reason": "text generation is not on this test"}]}),
    )
    .unwrap();
    assert_eq!(left(&store, &known), Vec::<String>::new());
}

#[test]
fn a_task_on_the_same_idea_does_not_stand_in_for_a_form_the_plan_dropped() {
    let (mut store, folder) = course();
    let mut request = drills();
    request["action"] = json!("write");
    request["target"] = json!("m");
    request["blocks"] = json!([{"title": "Steps", "tasks": ["task.d2", "task.d1"], "minutes": 40}]);
    write_at(&mut store, &folder, 100, request).unwrap();
    write_at(
        &mut store,
        &folder,
        200,
        json!({"action": "write", "target": "m",
               "blocks": [{"title": "Steps", "tasks": ["task.d1"], "minutes": 40}]}),
    )
    .unwrap();
    let map = Map::load(&store.conn).unwrap();
    let left = super::left_out(&map, &Evidence::default(), "m", Vec::new()).unwrap();
    assert_eq!(left["items"][0]["id"], "task.d2", "{left}");
}

#[test]
fn an_answer_to_a_part_of_a_question_answers_the_question() {
    let (mut store, folder) = ways();
    write(
        &mut store,
        &folder,
        json!({"action": "write", "items": [
            {"kind": "task", "title": "a longer step", "ref": "d2-long"},
            {"kind": "task", "title": "a gated step, asked again", "ref": "d30"}]}),
    )
    .unwrap();
    let map = Map::load(&store.conn).unwrap();
    for (reference, answers) in [
        ("task.d3.a", true),
        ("task.d3a", true),
        ("task.d3(ii)", true),
        ("task.d3.2", true),
        ("task.d3-redo", false),
        ("task.d30", false),
        ("task.d3-again", false),
        ("task.d", false),
    ] {
        let known = marks(&[], &[(reference, 200)]);
        assert_eq!(
            super::facts::answered_at(&map, &known, "task.d3").is_some(),
            answers,
            "{reference}"
        );
    }
    let known = marks(&[], &[("task.d2-long", 200)]);
    assert_eq!(super::facts::answered_at(&map, &known, "task.d2"), None);
}

#[test]
fn a_task_a_new_schedule_replaced_with_another_on_the_same_form_does_not_come_back() {
    let (mut store, folder) = ways();
    let closed = json!({"title": "Steps", "tasks": ["task.d1", "task.d2"], "minutes": 40, "done": "2026-11-20"});
    write(
        &mut store,
        &folder,
        json!({"action": "write", "items": [{"kind": "task", "title": "another weight", "ref": "d4"}],
               "links": [{"item": "task.d4", "uses": ["lec08.2.step.weight"]}]}),
    )
    .unwrap();
    let mut replan = |next: &[&str]| {
        write_knowing(
            &mut store,
            &folder,
            300,
            &marks(&[], &[("task.d1", 200)]),
            json!({"action": "write", "target": "m",
                   "blocks": [closed, {"title": "Gates", "tasks": next, "minutes": 20}]}),
        )
        .unwrap()
    };
    let replaced = replan(&["task.d3", "task.d4"]);
    assert!(replaced.get("rolled_forward").is_none(), "{replaced}");
    let dropped = replan(&["task.d3"]);
    assert_eq!(
        dropped["rolled_forward"]["tasks"][0]["task"], "task.d2",
        "{dropped}"
    );
}

#[test]
fn a_move_that_reads_the_record_refuses_a_record_a_later_version_wrote() {
    let (mut store, folder) = course();
    std::fs::create_dir_all(folder.root.join(".magnesium")).unwrap();
    rusqlite::Connection::open(folder.root.join(".magnesium/record.sqlite"))
        .unwrap()
        .execute_batch(&format!(
            "CREATE TABLE meta(key TEXT PRIMARY KEY, value TEXT NOT NULL);
             INSERT INTO meta VALUES('version', '{}');
             CREATE TABLE tasks(task_no INTEGER PRIMARY KEY, ref TEXT);
             CREATE TABLE answers(answer_no INTEGER PRIMARY KEY, ref TEXT, task_no INTEGER);
             CREATE TABLE answer_items(answer_no INTEGER, item TEXT);
             INSERT INTO answers VALUES(1, 'warm-up', NULL);
             INSERT INTO answer_items VALUES(1, 'old-name');",
            crate::record::store::VERSION + 1
        ))
        .unwrap();
    let refused = write(
        &mut store,
        &folder,
        json!({"action": "write", "move_items": {"old-name": "lec08.1"}}),
    )
    .unwrap_err();
    assert!(
        refused.contains("written by a newer Magnesium"),
        "{refused}"
    );
}
