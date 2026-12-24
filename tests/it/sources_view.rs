use serde_json::{Value, json};

use crate::support::CONTROL_DIR;
use crate::support::snapshot::{DatabaseSnapshot, RECORD_TABLES};
use crate::support::sources::{Course, PdfLine, fixture_hash, pdf, pdf_with, source_test_guard};

const TWO_LINES: &str = "first line\nlast line\n";

fn status(view: &Value) -> &str {
    view["coverage"]["status"].as_str().unwrap()
}

fn issues(view: &Value) -> Vec<(u64, u64, &str)> {
    view["coverage"]["range_issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|issue| {
            (
                issue["start"].as_u64().unwrap(),
                issue["end"].as_u64().unwrap(),
                issue["reason"].as_str().unwrap(),
            )
        })
        .collect()
}

fn shows_nothing(view: &Value) -> bool {
    view.get("excerpt").is_none() && view.get("original").is_none()
}

#[test]
fn an_inspected_passage_comes_with_its_place_its_original_and_what_is_missing() {
    let _one = source_test_guard();
    let mut course = Course::new(&[("notes/two.txt", TWO_LINES.as_bytes())]);
    let hash = fixture_hash(TWO_LINES);
    let store = course.folder().join(CONTROL_DIR).join("record.sqlite");
    let record = DatabaseSnapshot::capture(&store, RECORD_TABLES).unwrap();
    let request = json!({"action": "inspect", "path": "notes/two.txt", "content_sha256": hash,
        "anchor_kind": "line", "anchor_start": 2, "anchor_end": 4});
    let mut view = course.sources(request);
    let limits = view["extraction"]
        .as_object_mut()
        .unwrap()
        .remove("limits")
        .unwrap();
    assert_eq!(limits["response_original_bytes"], 65_536);
    assert!(view["authority"]["workspace_id"].is_string());
    view["authority"]
        .as_object_mut()
        .unwrap()
        .remove("workspace_id");
    let enhanced = view["extraction"]
        .as_object_mut()
        .unwrap()
        .remove("enhanced_extraction");
    assert!(enhanced.is_some());
    assert_eq!(
        view,
        json!({
            "schema_version": 1,
            "action": "inspect",
            "active": true,
            "preparation": "complete",
            "file": {
                "path": "notes/two.txt", "content_sha256": hash, "file_size": 21,
                "source_kind": "text",
            },
            "anchor": {
                "kind": "line", "physical_start": 2, "physical_end": 4,
                "display_label": "lines 2-4", "heading": null,
                "page_numbering": "physical_file_index_1_based; printed page numbers may differ and must never be substituted silently",
            },
            "authority": {"type": "original_source"},
            "extraction": {
                "method": "native-text/v1", "version": "native-text/v1", "text_layer_only": true,
                "note": "text-layer extraction only; figures, formulas, scanned pages and reading order are not guaranteed understood",
                "converter": null,
            },
            "coverage": {
                "status": "partial", "last_error": null, "missing_ranges": ["line 3-4"],
                "range_issues": [
                    {"kind": "line", "start": 3, "end": 4, "reason": "outside_known_extent"},
                ],
                "unknown_tail": false, "empty_source": false,
            },
            "basis": {"visual_analysis": false, "note": "No visual analysis was performed."},
            "excerpt": TWO_LINES,
            "excerpt_truncated": false,
            "excerpt_ranges": [{"kind": "line", "start": 1, "end": 2}],
            "original": {
                "encoding": "utf8", "line_start": 2, "line_end": 2, "total_lines": 2,
                "content_sha256": hash, "text": "last line", "truncated": false,
            },
        })
    );
    let whole = course.sources(json!({"action": "status", "path": "notes/two.txt"}));
    assert_eq!(status(&whole), "complete", "{whole}");
    assert_eq!(whole["anchor"]["display_label"], "lines 1 to end");
    assert!(shows_nothing(&whole), "{whole}");
    let rows: i64 = course
        .index()
        .query_row("SELECT count(*) FROM source_manifest", [], |row| row.get(0))
        .unwrap();
    assert_eq!(rows, 1, "opening one file indexed another");
    let after = DatabaseSnapshot::capture(&store, RECORD_TABLES).unwrap();
    assert_eq!(record, after, "reading a source changed the record");
    course.close();
}

