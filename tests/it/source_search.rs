use std::fs;
#[cfg(unix)]
use std::io::Write;
#[cfg(unix)]
use std::process::{Command, Stdio};
use std::sync::Barrier;
#[cfg(unix)]
use std::time::{Duration, Instant};

use pdf_extract::{Document, Object, content::Operation, dictionary};
use serde_json::{Value, json};

use crate::support::sources::{
    Course, eventually, open_index, paths, pdf, pdf_that_takes_minutes,
    search_words_match_the_passages, source_test_guard, with_operations, write_source,
};
use crate::support::{TestEnvironment, files_under, mcp::McpClient};

const KEY: &str = "sk9Qm2xV7bLt4RwZ8nYp3KdHc6";

fn file_states(course: &Course) -> Vec<(String, String, Option<String>)> {
    course
        .index()
        .prepare(
            "SELECT display_path, index_status, exclusion_reason FROM source_manifest
             WHERE index_status != 'deleted' ORDER BY display_path",
        )
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

fn private_files_hold(course: &Course, secret: &str) -> bool {
    files_under(&course.environment.control(""))
        .iter()
        .any(|path| {
            let bytes = fs::read(path).unwrap();
            bytes
                .windows(secret.len())
                .any(|window| window == secret.as_bytes())
        })
}

#[test]
fn course_files_are_read_and_private_generated_and_foreign_ones_are_left_out() {
    let marker = b"the walrus marker\n".as_slice();
    let utf16 = [0xff, 0xfe]
        .into_iter()
        .chain(
            "the walrus marker"
                .encode_utf16()
                .flat_map(u16::to_le_bytes),
        )
        .collect::<Vec<_>>();
    let binary = [marker, &[0, 1, 2, 3, 0, 0xff, 0xfe, 0x80, 0, 5]].concat();
    let slides = pdf(&["the walrus marker"]);
    let read: &[(&str, &[u8])] = &[
        ("notes.md", marker),
        ("Makefile", marker),
        ("week 3/key ideas.md", marker),
        ("week 3/answer-key.pdf", &slides),
        ("wide.txt", &utf16),
        ("data/table.zzz", marker),
        ("deep/kept/again.md", marker),
    ];
    let left_out: &[(&str, &[u8], Option<&str>)] = &[
        (".env", marker, Some("sensitive")),
        (".env.local", marker, Some("sensitive")),
        ("server.pem", marker, Some("sensitive")),
        ("id_rsa", marker, Some("sensitive")),
        ("api token.md", marker, Some("sensitive")),
        ("keys.json", marker, Some("sensitive")),
        (".ssh/readme.md", marker, None),
        ("node_modules/a/readme.md", marker, None),
        ("Build/readme.md", marker, None),
        ("other course/.git/HEAD", marker, None),
        ("other course/notes.md", marker, None),
        ("study folder/.magnesium/workspace.json", marker, None),
        ("study folder/notes.md", marker, None),
        ("package-lock.json", marker, Some("built_in")),
        ("._notes.md", marker, Some("built_in")),
        ("photo.png", marker, Some("unsupported")),
        ("program.bin", &binary, Some("unsupported")),
        ("drafts/old.md", marker, None),
        ("deep/skipped.log", marker, Some("magnesiumignore")),
        ("deep/a/b/last.md", marker, Some("magnesiumignore")),
        ("top.md", marker, Some("magnesiumignore")),
    ];
    let mut course = Course::new(read);
    for (path, bytes, _) in left_out {
        course.write(path, bytes);
    }
    course.write("deep/top.md", marker);
    course.write("deep/kept.log", marker);
    course.write(
        ".magnesium/magnesiumignore",
        "# not course text\ndrafts/\n*.log\n!kept.log\ndeep/**/last.md\n/top.md\n",
    );
    let huge = fs::File::create(course.folder().join("huge.txt")).unwrap();
    huge.set_len(16 * 1024 * 1024 + 1).unwrap();
    course.read_everything();

    let mut expected = read
        .iter()
        .map(|(path, _)| (*path).to_owned())
        .chain(["deep/kept.log".to_owned(), "deep/top.md".to_owned()])
        .collect::<Vec<_>>();
    expected.sort();
    let mut found = course.found("walrus marker");
    found.sort();
    assert_eq!(found, expected);
    let states = file_states(&course);
    for (path, _, reason) in left_out
        .iter()
        .chain(&[("huge.txt", marker, Some("too_large"))])
    {
        let state = states.iter().find(|(shown, ..)| shown == path);
        assert_eq!(
            state.map(|(_, status, reason)| (status.as_str(), reason.as_deref())),
            reason.map(|reason| ("excluded", Some(reason))),
            "{path}"
        );
        let view = course.inspect(path);
        assert_eq!(view["coverage"]["status"], "excluded", "{view}");
        assert!(!view.to_string().contains("walrus"), "{view}");
    }
    course.close();
}

#[cfg(unix)]
#[test]
fn links_and_paths_never_lead_out_of_the_folder() {
    use std::os::unix::fs::symlink;

    let mut course = Course::new(&[("notes.md", b"inside words\n")]);
    let outside = course.environment.root.join("outside");
    write_source(&outside, "diary.md", "outside words\n");
    symlink(outside.join("diary.md"), course.folder().join("link.md")).unwrap();
    symlink(&outside, course.folder().join("linked")).unwrap();
    course.read_everything();
    assert_eq!(course.found("words"), ["notes.md"]);
    for path in ["link.md", "linked/diary.md"] {
        let view = course.inspect(path);
        assert_eq!(view["coverage"]["status"], "excluded", "{view}");
        assert!(!view.to_string().contains("outside words"), "{view}");
    }
    let absolute = outside.join("diary.md").to_string_lossy().into_owned();
    for path in ["../outside/diary.md", "a/../../outside/diary.md", &absolute] {
        let error = course
            .call("sources", json!({"action": "inspect", "path": path}))
            .unwrap_err();
        assert!(error.contains("workspace-relative"), "{error}");
        let error = course
            .call(
                "search_sources",
                json!({"query": "words", "path_prefix": path}),
            )
            .unwrap_err();
        assert!(error.contains("workspace-relative"), "{error}");
    }
    course.close();
}

#[test]
fn a_file_that_holds_a_secret_is_never_stored_or_shown() {
    let secret = "hunter2walrus";
    let notebook = json!({"cells": [{"cell_type": "code", "outputs": [], "source": [
        format!("pass{}", "word"), format!(" = '{secret}'\n"),
    ]}]});
    let far = "x".repeat(64 * 1024 - 9);
    let files = [
        ("setup.md", format!("password: {secret}\n")),
        ("config.json", format!("{{\"api_key\" : \"{secret}\"}}\n")),
        ("aws.txt", format!("AWS_SECRET_ACCESS_KEY={secret}\n")),
        ("shell.txt", format!("export GITHUB_TOKEN={secret}\n")),
        ("log.txt", format!("Authorization: Bearer {secret}\n")),
        ("far.txt", format!("{far}\npassword={secret}\n")),
        ("marked.txt", format!("\u{feff}password: {secret}\n")),
        ("page.html", format!("<p>password: <b>{secret}</b></p>\n")),
        ("lab.ipynb", notebook.to_string()),
        (
            "ssh notes.txt",
            format!("-----BEGIN RSA PRIVATE KEY-----\n{secret}\n"),
        ),
        ("my keys.md", format!("The lab key is\n\n    `{KEY}`\n")),
    ];
    let mut course = Course::new(&[
        ("plain.md", b"A password is a secret word; walrus.\n"),
        ("key terms.md", b"Keyword: primary key. walrus\n"),
        ("parser.hs", b"token :: Parser a -> Parser a\n-- walrus\n"),
        ("lab.py", b"token = IDX[\"<BOS>\"]\n# walrus\n"),
    ]);
    course.write(
        "boundary.py",
        format!("{} let token = 'walrus9';\n", "x".repeat(64 * 1024 - 133)),
    );
    for (path, text) in &files {
        course.write(path, text);
    }
    course.write("slides.pdf", pdf(&["fine", &format!("password: {secret}")]));
    course.read_everything();
    let mut found = course.found("walrus");
    found.sort();
    assert_eq!(found, ["key terms.md", "lab.py", "parser.hs", "plain.md"]);
    assert_eq!(course.found("walrus9"), ["boundary.py"]);
    for path in files.iter().map(|(path, _)| *path).chain(["slides.pdf"]) {
        let view = course.inspect(path);
        assert_eq!(view["coverage"]["status"], "excluded", "{view}");
        assert!(view["file"]["content_sha256"].is_null(), "{view}");
        assert!(!view.to_string().contains(secret), "{view}");
        assert!(!view.to_string().contains(KEY), "{view}");
    }
    assert!(!private_files_hold(&course, secret));
    assert!(!private_files_hold(&course, KEY));

    course.write("plain.md", format!("token = {secret}\n"));
    let mut found = course.found("walrus");
    found.sort();
    assert_eq!(found, ["key terms.md", "lab.py", "parser.hs"]);
    assert!(course.found(secret).is_empty());
    course.close();
}

#[test]
fn an_edited_renamed_ignored_or_deleted_file_is_never_answered_from_its_old_text() {
    let mut course = Course::new(&[
        ("edited.md", b"an early otter\n"),
        ("renamed.md", b"a renamed otter\n"),
        ("Case.md", b"a cased otter\n"),
        ("ignored.md", b"an ignored otter\n"),
        ("deleted.md", b"a deleted otter\n"),
    ]);
    course.read_everything();
    assert_eq!(course.found("otter").len(), 5);
    course.write("edited.md", "a later beaver\n");
    fs::rename(
        course.folder().join("renamed.md"),
        course.folder().join("moved.md"),
    )
    .unwrap();
    fs::rename(
        course.folder().join("Case.md"),
        course.folder().join("case.md"),
    )
    .unwrap();
    course.write(".magnesium/magnesiumignore", "ignored.md\n");
    fs::remove_file(course.folder().join("deleted.md")).unwrap();
    let mut found = course.found("otter");
    found.sort();
    assert_eq!(found, ["case.md", "moved.md"]);
    course.write("edited.md", "a last badger\n");
    assert!(course.found("beaver").is_empty());
    assert_eq!(course.found("badger"), ["edited.md"]);

    fs::remove_file(course.folder().join(".magnesium/magnesiumignore")).unwrap();
    course.write("deleted.md", "a returned otter\n");
    let mut found = course.found("otter");
    found.sort();
    assert_eq!(found, ["case.md", "deleted.md", "ignored.md", "moved.md"]);
    search_words_match_the_passages(&course.environment);

    course.write(".magnesium/magnesiumignore", "a/../b\n");
    let error = course
        .call("search_sources", json!({"query": "otter"}))
        .unwrap_err();
    assert!(error.contains("magnesiumignore"), "{error}");
    course.close();
}

#[test]
fn the_passage_that_answers_the_question_comes_first() {
    let filler = |topic: &str| format!("Some words about {topic} and nothing else.\n").repeat(12);
    let index_page = (1..30)
        .map(|entry| format!("Entry {entry} on glaciers, {entry}\n"))
        .collect::<String>();
    let twin = "Moraines form where a retreating sheet of ice drops the gravel, sand and boulders that it had carried down.\n";
    let mut course = Course::new(&[]);
    for (path, text) in [
        (
            "Lectures/ice.md",
            format!(
                "# Ice\n\n{}\n## Glacier erosion\n\nA glacier carves a valley by plucking rock.\n",
                filler("weather")
            ),
        ),
        (
            "Lectures/rivers.md",
            format!("{}A river, unlike a glacier, cuts a V.\n", filler("rivers")),
        ),
        ("Lectures/moraine.md", format!("# Moraines\n\n{twin}")),
        ("Lectures/moraine copy.md", format!("# Moraines\n\n{twin}")),
        (
            "Lectures/till.md",
            "A moraine is made of till.\n".to_owned(),
        ),
        ("Books/index.txt", index_page),
        (
            "Study/unit/notes.md",
            "# Sediment load\n\nSediment load is what a stream carries.\n".to_owned(),
        ),
        (
            "Topics/unit/notes.md",
            "# Sediment load\n\nSediment load is what a stream carries.\n".to_owned(),
        ),
        (
            "code/tree.py",
            "def insert_sorted(items, value):\n    return items\n".to_owned(),
        ),
        (
            "code/use.py",
            format!("{}\n", "insert_sorted(items, 3)\n".repeat(6)),
        ),
        (
            "code/ops.hs",
            "apply f x = f <$> x\nboth f x = f <*> x\ncompose = (>>=)\n".to_owned(),
        ),
        (
            "Lectures/office.md",
            "The \u{fb01}rst di\u{fb00}erence is e\u{fb03}ciency.\n".to_owned(),
        ),
        (
            "Lectures/links.md",
            "# ice.md\n\nSee ice.md, then ice.md again.\n".to_owned(),
        ),
        (
            "Lectures/chance.md",
            format!("# Conditional independence\n\n{}", filler("chance").repeat(8)),
        ),
        (
            "Lectures/graphs.md",
            "# More conditional independence\n\nConditional independence, conditional independence.\n"
                .to_owned(),
        ),
        (
            "Assignments/a1.md",
            "Late work loses marks. Marks are lost each day.\n".to_owned(),
        ),
    ] {
        course.write(path, text);
    }
    course.read_everything();
    for (query, first) in [
        ("how do glaciers carve valleys", "Lectures/ice.md"),
        ("What does glacier erosion mean?", "Lectures/ice.md"),
        ("ice.md", "Lectures/ice.md"),
        ("Lectures/rivers.md", "Lectures/rivers.md"),
        ("glaciers", "Lectures/ice.md"),
        ("sediment load", "Topics/unit/notes.md"),
        ("conditional independence", "Lectures/chance.md"),
        ("insert_sorted", "code/tree.py"),
        ("insert sorted", "code/tree.py"),
        ("<$>", "code/ops.hs"),
        ("<*>", "code/ops.hs"),
        ("\"<*>\"", "code/ops.hs"),
        ("what does <*> do", "code/ops.hs"),
        ("first difference efficiency", "Lectures/office.md"),
        ("losing marks", "Assignments/a1.md"),
        ("plucki*", "Lectures/ice.md"),
    ] {
        let found = course.found(query);
        assert_eq!(
            found.first().map(String::as_str),
            Some(first),
            "{query}: {found:?}"
        );
    }
    assert_eq!(course.found("\"cuts a V\""), ["Lectures/rivers.md"]);
    let moraines = course.found("moraine");
    assert!(moraines[0].starts_with("Lectures/moraine"), "{moraines:?}");
    assert_eq!(moraines[1], "Lectures/till.md", "{moraines:?}");
    assert_eq!(course.found("glaciers").last().unwrap(), "Books/index.txt");
    let scoped = course.search(json!({"query": "glacier", "path_prefix": "Books"}));
    assert_eq!(paths(&scoped), ["Books/index.txt"]);
    let scoped = course.search(json!({"query": "glacier", "path_prefix": "Books/"}));
    assert_eq!(paths(&scoped), ["Books/index.txt"]);
    assert!(course.found("z*").is_empty());
    let long = (0..40).map(|at| format!("word{at} ")).collect::<String>();
    assert_eq!(
        course.found(&format!("\"cuts a V\" {long}")),
        ["Lectures/rivers.md"]
    );
    assert!(course.found("zeppelin").is_empty());

    let hit = &course.search(json!({"query": "glacier erosion", "limit": 1}))["hits"][0];
    assert_eq!(
        (
            &hit["anchor_kind"],
            &hit["anchor_start"],
            &hit["anchor_end"]
        ),
        (&json!("line"), &json!(16), &json!(18)),
        "{hit}"
    );
    assert_eq!(
        hit["snippet"],
        "## Glacier erosion\n\nA glacier carves a valley by plucking rock.\n"
    );
    course.close();
}

#[test]
fn a_question_out_of_bounds_is_refused_and_every_allowed_limit_is_taken() {
    let mut course = Course::new(&[("notes.md", b"end mark\n")]);
    for limit in [1, 64] {
        let found = course.search(json!({"query": "end mark", "limit": limit}));
        assert_eq!(paths(&found), ["notes.md"]);
    }
    for (request, reason) in [
        (json!({"query": "x", "limit": 65}), "bounds"),
        (json!({"query": "x", "limit": 0}), "bounds"),
        (json!({"query": " "}), "printable"),
        (json!({"query": "x".repeat(1_025)}), "printable"),
        (json!({"query": "an \"open phrase"}), "unterminated"),
        (json!({"query": "..."}), "terms"),
    ] {
        let error = course.call("search_sources", request).unwrap_err();
        assert!(error.contains(reason), "{error}");
    }
    course.close();
}

#[test]
fn one_broken_pdf_never_keeps_the_rest_from_being_read() {
    let undefined = |name: &str| Operation::new("gs", vec![Object::Name(name.into())]);
    let page = |text: &str| {
        let font = vec![Object::Name(b"F1".into()), 18.into()];
        [
            Operation::new("BT", vec![]),
            Operation::new("Tf", font),
            Operation::new("Td", vec![72.into(), 720.into()]),
            Operation::new("Tj", vec![Object::string_literal(text)]),
            Operation::new("ET", vec![]),
        ]
    };
    let fault = |text| [&page(text)[..], &[undefined("Missing")]].concat();
    let faulty = with_operations(
        &pdf(&["", "", ""]),
        &[
            &page("an early narwhal"),
            &fault("a cut narwhal"),
            &page("a late narwhal"),
        ],
    );
    let all_faulty = with_operations(
        &pdf(&["", ""]),
        &[&fault("an alpha gannet"), &fault("a beta gannet")],
    );
    let mut course = Course::new(&[
        ("all faulty.pdf", &all_faulty),
        (
            "a broken.pdf",
            b"%PDF-1.4 no parser accepts this ((((\x00\x01",
        ),
        ("b empty.pdf", b""),
        ("c bytes.md", b"caf\xe9 \xff\xfe\n"),
        ("faulty page.pdf", &faulty),
        ("lecture.pdf", &pdf(&["cover", "the walrus theorem"])),
        ("notes.md", b"walrus\n"),
    ]);
    course.read_everything();
    let found = course.search(json!({"query": "walrus theorem"}));
    assert_eq!(paths(&found), ["lecture.pdf", "notes.md"]);
    assert_eq!(found["hits"][0]["anchor_kind"], "page");
    assert_eq!(found["hits"][0]["anchor_start"], 2);
    let failed = found["files"]["cannot_read"]
        .as_array()
        .unwrap()
        .iter()
        .find(|group| group["kind"] == "failed")
        .unwrap();
    assert_eq!(failed["count"], 3, "{found}");
    assert_eq!(failed["examples"][0], "a broken.pdf", "{found}");
    let found = course.search(json!({"query": "narwhal"}));
    assert_eq!(paths(&found), ["faulty page.pdf"]);
    let mut pages = found["hits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|hit| hit["anchor_start"].as_u64().unwrap())
        .collect::<Vec<_>>();
    pages.sort_unstable();
    assert_eq!(pages, [1, 2, 3], "{found}");
    assert_eq!(course.found("gannet"), ["all faulty.pdf"]);
    course.close();
}

#[test]
fn pdf_text_drawn_flipped_or_turned_keeps_its_words_and_lines() {
    let page = |matrix: [i64; 4], positions: [(i64, i64); 3]| {
        let [a, b, c, d] = matrix;
        let mut operations = Vec::new();
        for ((x, y), word) in positions.into_iter().zip(["sample", "mean", "second"]) {
            let place = [a, b, c, d, x, y].map(Object::from).to_vec();
            operations.extend([
                Operation::new("BT", vec![]),
                Operation::new("Tf", vec![Object::Name(b"F1".into()), 10.into()]),
                Operation::new("Tm", place),
                Operation::new("Tj", vec![Object::string_literal(word)]),
                Operation::new("ET", vec![]),
            ]);
        }
        operations
    };
    let pages = [
        page([1, 0, 0, 1], [(100, 700), (150, 700), (100, 680)]),
        page([1, 0, 0, -1], [(100, 700), (150, 700), (100, 680)]),
        page([0, 1, -1, 0], [(100, 200), (100, 250), (120, 200)]),
        page([-1, 0, 0, -1], [(500, 100), (450, 100), (500, 120)]),
        page([0, -1, 1, 0], [(100, 500), (100, 450), (80, 500)]),
    ];
    let pages = pages.iter().map(Vec::as_slice).collect::<Vec<_>>();
    let mut course = Course::new(&[]);
    course.write("old.pdf", with_operations(&pdf(&[""; 5]), &pages));
    course.read_everything();
    let index = course.index();
    let mut bodies = index
        .prepare(
            "SELECT body FROM source_candidates WHERE chunk_kind = 'page' ORDER BY anchor_start",
        )
        .unwrap();
    let bodies = bodies
        .query_map([], |row| row.get::<_, String>(0))
        .unwrap()
        .map(|body| body.unwrap().trim().to_owned())
        .collect::<Vec<_>>();
    assert_eq!(bodies, ["sample mean\n\nsecond"; 5]);
    course.close();
}

#[test]
fn an_index_from_an_older_build_is_read_again_under_a_new_id() {
    let mut course = Course::new(&[("parser.hs", b"token :: Parser a\n-- walrus\n")]);
    course.read_everything();
    let index = rusqlite::Connection::open(course.index().path().unwrap()).unwrap();
    index
        .execute_batch(
            "DELETE FROM source_candidates;
             UPDATE source_manifest SET source_kind = 'excluded', index_status = 'excluded',
                 content_sha256 = NULL, exclusion_reason = 'sensitive_extracted'
             WHERE display_path = 'parser.hs';
             PRAGMA application_id = 0x4d475349;
             PRAGMA user_version = 99;",
        )
        .unwrap();
    drop(index);
    assert_eq!(course.found("walrus"), ["parser.hs"]);
    course.close();
}

#[cfg(unix)]
#[test]
fn a_pdf_that_takes_too_long_waits_for_the_rest_and_gets_one_more_try() {
    let mut course = Course::with_env(
        &[
            ("a slow.pdf", &pdf_that_takes_minutes()),
            ("notes.md", b"walrus\n"),
        ],
        &[("MAGNESIUM_NO_BACKGROUND_INDEX", "0")],
    );
    let server = course.client.child.id().to_string();
    let stop_the_reader = |seconds: &str| {
        let reader = format!("_internal extract-pdf {seconds}");
        eventually("the PDF is being read", || {
            Command::new("pkill")
                .args(["-KILL", "-P", &server, "-f", &reader])
                .status()
                .unwrap()
                .success()
        });
    };
    let state = |course: &Course| -> (String, Option<String>) {
        let sql = "SELECT index_status, last_error FROM source_manifest WHERE source_kind = 'pdf'";
        let row = |row: &rusqlite::Row| Ok((row.get(0)?, row.get(1)?));
        course.index().query_row(sql, [], row).unwrap()
    };
    stop_the_reader("3");
    eventually("the PDF is set aside", || state(&course).1.is_some());
    assert_eq!(state(&course).0, "pending");
    let asked = Instant::now();
    let found = course.search(json!({"query": "walrus"}));
    assert!(asked.elapsed() < Duration::from_secs(2));
    assert_eq!(paths(&found), ["notes.md"]);
    assert!(found["still_reading"].is_string(), "{found}");
    stop_the_reader("30");
    eventually("the PDF is given up", || state(&course).0 == "failed");
    let found = course.search_when_read(json!({"query": "walrus"}));
    assert!(found["still_reading"].is_null(), "{found}");
    course.close();
}

#[cfg(unix)]
#[test]
fn only_a_pdfs_own_work_counts_against_its_limit() {
    use std::os::unix::process::ExitStatusExt;
    let environment = TestEnvironment::study();
    let mut reader =
        crate::support::piped(
            environment
                .command()
                .args(["_internal", "extract-pdf", "1"]),
        );
    std::thread::sleep(Duration::from_millis(1_500));
    let mut input = reader.stdin.take().unwrap();
    input.write_all(&pdf(&["an unhurried walrus"])).unwrap();
    drop(input);
    let output = reader.wait_with_output().unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stdout).contains("an unhurried walrus"));

    write_source(&environment.workspace, "slow.pdf", pdf_that_takes_minutes());
    let slow = fs::File::open(environment.workspace.join("slow.pdf")).unwrap();
    let status = environment
        .command()
        .args(["_internal", "extract-pdf", "1"])
        .stdin(slow)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .unwrap();
    assert!(status.signal().is_some(), "{status}");
}

