use crate::support::sources::{PdfLine, pdf, pdf_with, write_source};
use crate::support::{TestEnvironment, v2};
use serde_json::Value;
use std::fs;

fn searchable(e: &TestEnvironment, paths: &[&str]) -> Vec<Value> {
    let output = e
        .command()
        .arg("searchable")
        .arg("--json")
        .args(paths)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    value["files"].as_array().unwrap().clone()
}

fn add(e: &TestEnvironment, name: &str, bytes: &[u8]) {
    write_source(&e.workspace, name, bytes);
}

#[test]
fn a_pdf_with_text_is_read_whatever_its_name_and_a_scan_is_not() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    add(&e, "Study/stats/week4.pdf", &pdf(&["Bayes rule prior"]));
    add(&e, "Study/stats/scan.pdf", &pdf(&[""]));
    add(
        &e,
        "Study/stats/answer-key.pdf",
        &pdf(&["Bayes rule prior"]),
    );
    add(&e, "Study/stats/notes.txt", b"posterior");
    add(&e, "Study/stats/slides.pptx", b"x");
    let page = vec![PdfLine {
        size: 18,
        y: 720,
        text: "Bayes rule prior",
    }];
    let bookmark = [("password: hunter2walrus", 0)];
    add(
        &e,
        "Study/stats/bookmark.pdf",
        &pdf_with(&[page], &bookmark),
    );

    let files = searchable(
        &e,
        &[
            "Study/stats/week4.pdf",
            "Study/stats/scan.pdf",
            "Study/stats/answer-key.pdf",
            "Study/stats/notes.txt",
            "Study/stats/slides.pptx",
            "Study/stats/bookmark.pdf",
            "Study/stats/missing.pdf",
            "../outside.pdf",
        ],
    );
    let reasons: Vec<(bool, Option<&str>)> = files
        .iter()
        .map(|f| (f["searchable"].as_bool().unwrap(), f["reason"].as_str()))
        .collect();
    assert_eq!(
        reasons,
        [
            (true, None),
            (false, Some("scanned")),
            (true, None),
            (true, None),
            (false, Some("unsupported_type")),
            (false, Some("secret_content")),
            (false, Some("missing")),
            (false, Some("outside")),
        ]
    );
    assert_eq!(files[0]["pages"], 1);
    assert_eq!(files[1]["pages_without_text"], 1);
    assert!(
        files[1]["detail"]
            .as_str()
            .unwrap()
            .contains("cannot be searched"),
        "{}",
        files[1]
    );
}

#[test]
fn a_word_in_the_name_leaves_a_text_file_out() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    add(
        &e,
        "Study/stats/notes.txt",
        b"the posterior is proportional to prior times likelihood",
    );
    add(
        &e,
        "Study/stats/tokens.txt",
        b"the posterior is proportional to prior times likelihood",
    );
    let files = searchable(&e, &["Study/stats/notes.txt", "Study/stats/tokens.txt"]);
    assert_eq!(files[0]["searchable"], true);
    assert_eq!(files[1]["searchable"], false);
    assert_eq!(files[1]["word"], "tokens");
}

#[test]
fn it_changes_nothing_in_the_study_folder() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    add(&e, "Study/stats/week4.pdf", &pdf(&["Bayes rule prior"]));
    let listing = |e: &TestEnvironment| {
        let mut names = Vec::new();
        let mut stack = vec![e.workspace.clone()];
        while let Some(dir) = stack.pop() {
            for entry in fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    stack.push(path);
                } else {
                    let modified = fs::metadata(&path).unwrap().modified().unwrap();
                    names.push((path, modified));
                }
            }
        }
        names.sort();
        names
    };
    let before = listing(&e);
    let _ = searchable(&e, &["Study/stats/week4.pdf"]);
    assert_eq!(before, listing(&e));
}

#[test]
fn text_form_says_what_search_cannot_read() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    add(&e, "Study/stats/scan.pdf", &pdf(&[""]));
    let output = e
        .command()
        .args(["searchable", "Study/stats/scan.pdf"])
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "Study/stats/scan.pdf: left out of search. It is a scan with no text, so its text cannot be searched.\n"
    );
}

#[test]
fn a_folder_not_set_up_yet_is_judged_by_the_rules_it_will_have() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    let bare = e.root.join("bare");
    fs::create_dir_all(bare.join("Study/materials")).unwrap();
    fs::write(bare.join("Study/materials/scan.pdf"), pdf(&[""])).unwrap();
    fs::write(bare.join("Study/materials/notes.md"), "Bayes").unwrap();
    fs::write(bare.join("Study/materials/key ideas.md"), "Bayes").unwrap();
    fs::write(bare.join("Study/materials/api token.md"), "Bayes").unwrap();
    let output = e
        .command_in(&bare)
        .args([
            "searchable",
            "--json",
            "--",
            "Study/materials/scan.pdf",
            "Study/materials/notes.md",
            "Study/materials/key ideas.md",
            "Study/materials/api token.md",
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    let reasons: Vec<Option<&str>> = value["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|file| file["reason"].as_str())
        .collect();
    assert_eq!(reasons, [Some("scanned"), None, None, Some("name_word")]);
    assert!(!bare.join(".magnesium").exists(), "it set nothing up");
}