#[test]
fn lines_are_counted_as_the_file_has_them_and_blank_text_is_never_called_read() {
    let _one = source_test_guard();
    let long = (1..=250)
        .map(|line| format!("line {line:03}\n"))
        .collect::<String>();
    let wide = "é".repeat(40_000);
    let mut course = Course::new(&[
        ("crlf.txt", "α first\r\nβ last\r\n".as_bytes()),
        ("open.txt", "α first\nβ last".as_bytes()),
        ("empty.txt", b""),
        ("blank.txt", "\u{2003}\u{a0}\n".as_bytes()),
        ("long.txt", long.as_bytes()),
        ("wide.txt", wide.as_bytes()),
    ]);
    for path in ["crlf.txt", "open.txt"] {
        let view = course.inspect(path);
        assert_eq!(view["original"]["text"], "α first\nβ last", "{view}");
        assert_eq!(view["original"]["total_lines"], 2, "{view}");
        assert_eq!(status(&view), "complete", "{view}");
    }
    let empty = course.inspect("empty.txt");
    assert_eq!(status(&empty), "partial", "{empty}");
    assert_eq!(empty["coverage"]["empty_source"], true, "{empty}");
    assert!(empty["original"].is_null(), "{empty}");
    let blank = course.inspect("blank.txt");
    assert_eq!(status(&blank), "text_unavailable", "{blank}");
    assert_eq!(issues(&blank), [(1, 1, "unreadable_extraction")]);
    let middle = course.sources(
        json!({"action": "inspect", "path": "long.txt", "anchor_start": 115, "anchor_end": 125}),
    );
    assert_eq!(status(&middle), "complete", "{middle}");
    assert_eq!(
        middle["original"]["text"],
        long.lines()
            .skip(114)
            .take(11)
            .collect::<Vec<_>>()
            .join("\n")
    );
    assert_eq!(
        middle["excerpt_ranges"],
        json!([
            {"kind": "line", "start": 1, "end": 120},
            {"kind": "line", "start": 113, "end": 232},
        ])
    );
    let past = course.sources(json!({"action": "inspect", "path": "long.txt",
        "anchor_start": 240, "anchor_end": u32::MAX}));
    assert_eq!(
        issues(&past),
        [(251, u64::from(u32::MAX), "outside_known_extent")]
    );
    let cut = course.inspect("wide.txt");
    assert_eq!(cut["original"]["truncated"], true);
    assert_eq!(cut["original"]["text"].as_str().unwrap().len(), 65_536);
    course.close();
}

#[test]
fn a_citation_of_a_changed_or_deleted_file_shows_nothing() {
    let _one = source_test_guard();
    let mut course = Course::new(&[("two.txt", TWO_LINES.as_bytes())]);
    let cited = json!({"action": "inspect", "path": "two.txt",
        "content_sha256": fixture_hash(TWO_LINES)});
    assert_eq!(status(&course.sources(cited.clone())), "complete");
    let changed = "First line\nlast line\n";
    course.write("two.txt", changed);
    let stale = course.sources(cited);
    assert_eq!(status(&stale), "stale", "{stale}");
    assert!(shows_nothing(&stale), "{stale}");
    assert_eq!(stale["current_content_sha256"], fixture_hash(changed));
    let fresh = course.inspect("two.txt");
    assert_eq!(fresh["original"]["text"], "First line\nlast line");
    std::fs::remove_file(course.folder().join("two.txt")).unwrap();
    let deleted = course.inspect("two.txt");
    assert_eq!(status(&deleted), "deleted", "{deleted}");
    assert!(shows_nothing(&deleted), "{deleted}");
    course.close();
}