#[test]
fn pages_that_give_one_font_name_to_two_fonts_keep_their_own_letters() {
    let mut document = Document::load_mem(&pdf(&["ab", "ab", "ab", "ab"])).unwrap();
    let pages = document.get_pages().into_values().collect::<Vec<_>>();
    for page in [pages[1], pages[3]] {
        let font = document.add_object(dictionary! {
            "Type"=>"Font", "Subtype"=>"Type1", "BaseFont"=>"Helvetica",
            "Encoding"=>dictionary! {"Type"=>"Encoding", "Differences"=>vec![
                97.into(), Object::Name(b"x".into()), Object::Name(b"y".into()),
            ]},
        });
        let resources = dictionary! {"Font"=>dictionary! {"F1"=>font}};
        document
            .get_dictionary_mut(page)
            .unwrap()
            .set("Resources", resources);
    }
    let mut bytes = Vec::new();
    document.save_to(&mut bytes).unwrap();
    let mut course = Course::new(&[("fonts.pdf", &bytes)]);
    course.read_everything();
    let index = course.index();
    let mut bodies = index
        .prepare(
            "SELECT trim(body, char(10)) FROM source_candidates
             WHERE chunk_kind = 'page' ORDER BY anchor_start",
        )
        .unwrap();
    let bodies = bodies.query_map([], |row| row.get(0)).unwrap();
    let bodies = bodies.collect::<Result<Vec<String>, _>>().unwrap();
    assert_eq!(bodies, ["ab", "xy", "ab", "xy"]);
    course.close();
}

