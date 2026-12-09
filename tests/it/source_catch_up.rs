use std::fs;
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use rusqlite::{Connection, OpenFlags};
use serde_json::json;

use crate::support::TestEnvironment;
use crate::support::mcp::McpClient;
use crate::support::v2::init;

const LESSONS: i64 = 200;

#[test]
fn one_search_leads_to_a_fully_indexed_folder() {
    let _one_source_test = crate::support::sources::source_test_guard();
    let environment = TestEnvironment::from_fixture("basic").unwrap();
    init(&environment);
    let notes = environment.workspace.join("notes");
    fs::create_dir_all(&notes).unwrap();
    for index in 0..LESSONS {
        fs::write(
            notes.join(format!("lesson-{index:03}.md")),
            format!("# Lesson {index}\n\nSpaced retrieval note {index}.\n"),
        )
        .unwrap();
    }
    let mut client = McpClient::spawn(&environment, true);
    client.initialize();
    let first = client.call_value(2, "search_sources", json!({"query": "spaced retrieval"}));
    assert_ne!(
        first["coverage"], "complete",
        "one search indexed the whole folder, so this proves nothing: {first}"
    );

    let index = environment
        .workspace
        .join(crate::support::CONTROL_DIR)
        .join("index/source-search.sqlite");
    let deadline = Instant::now() + Duration::from_secs(30);
    while lesson_progress(&index) != Some((LESSONS, false)) {
        assert!(
            Instant::now() < deadline,
            "without more searches, (indexed lessons, scan in progress) stayed {:?}",
            lesson_progress(&index)
        );
        thread::sleep(Duration::from_millis(50));
    }
    for id in 3.. {
        let next = client.call_value(id, "search_sources", json!({"query": "spaced retrieval"}));
        if next["coverage"] == "complete" {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the indexed folder never reported complete coverage: {next}"
        );
    }
    client.close_cleanly();
}

#[test]
fn init_indexes_the_folder_before_any_search() {
    let _one_source_test = crate::support::sources::source_test_guard();
    let environment = TestEnvironment::from_fixture("basic").unwrap();
    write_lessons(&environment);
    let output = environment
        .command()
        .env("MAGNESIUM_NO_BACKGROUND_INDEX", "0")
        .args(["init", "--json"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["indexing"], "started", "{report}");
    wait_for_every_lesson(&environment, "init");
}

#[test]
fn a_lesson_start_indexes_the_folder_without_a_search() {
    let _one_source_test = crate::support::sources::source_test_guard();
    let environment = TestEnvironment::from_fixture("basic").unwrap();
    init(&environment);
    write_lessons(&environment);
    let mut client = McpClient::spawn_with_env(
        &environment,
        true,
        &[("MAGNESIUM_NO_BACKGROUND_INDEX", "0")],
    );
    client.initialize();
    wait_for_every_lesson(&environment, "a server start");
    let found = client.call_value(2, "search_sources", json!({"query": "spaced retrieval"}));
    let readable = found["files"]["readable"].as_i64().unwrap();
    assert!(readable >= LESSONS, "{found}");
    assert_eq!(found["files"]["indexed"], readable, "{found}");
    assert!(
        found["files"]["summary"]
            .as_str()
            .unwrap()
            .starts_with(&format!(
                "{readable} of {readable} readable files are indexed"
            )),
        "{found}"
    );
    client.close_cleanly();
}

#[test]
fn a_file_written_while_the_server_runs_is_indexed_without_a_search_or_another_scan() {
    let _one_source_test = crate::support::sources::source_test_guard();
    let environment = TestEnvironment::from_fixture("basic").unwrap();
    init(&environment);
    write_lessons(&environment);
    let mut client = McpClient::spawn_with_env(
        &environment,
        true,
        &[("MAGNESIUM_NO_BACKGROUND_INDEX", "0")],
    );
    client.initialize();
    wait_for_every_lesson(&environment, "a server start");
    let notes = environment.workspace.join("notes");
    let index = environment
        .workspace
        .join(crate::support::CONTROL_DIR)
        .join("index/source-search.sqlite");

    fs::write(notes.join("settled.md"), "# Settled\n\nNothing here.\n").unwrap();
    let settled = wait_for_indexed(&index, "notes/settled.md", None);

    fs::write(
        notes.join("eigenvalues.md"),
        "# Eigenvalues\n\nThe characteristic polynomial gives each eigenvalue.\n",
    )
    .unwrap();
    let first = wait_for_indexed(&index, "notes/eigenvalues.md", None);
    assert_eq!(
        scan_generation(&index),
        Some((settled.1, false)),
        "indexing one new file took a scan of the folder"
    );

    for id in 2..7 {
        let found = client.call_value(
            id,
            "search_sources",
            json!({"query": "characteristic polynomial"}),
        );
        assert!(
            found["hits"]
                .as_array()
                .unwrap()
                .iter()
                .any(|hit| hit["path"] == "notes/eigenvalues.md"),
            "{found}"
        );
        assert_eq!(found["coverage"], "complete", "{found}");
    }

    fs::write(
        notes.join("eigenvalues.md"),
        "# Eigenvalues\n\nA diagonalizable matrix has a basis of eigenvectors.\n",
    )
    .unwrap();
    wait_for_indexed(&index, "notes/eigenvalues.md", Some(&first.0));
    let edited = client.call_value(
        7,
        "search_sources",
        json!({"query": "diagonalizable basis"}),
    );
    assert!(
        edited["hits"]
            .as_array()
            .unwrap()
            .iter()
            .any(|hit| hit["path"] == "notes/eigenvalues.md"),
        "{edited}"
    );
    assert_eq!(
        scan_generation(&index),
        Some((settled.1, false)),
        "searching a watched folder started a scan of it"
    );
    client.close_cleanly();
}

fn wait_for_indexed(index: &Path, path: &str, after: Option<&str>) -> (String, i64) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let read = indexed_content(index, path);
        if let (Some(content), Some((generation, false))) = (&read, scan_generation(index))
            && after != Some(content.as_str())
        {
            return (content.clone(), generation);
        }
        assert!(
            Instant::now() < deadline,
            "with no search, {path} stayed at {read:?} and the scan at {:?}",
            scan_generation(index)
        );
        thread::sleep(Duration::from_millis(10));
    }
}