#[test]
fn a_file_is_opened_by_its_exact_name_whatever_is_in_the_name() {
    let _one = source_test_guard();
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
    if cfg!(unix) {
        names.extend(["lesson\"draft".to_owned(), "lesson*draft".to_owned()]);
    }
    let slides = pdf(&["cover", "the walrus theorem"]);
    let mut course = Course::new(&[]);
    for name in &names {
        course.write(&format!("{name}.txt"), format!("in {name}\n"));
        course.write(&format!("{name}.pdf"), &slides);
        let text = course.inspect(&format!("{name}.txt"));
        assert_eq!(text["original"]["text"], format!("in {name}"), "{text}");
        let page = course.sources(json!({"action": "inspect", "path": format!("{name}.pdf"),
            "anchor_kind": "page", "anchor_start": 2, "anchor_end": 2}));
        assert_eq!(status(&page), "complete", "{page}");
        assert_eq!(page["excerpt"], "\n\nthe walrus theorem", "{page}");
        let scoped = course.search(json!({"query": "in", "path_prefix": format!("{name}.txt")}));
        assert_eq!(scoped["hits"][0]["path"], format!("{name}.txt"), "{scoped}");
    }
    course.close();
}

#[test]
fn a_reference_that_names_no_readable_place_is_refused_or_called_unknown() {
    let _one = source_test_guard();
    let mut course = Course::new(&[("two.txt", TWO_LINES.as_bytes()), ("a.pdf", &pdf(&["x"]))]);
    let unknown = course.inspect("absent.txt");
    assert_eq!(status(&unknown), "unknown", "{unknown}");
    assert!(shows_nothing(&unknown), "{unknown}");
    let web = course.inspect("https://example.com/paper.pdf");
    assert_eq!(web["authority"]["type"], "external_citation", "{web}");
    assert!(shows_nothing(&web), "{web}");
    for (request, reason) in [
        (json!({"path": "a\nb.txt"}), "invalid source path"),
        (json!({"path": "a".repeat(257)}), "invalid source path"),
        (json!({}), "must supply"),
        (json!({"path": "two.txt", "anchor_end": 2}), "ambiguous"),
        (json!({"path": "two.txt", "anchor_start": 0}), "1-based"),
        (
            json!({"path": "two.txt", "anchor_start": 3, "anchor_end": 2}),
            "1-based",
        ),
        (
            json!({"path": "two.txt", "anchor_kind": "row"}),
            "line or page",
        ),
        (
            json!({"path": "a.pdf", "anchor_kind": "line"}),
            "incompatible",
        ),
        (json!({"path": "two.txt", "content_sha256": "ab"}), "64"),
    ] {
        let mut request = request;
        request["action"] = json!("inspect");
        let error = course.call("sources", request.clone()).unwrap_err();
        assert!(error.contains(reason), "{request}: {error}");
    }
    course.close();
}

#[test]
fn a_pdf_page_is_shown_by_number_and_pages_without_text_are_named() {
    let _one = source_test_guard();
    let slides = pdf(&["First page", "", "Third page"]);
    let mut course = Course::new(&[
        ("slides.pdf", &slides),
        (
            "broken.pdf",
            b"%PDF-1.4 no parser accepts this ((((\x00\x01",
        ),
    ]);
    let hash = fixture_hash(&slides);
    let view = course.inspect("slides.pdf");
    assert_eq!(status(&view), "partial", "{view}");
    assert_eq!(issues(&view), [(2, 2, "unreadable_extraction")]);
    assert_eq!(view["anchor"]["kind"], "page");
    let mut page = |number: u32| {
        course.sources(json!({"action": "inspect", "path": "slides.pdf",
            "anchor_start": number, "anchor_end": number}))
    };
    let third = page(3);
    assert_eq!(status(&third), "complete", "{third}");
    assert_eq!(third["excerpt"], "\n\nThird page");
    assert_eq!(
        third["original"],
        json!({
            "encoding": "original_page_reference", "physical_page": 3,
            "display_label": "physical page 3", "content_sha256": hash, "file_size": slides.len(),
            "note": "inspect this physical page in the hashed original file; printed page numbers may differ",
        })
    );
    assert_eq!(status(&page(2)), "text_unavailable");
    let outside = page(4);
    assert_eq!(issues(&outside), [(4, 4, "outside_known_extent")]);
    assert!(outside["original"].is_null(), "{outside}");

    let broken = course.sources(
        json!({"action": "inspect", "path": "broken.pdf", "anchor_start": 1, "anchor_end": 1}),
    );
    assert_eq!(broken["preparation"], "pdf_content_failure", "{broken}");
    assert_eq!(status(&broken), "text_unavailable", "{broken}");
    assert_eq!(broken["original"]["physical_page"], 1, "{broken}");
    assert!(broken["coverage"]["last_error"].is_string(), "{broken}");
    course.close();
}

