use serde_json::{Value, json};

use crate::support::sources::{Course, PdfLine, pdf, pdf_with};

fn lines(course: &mut Course, path: &str, start: u32, end: u32) -> Value {
    course.sources(json!({"action": "inspect", "path": path,
        "anchor_start": start, "anchor_end": end}))
}

#[test]
fn a_passage_is_shown_by_its_own_line_numbers_and_never_past_the_cap() {
    let long = (1..=250)
        .map(|line| format!("line {line:03}\n"))
        .collect::<String>();
    let wide = "é".repeat(40_000);
    let mut course = Course::new(&[
        ("crlf.txt", "α first\r\nβ last\r\n".as_bytes()),
        ("empty.txt", b""),
        ("long.txt", long.as_bytes()),
        ("wide.txt", wide.as_bytes()),
    ]);
    assert_eq!(course.inspect("crlf.txt")["text"], "α first\r\nβ last\r\n");
    assert_eq!(course.inspect("empty.txt")["text"], "");
    let middle = lines(&mut course, "long.txt", 115, 125);
    let expected = long.split_inclusive('\n').skip(114).take(11);
    assert_eq!(middle["text"], expected.collect::<String>());
    let past = lines(&mut course, "long.txt", 249, u32::MAX);
    assert_eq!(past["text"], "line 249\nline 250\n");
    assert_eq!(past["last_anchor"], 250, "{past}");
    assert_eq!(lines(&mut course, "long.txt", 300, 310)["text"], "");
    let cut = course.inspect("wide.txt");
    assert_eq!(cut["truncated"], true);
    assert_eq!(cut["text"].as_str().unwrap().len(), 65_536);
    course.close();
}

#[test]
fn an_opened_file_is_shown_as_it_is_now() {
    let mut course = Course::new(&[("two.txt", b"first\n")]);
    assert_eq!(course.inspect("two.txt")["text"], "first\n");
    course.write("two.txt", "second\n");
    assert_eq!(course.inspect("two.txt")["text"], "second\n");
    std::fs::remove_file(course.folder().join("two.txt")).unwrap();
    assert_eq!(course.inspect("two.txt")["status"], "not_found");
    course.close();
}

#[test]
fn a_file_that_could_not_be_opened_is_read_once_it_can_be() {
    use std::os::unix::fs::PermissionsExt;
    let mut course = Course::new(&[("two.txt", b"two\n")]);
    let file = course.folder().join("two.txt");
    let allow = |mode| std::fs::set_permissions(&file, PermissionsExt::from_mode(mode)).unwrap();
    allow(0o000);
    assert_eq!(course.inspect("two.txt")["status"], "left_out");
    allow(0o600);
    assert_eq!(course.inspect("two.txt")["text"], "two\n");
    course.close();
}

#[test]
fn a_file_is_opened_by_its_exact_name_whatever_is_in_the_name() {
    let mut names = vec![
        "lesson draft".to_owned(),
        "learner's (draft) 100%_a".to_owned(),
        "données/étude α".to_owned(),
        "日本".repeat(40),
        (0..33)
            .map(|word| format!("w{word}"))
            .collect::<Vec<_>>()
            .join(" "),
    ];
    names.extend(["lesson\"draft".to_owned(), "lesson*draft".to_owned()]);
    let slides = pdf(&["cover", "the walrus theorem"]);
    let mut course = Course::new(&[]);
    for name in &names {
        course.write(&format!("{name}.txt"), format!("in {name}\n"));
        course.write(&format!("{name}.pdf"), &slides);
        let text = course.inspect(&format!("{name}.txt"));
        assert_eq!(text["text"], format!("in {name}\n"), "{text}");
        let page = course.sources(json!({"action": "inspect", "path": format!("{name}.pdf"),
            "anchor_kind": "page", "anchor_start": 2, "anchor_end": 2}));
        assert_eq!(page["text"], "the walrus theorem\n", "{page}");
        let scoped = course.search(json!({"query": "in", "path_prefix": format!("{name}.txt")}));
        assert_eq!(scoped["hits"][0]["path"], format!("{name}.txt"), "{scoped}");
    }
    course.close();
}

#[test]
fn a_reference_that_names_no_readable_place_is_refused_or_not_found() {
    let mut course = Course::new(&[("two.txt", b"two\n"), ("a.pdf", &pdf(&["x"]))]);
    for path in ["absent.txt", "https://example.com/paper.pdf"] {
        assert_eq!(course.inspect(path)["status"], "not_found");
    }
    for request in [
        json!({"path": "a\nb.txt"}),
        json!({"path": "../two.txt"}),
        json!({"path": "two.txt", "anchor_start": 0}),
        json!({"path": "two.txt", "anchor_start": 3, "anchor_end": 2}),
        json!({"path": "a.pdf", "anchor_kind": "line"}),
    ] {
        let mut request = request;
        request["action"] = json!("inspect");
        assert!(
            course.call("sources", request.clone()).is_err(),
            "{request}"
        );
    }
    course.close();
}

