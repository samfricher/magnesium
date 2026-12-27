use std::fs;

use rusqlite::Connection;
use serde_json::{Value, json};

use crate::support::TestEnvironment;
use crate::support::mcp::McpClient;
use crate::support::sources::{
    Course, PdfLine, eventually, open_index, pdf_with, source_test_guard, write_source,
};

const LESSONS: usize = 200;
const IN_BACKGROUND: &[(&str, &str)] = &[("MAGNESIUM_NO_BACKGROUND_INDEX", "0")];

fn write_lessons(environment: &TestEnvironment) {
    for lesson in 0..LESSONS {
        write_source(
            &environment.workspace,
            &format!("notes/lesson-{lesson:03}.md"),
            format!("# Lesson {lesson}\n\nSpaced retrieval note {lesson}.\n"),
        );
    }
}

fn indexed(environment: &TestEnvironment, pattern: &str) -> usize {
    open_index(environment)
        .query_row(
            "SELECT count(*) FROM source_manifest
             WHERE display_path LIKE ?1 AND index_status = 'indexed'",
            [pattern],
            |row| row.get::<_, u32>(0),
        )
        .unwrap() as usize
}

fn wait_for_lessons(environment: &TestEnvironment) {
    eventually("every lesson is indexed", || {
        indexed(environment, "notes/lesson-%") == LESSONS
    });
}

#[test]
fn one_search_leads_to_a_fully_indexed_folder() {
    let mut course = Course::new(&[]);
    write_lessons(&course.environment);
    let first = course.search(json!({"query": "spaced retrieval"}));
    assert_ne!(first["coverage"], "complete", "{first}");
    wait_for_lessons(&course.environment);
    let then = course.search_when_read(json!({"query": "spaced retrieval"}));
    let readable = then["files"]["readable"].as_u64().unwrap();
    assert!(readable > LESSONS as u64, "{then}");
    assert_eq!(then["files"]["indexed"], readable, "{then}");
    course.close();
}

#[test]
fn a_search_during_the_first_read_waits_and_finds_the_file_that_answers_it() {
    let _one = source_test_guard();
    let environment = TestEnvironment::study();
    let line = |at: i64| PdfLine {
        size: 10,
        y: 760 - at % 720,
        text: "the walrus theorem",
    };
    let pages = (0..10).map(|_| (0..2_000).map(line).collect());
    let book = pdf_with(&pages.collect::<Vec<_>>(), &[]);
    write_source(&environment.workspace, "book.pdf", book);
    let mut client = McpClient::spawn(&environment, IN_BACKGROUND);
    client.initialize();
    let found = client.call_value(2, "search_sources", json!({"query": "walrus theorem"}));
    assert_eq!(found["hits"][0]["path"], "book.pdf", "{found}");
    assert_eq!(found["files"]["waiting"], 0, "{found}");
    client.close_cleanly();
}

#[test]
fn init_indexes_the_folder_before_any_search() {
    let _one = source_test_guard();
    let environment = TestEnvironment::new();
    write_lessons(&environment);
    let output = environment
        .command()
        .env("MAGNESIUM_NO_BACKGROUND_INDEX", "0")
        .args(["init", "--json"])
        .output()
        .unwrap();
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["indexing"], true, "{report}");
    wait_for_lessons(&environment);
}

