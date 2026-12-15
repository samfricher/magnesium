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
        let root = std::env::temp_dir().join(crate::learner::store::new_id("map-test").unwrap());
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
    let index = folder.root.join(".magnesium/index/none.sqlite");
    let source = Source {
        root: &folder.root,
        index: &index,
        now_ms,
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
               "items": [{"kind": "task", "title": "Write a sampling loop", "ref": "d1"}],
               "links": [{"item": "task.d1", "uses": ["lec08.6", "lec08.2"]}],
               "scope": [{"ref": "lec08", "state": "in"}],
               "blocks": [{"title": "Language models", "sections": ["lec08.1"], "tasks": ["task.d1"], "minutes": 30, "opens_with": "test"}],
               "carried": [{"idea": "lec08.3", "by": "task.d1"}]}),
    )
    .unwrap();
    let map = Map::load(&store.conn).unwrap();
    let plan = super::facts::planned(&map, "midterm-2");
    let unasked = map
        .in_scope("midterm-2")
        .items
        .into_iter()
        .filter(|id| map.is_leaf(id) && !plan.asked(id))
        .collect::<Vec<_>>();
    assert_eq!(unasked, vec!["lec08.5"]);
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
               "scope": [{"ref": "lec08", "state": "in"}],
               "blocks": [{"title": "Language models", "sections": ["lec08.1"], "minutes": 30}]}),
    )
    .unwrap();
    let map = Map::load(&store.conn).unwrap();
    let target = map.target("midterm-2").unwrap();
    let page = super::render::plan_page(&map, &Evidence::default(), target, day());
    let plan_dir = folder.root.join("Study/midterm-2");
    std::fs::create_dir_all(&plan_dir).unwrap();
    std::fs::write(plan_dir.join("plan.md"), &page).unwrap();
    assert_eq!(
        crate::digest::plan_test_date(&folder.root, "midterm-2"),
        NaiveDate::from_ymd_opt(2026, 11, 20)
    );
    assert!(page.contains("| When | 2026-11-20 (Fri) 16:00 |"));
    assert!(page.contains("| 1 | Language models |"));
    assert!(
        page.contains(
            "- If it is Monday to Friday at 08:00, then I work the next block at my desk."
        )
    );
    assert!(
        page.contains("| `lec08.5` | LSTM Math | `lec08.4` LSTM | no task yet | never asked |")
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
fn a_task_inside_a_section_leaves_the_section_counted() {
    let (mut store, folder) = course();
    write(
        &mut store,
        &folder,
        json!({"action": "write", "target": "m", "scope": [{"ref": "lec08", "state": "in"}],
        "items": [{"parent": "lec08.6", "kind": "task", "title": "sample a sequence"}]}),
    )
    .unwrap();
    let map = Map::load(&store.conn).unwrap();
    let leaves = map
        .in_scope("m")
        .items
        .into_iter()
        .filter(|id| map.is_leaf(id))
        .collect::<Vec<_>>();
    assert_eq!(leaves, vec!["lec08.2", "lec08.3", "lec08.5", "lec08.6"]);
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
    assert!(!super::facts::planned(&map, "m").asked("lec08.2"));
    write(
        &mut store,
        &folder,
        json!({"action": "write", "target": "m", "blocks": [{"title": "b", "tasks": ["task.a"]}]}),
    )
    .unwrap();
    let map = Map::load(&store.conn).unwrap();
    assert!(super::facts::planned(&map, "m").asked("lec08.2"));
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
        {"ref": "lec08", "state": "cut", "reason": "lecture 8, after this test"}]}),
    )
    .unwrap();
    let map = Map::load(&store.conn).unwrap();
    let cut = map
        .in_scope("m")
        .cut
        .into_iter()
        .filter(|id| map.is_leaf(id))
        .count();
    assert_eq!(cut, 4);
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
    let outside = std::env::temp_dir().join(crate::learner::store::new_id("map-outside").unwrap());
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
    let listed = super::facts::listed(&map, "m");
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
        counts["asked_by_no_planned_task"], 3,
        "the two unlinked exercises and the one heading no task asks: {counts}"
    );
    let page =
        super::render::plan_page(&map, &Evidence::default(), map.target("m").unwrap(), day());
    assert!(
        page.contains("in reserve: other tasks ask what it uses"),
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
fn a_block_is_named_when_its_first_task_has_less_reach_than_another_and_a_paper_is_left_alone() {
    let (mut store, folder) = course();
    let mut request = drills();
    request["action"] = json!("write");
    request["target"] = json!("m");
    request["blocks"] = json!([
        {"title": "Bottom up", "tasks": ["task.d2", "task.d3", "task.d1"], "minutes": 30},
        {"title": "From the top", "tasks": ["task.d1", "task.d2"], "minutes": 30},
        {"title": "A tie", "tasks": ["task.d2", "task.d3"], "minutes": 30},
        {"title": "Timed paper", "tasks": ["task.d4", "task.d1"], "minutes": 50, "opens_with": "paper"}]);
    write(&mut store, &folder, request).unwrap();
    let map = Map::load(&store.conn).unwrap();
    let named = super::facts::first_task_not_top(&map, "m");
    assert_eq!(named.len(), 1);
    assert_eq!(
        (
            named[0].n,
            named[0].first.as_str(),
            named[0].first_uses,
            named[0].top.as_str(),
            named[0].top_uses
        ),
        (1, "task.d2", 1, "task.d1", 3)
    );
    write(
        &mut store,
        &folder,
        json!({"action": "write", "target": "m", "blocks_done": [{"n": 1, "done": "2026-11-20", "spent": 30}]}),
    )
    .unwrap();
    let map = Map::load(&store.conn).unwrap();
    assert!(
        super::facts::first_task_not_top(&map, "m").is_empty(),
        "a block already done is not judged"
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