#[test]
fn a_pdf_page_is_shown_by_number_and_pages_without_text_are_named() {
    let slides = pdf(&["First page", "", "Third page"]);
    let mut course = Course::new(&[("slides.pdf", &slides)]);
    let view = course.inspect("slides.pdf");
    assert_eq!(view["pages_without_text"], json!([2]), "{view}");
    assert_eq!(view["anchor_kind"], "page");
    assert_eq!(
        lines(&mut course, "slides.pdf", 3, 3)["text"],
        "Third page\n"
    );
    course.close();
}

#[test]
fn the_course_map_says_that_a_scan_was_not_read_as_text() {
    let mut course = Course::new(&[("scan.pdf", &pdf(&[""]))]);
    course.read_everything();
    let files = json!([{"path": "scan.pdf"}]);
    let added = course.call("course_map", json!({"action": "add_files", "files": files}));
    let added = added.unwrap().to_string();
    assert!(added.contains("cannot read this file as text"), "{added}");
    course.close();
}

fn headings(view: &Value) -> Vec<(&str, u64, u64)> {
    view["sections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|section| {
            (
                section["heading"].as_str().unwrap(),
                section["anchor_start"].as_u64().unwrap(),
                section["anchor_end"].as_u64().unwrap(),
            )
        })
        .collect()
}

#[test]
fn sections_come_from_headings_bookmarks_or_the_title_on_each_slide() {
    let slide = |title: Option<&'static str>| {
        let line = |size, y, text| PdfLine { size, y, text };
        let mut lines = vec![line(9, 770, "Statistics 101 running header")];
        lines.extend(title.map(|title| line(22, 700, title)));
        lines.push(line(12, 640, "The body of the slide starts here"));
        lines.push(line(12, 620, "and carries on in the same size below"));
        lines
    };
    let deck = pdf_with(
        &[
            slide(Some("Toy Problem")),
            slide(Some("Pivotal quantity")),
            slide(None),
            slide(Some("Toy Problem")),
        ],
        &[],
    );
    let book = pdf_with(
        &[slide(None), slide(None), slide(None)],
        &[("Preface", 0), ("1. Sets", 1)],
    );
    let notes = "intro\n\n# Networks\n\n## Parity\n\nbody\n\n## Parity\n\ntwo\n\n# Wrap Up\n";
    let cell = |kind: &str, source: &str| json!({"cell_type": kind, "source": source});
    let code = "def fit():\n    \"\"\"\n    ```\n    fit()\n    \"\"\"\n# not a heading";
    let lab = json!({"cells": [
        cell("markdown", "# Setup"), cell("code", code), cell("markdown", "# Training"),
    ]})
    .to_string();
    let mut course = Course::new(&[
        ("lab.ipynb", lab.as_bytes()),
        (
            "week.tex",
            b"\\section{Limits}\n~~~indented\n\\section{Series}\n",
        ),
        ("deck.pdf", &deck),
        ("book.pdf", &book),
        ("notes.qmd", notes.as_bytes()),
        ("plain.txt", b"no headings\n"),
    ]);
    let mut sections = |path: &str| course.sources(json!({"action": "sections", "path": path}));
    let view = sections("deck.pdf");
    assert_eq!(
        headings(&view),
        [
            ("Toy Problem", 1, 1),
            ("Pivotal quantity", 2, 2),
            ("Toy Problem", 4, 4),
        ]
    );
    let view = sections("book.pdf");
    assert_eq!(headings(&view), [("Preface", 1, 1), ("1. Sets", 2, 3)]);
    let view = sections("notes.qmd");
    assert_eq!(
        headings(&view),
        [
            ("Networks", 3, 4),
            ("Networks > Parity", 5, 12),
            ("Wrap Up", 13, 13),
        ]
    );
    assert_eq!(view["anchor_kind"], "line", "{view}");
    let view = sections("plain.txt");
    assert_eq!(headings(&view), []);
    let view = sections("lab.ipynb");
    assert_eq!(headings(&view), [("Setup", 1, 11), ("Training", 12, 13)]);
    let view = sections("week.tex");
    assert_eq!(headings(&view), [("Limits", 1, 2), ("Series", 3, 3)]);
    course.close();
}