#[test]
fn a_damaged_index_is_built_again_after_init() {
    let _one = source_test_guard();
    let environment = TestEnvironment::study();
    write_lessons(&environment);
    environment.json(&["_internal", "index"]);
    let path = environment.control("index/source-search.sqlite");
    let index = Connection::open(&path).unwrap();
    let (page, size): (u32, u32) = index
        .query_row(
            "SELECT rootpage, page_size FROM sqlite_schema, pragma_page_size
             WHERE name = 'source_candidates'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    drop(index);
    let mut bytes = fs::read(&path).unwrap();
    bytes[((page - 1) * size) as usize..(page * size) as usize].fill(0);
    fs::write(&path, bytes).unwrap();
    environment.run(&["init"]);
    environment.json(&["_internal", "index"]);
    let found: String = open_index(&environment)
        .query_row("PRAGMA quick_check(1)", [], |row| row.get(0))
        .unwrap();
    assert_eq!(found, "ok");
    assert_eq!(indexed(&environment, "notes/lesson-%"), LESSONS);
}

#[test]
fn a_running_server_keeps_up_with_the_folder_without_a_search() {
    let course = Course::with_env(&[("notes/early.md", b"early\n")], IN_BACKGROUND);
    eventually("the first file is indexed", || {
        indexed(&course.environment, "notes/early.md") == 1
    });
    write_lessons(&course.environment);
    wait_for_lessons(&course.environment);
    course.write("notes/early.md", "edited afterwards\n");
    eventually("the edit is indexed", || {
        let body: String = course
            .index()
            .query_row(
                "SELECT coalesce(max(body), '') FROM source_candidates
                 WHERE manifest_id = (SELECT manifest_id FROM source_manifest
                     WHERE display_path = 'notes/early.md')",
                [],
                |row| row.get(0),
            )
            .unwrap();
        body == "edited afterwards\n"
    });
    fs::remove_file(course.folder().join("notes/early.md")).unwrap();
    eventually("the deleted file is gone", || {
        indexed(&course.environment, "notes/early.md") == 0
    });
    course.close();
}

#[cfg(unix)]
#[test]
fn a_pdf_whose_reading_is_cut_short_is_tried_again_and_again_after_a_restart() {
    use std::process::Command;

    use crate::support::sources::{paths, pdf_that_takes_minutes};

    let mut course = Course::with_env(
        &[
            ("a slow.pdf", &pdf_that_takes_minutes()),
            ("notes.md", b"walrus\n"),
        ],
        IN_BACKGROUND,
    );
    let stop_the_reader = |course: &Course, seconds: &str| {
        let server = course.client.child.id().to_string();
        let reader = format!("_internal extract-pdf {seconds}");
        eventually("the PDF is being read", || {
            Command::new("pkill")
                .args(["-KILL", "-P", &server, "-f", &reader])
                .status()
                .unwrap()
                .success()
        });
    };
    let status = |course: &Course| -> String {
        let sql = "SELECT index_status FROM source_manifest WHERE source_kind = 'pdf'";
        course.index().query_row(sql, [], |row| row.get(0)).unwrap()
    };
    stop_the_reader(&course, "3");
    let found = course.search(json!({"query": "walrus"}));
    assert_eq!(paths(&found), ["notes.md"]);
    assert!(found["still_reading"].is_string(), "{found}");
    assert_eq!(status(&course), "pending");
    stop_the_reader(&course, "15");
    eventually("the PDF is given up", || status(&course) == "failed");
    let found = course.search(json!({"query": "walrus"}));
    assert!(found["still_reading"].is_null(), "{found}");
    let mut again = McpClient::spawn(&course.environment, IN_BACKGROUND);
    again.initialize();
    std::mem::replace(&mut course.client, again).close_cleanly();
    stop_the_reader(&course, "3");
    course.close();
}

#[cfg(unix)]
#[test]
fn closing_the_server_stops_the_pdf_it_is_reading() {
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    use crate::support::sources::pdf_that_takes_minutes;

    let mut course = Course::new(&[("textbook.pdf", &pdf_that_takes_minutes())]);
    course.search(json!({"query": "textbook"}));
    let McpClient {
        mut child,
        stdin,
        stdout,
    } = course.client;
    let server = child.id().to_string();
    let mut extractor = String::new();
    eventually("the server reads the PDF", || {
        let found = Command::new("pgrep")
            .args(["-P", &server, "-f", "_internal extract-pdf"])
            .output()
            .unwrap();
        extractor = String::from_utf8(found.stdout).unwrap().trim().to_owned();
        !extractor.is_empty()
    });
    drop(stdin);
    let closed = Instant::now();
    eventually("the server exits", || child.try_wait().unwrap().is_some());
    assert!(closed.elapsed() < Duration::from_secs(1));
    drop(stdout);
    let alive = Command::new("kill")
        .args(["-0", &extractor])
        .stderr(Stdio::null())
        .status()
        .unwrap();
    assert!(!alive.success(), "the PDF reader outlived the server");
}
