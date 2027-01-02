use crate::support::TestEnvironment;
use crate::support::sources::{PdfLine, pdf, pdf_with, write_source};
use serde_json::Value;
use std::fs;
#[cfg(unix)]
use std::os::unix::fs::symlink;
use std::path::Path;

fn searchable(e: &TestEnvironment, folder: &Path, paths: &[&str]) -> Vec<Value> {
    let output = e
        .command_in(folder)
        .args(["searchable", "--"])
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
    let e = TestEnvironment::study();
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
        &e.workspace,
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
            (false, Some("left_out")),
            (false, Some("missing")),
            (false, Some("outside")),
        ]
    );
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
fn only_a_pdf_is_called_a_scan_and_a_missing_folder_is_not_called_outside() {
    let e = TestEnvironment::study();
    let page = b"<html><body>\n<h1>Tides</h1><p>two a day</p></body></html>";
    let files: &[(&str, &[u8], Option<&str>)] = &[
        ("page.html", page, None),
        ("notes.md", b"\n# Tides\n\ntwo a day\n", None),
        ("marks.csv", b"caf\xe9,3\n", None),
        ("no pages.pdf", &pdf(&[]), Some("scanned")),
        ("one scan.pdf", &pdf(&["Tides", ""]), Some("partly_scanned")),
    ];
    for (name, bytes, _) in files {
        add(&e, name, bytes);
    }
    let mut paths = files.iter().map(|(name, ..)| *name).collect::<Vec<_>>();
    paths.push("no such folder/notes.md");
    let found = searchable(&e, &e.workspace, &paths);
    let found: Vec<_> = found.iter().map(|file| file["reason"].as_str()).collect();
    let mut expected: Vec<_> = files.iter().map(|(.., reason)| *reason).collect();
    expected.push(Some("missing"));
    assert_eq!(found, expected);
}

#[test]
fn a_note_named_for_a_key_that_holds_one_is_left_out() {
    let e = TestEnvironment::study();
    add(&e, "answer key.md", b"# Key\nsk9Qm2xV7bLt4RwZ8nYp3KdHc6\n");
    let files = searchable(&e, &e.workspace, &["answer key.md"]);
    assert_eq!(files[0]["reason"], "left_out");
    let detail = files[0]["detail"].as_str().unwrap();
    assert!(detail.contains("password or key"), "{detail}");
}

#[cfg(unix)]
#[test]
fn an_ignore_file_that_cannot_be_read_stops_search_and_a_linked_one_counts() {
    let e = TestEnvironment::study();
    add(&e, "diary.md", b"private\n");
    let ignore = e.control("magnesiumignore");
    let ask = || searchable(&e, &e.workspace, &["diary.md"])[0]["reason"].clone();
    let rules = e.root.join("shared rules");
    fs::write(&rules, "diary.md\n").unwrap();
    let _ = fs::remove_file(&ignore);
    symlink(&rules, &ignore).unwrap();
    assert_eq!(ask(), "left_out");
    fs::remove_file(&rules).unwrap();
    let output = e
        .command()
        .args(["searchable", "diary.md"])
        .output()
        .unwrap();
    assert!(!output.status.success(), "{output:?}");
}

#[test]
fn a_folder_not_set_up_yet_is_judged_by_the_rules_it_will_have() {
    let e = TestEnvironment::new();
    let bare = e.root.join("bare");
    fs::create_dir_all(bare.join("Study/materials")).unwrap();
    fs::write(bare.join("Study/materials/scan.pdf"), pdf(&[""])).unwrap();
    fs::write(bare.join("Study/materials/notes.md"), "Bayes").unwrap();
    fs::write(bare.join("Study/materials/key ideas.md"), "Bayes").unwrap();
    fs::write(bare.join("Study/materials/api token.md"), "Bayes").unwrap();
    let files = searchable(
        &e,
        &bare,
        &[
            "Study/materials/scan.pdf",
            "Study/materials/notes.md",
            "Study/materials/key ideas.md",
            "Study/materials/api token.md",
        ],
    );
    let reasons: Vec<Option<&str>> = files.iter().map(|file| file["reason"].as_str()).collect();
    assert_eq!(reasons, [Some("scanned"), None, None, Some("name_word")]);
    assert_eq!(files[3]["word"], "token");
    assert!(!bare.join(".magnesium").exists(), "it set nothing up");
}