fn indexed_content(index: &Path, path: &str) -> Option<String> {
    let connection = Connection::open_with_flags(
        index,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .ok()?;
    connection
        .query_row(
            "SELECT content_sha256 FROM source_manifest
             WHERE display_path = ?1 AND present = 1 AND index_status = 'indexed'",
            [path],
            |row| row.get(0),
        )
        .ok()
}

fn scan_generation(index: &Path) -> Option<(i64, bool)> {
    let connection = Connection::open_with_flags(
        index,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .ok()?;
    connection
        .query_row(
            "SELECT generation, EXISTS(SELECT 1 FROM source_reconciliation_state)
             FROM source_index_metadata WHERE singleton = 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .ok()
}

fn write_lessons(environment: &TestEnvironment) {
    let notes = environment.workspace.join("notes");
    fs::create_dir_all(&notes).unwrap();
    for index in 0..LESSONS {
        fs::write(
            notes.join(format!("lesson-{index:03}.md")),
            format!("# Lesson {index}\n\nSpaced retrieval note {index}.\n"),
        )
        .unwrap();
    }
}

fn wait_for_every_lesson(environment: &TestEnvironment, after: &str) {
    let index = environment
        .workspace
        .join(crate::support::CONTROL_DIR)
        .join("index/source-search.sqlite");
    let deadline = Instant::now() + Duration::from_secs(30);
    while lesson_progress(&index) != Some((LESSONS, false)) {
        assert!(
            Instant::now() < deadline,
            "after {after}, with no search, (indexed lessons, scan in progress) stayed {:?}",
            lesson_progress(&index)
        );
        thread::sleep(Duration::from_millis(50));
    }
}

fn lesson_progress(index: &Path) -> Option<(i64, bool)> {
    let connection = Connection::open_with_flags(
        index,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .ok()?;
    connection
        .query_row(
            "SELECT
                 (SELECT count(*) FROM source_manifest
                  WHERE display_path LIKE 'notes/lesson-%' AND present = 1
                    AND index_status = 'indexed'),
                 EXISTS(SELECT 1 FROM source_reconciliation_state)",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .ok()
}

#[cfg(unix)]
#[test]
fn closing_the_server_during_catch_up_stops_its_pdf_extractor() {
    let _one_source_test = crate::support::sources::source_test_guard();
    let environment = TestEnvironment::from_fixture("basic").unwrap();
    init(&environment);
    fs::create_dir_all(environment.workspace.join("slides")).unwrap();
    fs::write(
        environment.workspace.join("slides/textbook.pdf"),
        long_pdf(),
    )
    .unwrap();
    let mut client = McpClient::spawn(&environment, true);
    client.initialize();
    client.call_value(2, "search_sources", json!({"query": "textbook"}));

    let server = client.child.id();
    let deadline = Instant::now() + Duration::from_secs(30);
    let extractor = loop {
        if let Some(pid) = pdf_extractors(server).first() {
            break *pid;
        }
        assert!(
            Instant::now() < deadline,
            "catch-up never started a PDF extractor"
        );
        thread::sleep(Duration::from_millis(5));
    };
    let McpClient {
        mut child,
        stdin,
        stdout,
    } = client;
    assert!(
        alive(extractor),
        "the extractor finished before the server was closed"
    );
    drop(stdin);
    let closed = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if closed.elapsed() >= Duration::from_secs(1) {
            child.kill().unwrap();
            panic!("the server did not exit within a second of its input closing");
        }
        thread::sleep(Duration::from_millis(5));
    };
    drop(stdout);
    assert!(status.success(), "{status}");
    assert!(!alive(extractor), "the PDF extractor outlived the server");
}

#[cfg(unix)]
fn pdf_extractors(server: u32) -> Vec<u32> {
    let output = std::process::Command::new("pgrep")
        .args(["-P", &server.to_string(), "-f", "_internal extract-pdf"])
        .output()
        .unwrap();
    String::from_utf8_lossy(&output.stdout)
        .split_whitespace()
        .filter_map(|pid| pid.parse().ok())
        .collect()
}

#[cfg(unix)]
fn alive(pid: u32) -> bool {
    std::process::Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap()
        .success()
}

#[cfg(unix)]
fn long_pdf() -> Vec<u8> {
    use pdf_extract::{Document, Object, Stream, content::Content, content::Operation, dictionary};

    let mut document = Document::with_version("1.5");
    let pages_id = document.new_object_id();
    let font_id = document
        .add_object(dictionary! {"Type"=>"Font", "Subtype"=>"Type1", "BaseFont"=>"Helvetica"});
    let resources_id = document.add_object(dictionary! {"Font"=>dictionary! {"F1"=>font_id}});
    let pages = (0..2_000)
        .map(|page| {
            let mut operations = vec![
                Operation::new("BT", vec![]),
                Operation::new("Tf", vec![Object::Name(b"F1".to_vec()), 10.into()]),
                Operation::new("TL", vec![12.into()]),
                Operation::new("Td", vec![40.into(), 760.into()]),
            ];
            operations.extend((0..45).map(|line| {
                Operation::new(
                    "'",
                    vec![Object::string_literal(format!(
                        "page {page} line {line} recursion base case induction proof lemma"
                    ))],
                )
            }));
            operations.push(Operation::new("ET", vec![]));
            let content = Content { operations }.encode().unwrap();
            let content_id = document.add_object(Stream::new(dictionary! {}, content));
            Object::Reference(document.add_object(dictionary! {
                "Type"=>"Page", "Parent"=>pages_id, "Contents"=>content_id,
                "Resources"=>resources_id, "MediaBox"=>vec![0.into(),0.into(),612.into(),792.into()],
            }))
        })
        .collect::<Vec<_>>();
    document.objects.insert(
        pages_id,
        Object::Dictionary(dictionary! {"Type"=>"Pages", "Kids"=>pages, "Count"=>2_000}),
    );
    let catalog_id = document.add_object(dictionary! {"Type"=>"Catalog", "Pages"=>pages_id});
    document.trailer.set("Root", catalog_id);
    let mut bytes = Vec::new();
    document.save_to(&mut bytes).unwrap();
    bytes
}
