use std::fs;

use rusqlite::Connection;
use serde_json::{Value, json};

use crate::support::TestEnvironment;
use crate::support::mcp::McpClient;
use crate::support::sources::{
    Course, PdfLine, eventually, open_index, pdf_that_takes_minutes, pdf_with, source_test_guard,
    write_source,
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
            "SELECT count(*) FROM files WHERE path LIKE ?1 AND state LIKE '{\"read\"%'",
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
    assert!(found["still_reading"].is_null(), "{found}");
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
        .args(["init"])
        .output()
        .unwrap();
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["indexing"], true, "{report}");
    wait_for_lessons(&environment);
}

#[test]
fn a_damaged_index_is_built_again() {
    let _one = source_test_guard();
    let environment = TestEnvironment::study();
    write_lessons(&environment);
    environment.json(&["_internal", "index"]);
    let path = environment.control("index/source-search.sqlite");
    let index = Connection::open(&path).unwrap();
    let (page, size): (u32, u32) = index
        .query_row(
            "SELECT rootpage, page_size FROM sqlite_schema, pragma_page_size
             WHERE name = 'passages'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    drop(index);
    let mut bytes = fs::read(&path).unwrap();
    bytes[((page - 1) * size) as usize..(page * size) as usize].fill(0);
    fs::write(&path, bytes).unwrap();
    let mut client = McpClient::spawn(&environment, &[]);
    client.initialize();
    let mut search = || {
        let request = json!({"query": "spaced retrieval note 7"});
        client.call_value(2, "search_sources", request)
    };
    let first = search();
    assert!(first["still_reading"].is_string(), "{first}");
    eventually("the lessons are read again with nothing more asked", || {
        indexed(&environment, "notes/lesson-%") == LESSONS
    });
    assert_eq!(search()["hits"][0]["path"], "notes/lesson-007.md");
    client.close_cleanly();
    let found: String = open_index(&environment)
        .query_row("PRAGMA quick_check(1)", [], |row| row.get(0))
        .unwrap();
    assert_eq!(found, "ok");
    assert_eq!(indexed(&environment, "notes/lesson-%"), LESSONS);
}

#[test]
fn a_file_added_during_a_lesson_is_known_to_the_very_next_call() {
    let mut course = Course::with_env(&[("notes/early.md", b"early\n")], IN_BACKGROUND);
    course.read_everything();
    write_lessons(&course.environment);
    course.write("notes/early.md", "edited afterwards\n");
    let map = json!({"action": "inventory"});
    let found = course.call("course_map", map).unwrap();
    assert_eq!(found["indexed"], "202 of 202 readable files", "{found}");
    assert_eq!(course.found("afterwards"), ["notes/early.md"]);
    course.close();
}

#[test]
fn small_files_are_read_at_once_beside_pdfs_that_take_minutes() {
    let book = pdf_that_takes_minutes();
    let small = pdf_with(
        &[vec![PdfLine {
            size: 10,
            y: 700,
            text: "a walrus slide",
        }]],
        &[],
    );
    let mut course = Course::new(&[("slides.pdf", &small)]);
    for name in ["one.pdf", "two.pdf", "three.pdf"] {
        course.write(name, &book);
    }
    assert_eq!(course.inspect("slides.pdf")["text"], "a walrus slide\n");
    course.write("late.md", "a late walrus\n");
    assert_eq!(course.inspect("late.md")["text"], "a late walrus\n");
    course.close();
}

#[cfg(unix)]
#[test]
fn closing_the_server_stops_the_pdf_it_is_reading() {
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    let mut course = Course::new(&[("textbook.pdf", &pdf_that_takes_minutes())]);
    course.write("notes.md", "walrus\n");
    let found = course.search(json!({"query": "walrus"}));
    assert_eq!(found["hits"][0]["path"], "notes.md", "{found}");
    assert!(found["still_reading"].is_string(), "{found}");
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