#[cfg(unix)]
#[test]
fn a_scan_is_read_by_the_chosen_converter_which_says_what_it_missed() {
    use std::os::unix::fs::PermissionsExt;

    let _one = source_test_guard();
    let scan = pdf(&["", "", ""]);
    let hash = fixture_hash(&scan);
    let folder = std::env::temp_dir().join(format!("magnesium-converter-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let worker = folder.join("converter.sh");
    let block = |page: u32| {
        json!({"anchor_kind": "page", "anchor_start": page, "anchor_end": page,
            "text": format!("Converted page {page}")})
    };
    let answer = json!({"version": 1, "method": "fixture", "method_version": "1",
        "source_sha256": hash, "blocks": [block(1), block(3)], "coverage": "partial",
        "missing": ["page 2"]})
    .to_string();
    let script = format!(
        "#!/bin/sh\ncat >'{}'\nprintf '%s\\n%s' 'MAGNESIUM_DOCS_V1 {}' '{answer}'\n",
        folder.join("request").display(),
        answer.len()
    );
    std::fs::write(&worker, script).unwrap();
    std::fs::set_permissions(&worker, std::fs::Permissions::from_mode(0o700)).unwrap();
    let mut course = Course::with_env(
        &[("scan.pdf", &scan)],
        &[
            ("MAGNESIUM_DOCS_WORKER", worker.to_str().unwrap()),
            ("MAGNESIUM_DOCS_WORKER_OPT_IN", "1"),
        ],
    );
    course.read_everything();
    let found = course.search(json!({"query": "converted"}));
    assert_eq!(found["hits"].as_array().unwrap().len(), 2, "{found}");
    let view = course.sources(
        json!({"action": "inspect", "path": "scan.pdf", "anchor_start": 1, "anchor_end": 3}),
    );
    assert_eq!(status(&view), "partial", "{view}");
    assert_eq!(issues(&view), [(2, 2, "missing_extraction")]);
    let converter = &view["extraction"]["converter"];
    assert_eq!(converter["method"], "fixture", "{view}");
    assert_eq!(converter["missing_ranges"], json!(["page 2"]), "{view}");
    let open = course.sources(json!({"action": "status", "path": "scan.pdf"}));
    assert_eq!(open["coverage"]["unknown_tail"], true, "{open}");
    let request = std::fs::read_to_string(folder.join("request")).unwrap();
    assert!(request.contains(&hash), "{request}");
    course.close();
    std::fs::remove_dir_all(folder).unwrap();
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
    let _one = source_test_guard();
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
    let mut course = Course::new(&[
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
    assert_eq!(view["untitled_anchors"], 1, "{view}");
    let view = sections("book.pdf");
    assert_eq!(headings(&view), [("Preface", 1, 1), ("1. Sets", 2, 3)]);
    let view = sections("notes.qmd");
    assert_eq!(
        headings(&view),
        [
            ("Networks", 3, 4),
            ("Networks > Parity", 5, 8),
            ("Networks > Parity", 9, 12),
            ("Wrap Up", 13, 13),
        ]
    );
    assert_eq!(view["anchor_kind"], "line", "{view}");
    let view = sections("plain.txt");
    assert_eq!(
        (&view["count"], &view["indexed"]),
        (&json!(0), &json!(true))
    );
    course.close();
}