#[test]
fn several_conversations_index_and_search_one_folder_at_once() {
    let _one = source_test_guard();
    const PAGES: usize = 120;
    let environment = TestEnvironment::study();
    for page in 0..PAGES {
        write_source(
            &environment.workspace,
            &format!("corpus/page-{page:03}.md"),
            format!("# Page {page}\n\nshared sentinel {page}\n"),
        );
    }
    let start = Barrier::new(4);
    std::thread::scope(|scope| {
        for talk in 0..4 {
            let (environment, start) = (&environment, &start);
            scope.spawn(move || {
                let mut client = McpClient::spawn(environment, &[]);
                client.initialize();
                start.wait();
                let mut id = 10;
                eventually("all pages are read", || {
                    id += 1;
                    let own = format!("corpus/page-{talk:03}.md");
                    write_source(&environment.workspace, &own, format!("sentinel {id}\n"));
                    let request = json!({"query": "sentinel", "limit": 5});
                    let found: Value = client.call_value(id, "search_sources", request);
                    if found["reconciliation"].is_string() {
                        assert_eq!(found["coverage"], "partial", "{found}");
                    }
                    found["files"]["waiting"] == 0 && found["files"]["first_scan_done"] == true
                });
                client.close_cleanly();
            });
        }
    });
    let mut client = McpClient::spawn(&environment, &[]);
    client.initialize();
    eventually("the index settles", || {
        let found = client.call_value(9, "search_sources", json!({"query": "sentinel"}));
        found["coverage"] == "complete"
    });
    client.close_cleanly();
    let index = open_index(&environment);
    let count = |sql: &str| -> usize {
        index
            .query_row(sql, [], |row| row.get::<_, u32>(0))
            .unwrap() as usize
    };
    search_words_match_the_passages(&environment);
    assert!(count("SELECT count(*) FROM source_candidates") > PAGES);
    assert_eq!(
        count("SELECT count(DISTINCT manifest_id) FROM source_candidates"),
        count("SELECT count(*) FROM source_manifest WHERE index_status = 'indexed'")
    );
}
