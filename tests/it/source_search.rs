use std::fs;
use std::sync::Barrier;

use pdf_extract::{Document, Object, content::Operation, dictionary};
use serde_json::{Value, json};

use crate::support::sources::{
    Course, PdfLine, eventually, open_index, paths, pdf, pdf_with, search_words_match_the_passages,
    source_test_guard, with_operations, write_source,
};
use crate::support::{TestEnvironment, files_under, mcp::McpClient};

const KEY: &str = "sk9Qm2xV7bLt4RwZ8nYp3KdHc6";

fn left_out_for(course: &Course, path: &str) -> Option<String> {
    let sql = "SELECT state ->> 'left_out' FROM files WHERE path = ?1";
    course.index().query_row(sql, [path], |row| row.get(0)).ok()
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
    let binary = [marker, &[0, 1, 2, 3, 0, 0xff, 0xfe, 0x80, 0, 5]].concat();
    let slides = pdf(&["the walrus marker"]);
    let read: &[(&str, &[u8])] = &[
        ("notes.md", marker),
        ("Makefile", marker),
        ("week 3/key ideas.md", marker),
        ("week 3/answer-key.pdf", &slides),
        ("data/table.zzz", marker),
        ("deep/kept/again.md", marker),
        ("my python/pyvenv.cfg", marker),
        ("my python/answers.md", marker),
        ("my python/lib/helpers.py", marker),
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
        (
            "my python/lib/python3.12/site-packages/a/readme.md",
            marker,
            None,
        ),
        ("other course/.git/HEAD", marker, None),
        ("other course/notes.md", marker, None),
        ("study folder/.magnesium/workspace.json", marker, None),
        ("study folder/notes.md", marker, None),
        ("package-lock.json", marker, Some("built_in")),
        ("._notes.md", marker, Some("built_in")),
        ("photo.png", marker, Some("unsupported")),
        ("program.bin", &binary, Some("unsupported")),
        ("page_files/a.js", marker, Some("built_in")),
        ("Week 1/_assets/a.js", marker, None),
        ("drafts/old.md", marker, None),
        ("deep/skipped.log", marker, Some("magnesiumignore")),
        ("deep/a/b/last.md", marker, Some("magnesiumignore")),
        ("top.md", marker, Some("magnesiumignore")),
        ("diary/day.md", marker, None),
        ("Old [2] {b}/week.md", marker, None),
        ("key-credentials.txt", marker, Some("sensitive")),
    ];
    let mut course = Course::new(read);
    for (path, bytes, _) in left_out {
        course.write(path, bytes);
    }
    course.write("deep/top.md", marker);
    course.write("deep/kept.log", marker);
    course.write(
        ".magnesium/magnesiumignore",
        "# not course text\ndrafts/\n*.log\n!kept.log\ndeep/**/last.md\n/top.md\n ./diary/\nOld [2] {b}/\n",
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
    let index = course.index();
    let sql = "SELECT DISTINCT path FROM passages JOIN files ON files.id = file
        WHERE body LIKE 'the walrus marker%' ORDER BY path";
    let mut read = index.prepare(sql).unwrap();
    let read = read.query_map([], |row| row.get::<_, String>(0)).unwrap();
    assert_eq!(read.map(Result::unwrap).collect::<Vec<_>>(), expected);
    for (path, _, reason) in left_out
        .iter()
        .chain(&[("huge.txt", marker, Some("too_large"))])
    {
        assert_eq!(left_out_for(&course, path).as_deref(), *reason, "{path}");
        let view = course.inspect(path);
        assert_eq!(view["status"], "left_out", "{view}");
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
        assert_eq!(view["status"], "left_out", "{view}");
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
        ("under.md", format!("# Lab\n\n## password: {secret}\n")),
        ("list.md", format!("- user: me\n- **Password**: {secret}\n")),
    ];
    let mut course = Course::new(&[
        ("plain.md", b"A password is a secret word; walrus.\n"),
        ("key terms.md", b"Keyword: primary key. walrus\n"),
        ("parser.hs", b"token :: Parser a -> Parser a\n-- walrus\n"),
        ("lab.py", b"token = IDX[\"<BOS>\"]\n# walrus\n"),
        (
            "queries, keys.md",
            b"walrus\n\ntorch.nn.MultiheadAttention\nwww.example.edu/courses/attention\n",
        ),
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
    let ordinary = ["key terms.md", "lab.py", "parser.hs", "plain.md"];
    assert_eq!(found, [&ordinary[..], &["queries, keys.md"]].concat());
    assert_eq!(course.found("walrus9"), ["boundary.py"]);
    for path in files.iter().map(|(path, _)| *path).chain(["slides.pdf"]) {
        let view = course.inspect(path);
        assert_eq!(view["status"], "left_out", "{view}");
        assert!(!view.to_string().contains(secret), "{view}");
        assert!(!view.to_string().contains(KEY), "{view}");
    }
    assert!(!private_files_hold(&course, secret));
    assert!(!private_files_hold(&course, KEY));

    course.write("plain.md", format!("token = {secret}\n"));
    let mut found = course.found("walrus");
    found.sort();
    assert_eq!(
        found,
        ["key terms.md", "lab.py", "parser.hs", "queries, keys.md"]
    );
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

    course.close();
}

#[test]
fn the_passage_that_answers_the_question_comes_first() {
    let filler = |topic: &str| format!("Some words about {topic} and nothing else.\n").repeat(12);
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
        ("Books/index.txt", "Entry 3 on glaciers, 7\n".to_owned()),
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
            "Lectures/office.md",
            "The \u{fb01}rst di\u{fb00}erence is e\u{fb03}ciency.\n".to_owned(),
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
        ("Lectures/rivers.md", "Lectures/rivers.md"),
        ("sediment load", "Topics/unit/notes.md"),
        ("insert_sorted value", "code/tree.py"),
        ("first difference efficiency", "Lectures/office.md"),
        ("losing marks", "Assignments/a1.md"),
    ] {
        let found = course.found(query);
        assert_eq!(
            found.first().map(String::as_str),
            Some(first),
            "{query}: {found:?}"
        );
    }
    let moraines = course.search(json!({"query": "moraine"}));
    assert_eq!(
        moraines["hits"].as_array().unwrap().len(),
        2,
        "a copy is shown once"
    );
    let scoped = course.search(json!({"query": "glacier", "path_prefix": "Books"}));
    assert_eq!(paths(&scoped), ["Books/index.txt"]);
    for folder in ["Books/", "./Books"] {
        let scoped = course.search(json!({"query": "glacier", "path_prefix": folder}));
        assert_eq!(paths(&scoped), ["Books/index.txt"]);
    }
    let here = course.search(json!({"query": "glacier", "path_prefix": "."}));
    assert!(paths(&here).len() > 1, "{here}");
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
fn a_quoted_phrase_or_an_operator_finds_only_or_first_what_holds_it() {
    let mut course = Course::new(&[
        (
            "ice.md",
            b"A glacier cuts valleys. It cut a V, a glacier.\n",
        ),
        ("rivers.md", b"A river, unlike a glacier, cuts a V.\n"),
        ("till.md", b"Till doesn't cut a glacier.\n"),
        ("ops.hs", b"f <$> x\nf <*> x\ncompose = (>>=)\n"),
        ("do.md", b"What does it do, and what do you do with it?\n"),
    ]);
    assert_eq!(course.found("\"cuts a V\" glacier"), ["rivers.md"]);
    assert_eq!(course.found("\u{201c}doesn't cut\u{201d}"), ["till.md"]);
    for query in ["<$>", "what does <*> do", "`>>=`.", "\"<*>\""] {
        let found = course.found(query);
        assert_eq!(found.first().unwrap(), "ops.hs", "{query}: {found:?}");
    }
    course.close();
}

#[test]
fn a_page_of_a_book_index_comes_after_a_page_that_says_something() {
    let mut course = Course::new(&[]);
    for topic in ["rivers", "ice", "till", "gravel", "sand", "weather", "rock"] {
        course.write(
            &format!("Lectures/{topic}.md"),
            format!("Some words about {topic}.\n"),
        );
    }
    let entries = (1..=20).map(|at| format!("walrus tusk {at}, {at}"));
    let entries = entries.collect::<Vec<_>>();
    let lines = entries.iter().zip(1..).map(|(text, at)| PdfLine {
        size: 10,
        y: 720 - at * 20,
        text,
    });
    course.write("Books/book index.pdf", pdf_with(&[lines.collect()], &[]));
    course.write(
        "Lectures/walrus.md",
        format!(
            "{}walrus\n",
            "Some words about tusks and nothing else.\n".repeat(12)
        ),
    );
    assert_eq!(
        course.found("walrus tusk"),
        ["Lectures/walrus.md", "Books/book index.pdf"]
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
    for request in [
        json!({"query": "x", "limit": 65}),
        json!({"query": "x", "limit": 0}),
        json!({"query": " "}),
        json!({"query": "..."}),
        json!({"query": "x".repeat(1_025)}),
    ] {
        assert!(course.call("search_sources", request).is_err());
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
        ("c bytes.csv", b"the narrow caf\xe9 \x96 \x93walrus\x94\n"),
        ("faulty page.pdf", &faulty),
        ("lecture.pdf", &pdf(&["cover", "the walrus theorem"])),
        ("notes.md", b"walrus\n"),
    ]);
    course.read_everything();
    let found = course.search(json!({"query": "walrus theorem"}));
    assert_eq!(paths(&found), ["lecture.pdf", "notes.md", "c bytes.csv"]);
    assert_eq!(
        course.inspect("c bytes.csv")["text"],
        "the narrow café – “walrus”\n"
    );
    assert_eq!(found["hits"][0]["anchor_kind"], "page");
    assert_eq!(found["hits"][0]["anchor_start"], 2);
    for path in ["a broken.pdf", "b empty.pdf"] {
        assert_eq!(course.inspect(path)["status"], "unreadable", "{path}");
    }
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
        .prepare("SELECT body FROM passages WHERE file = (SELECT id FROM files WHERE path LIKE '%.pdf') ORDER BY first")
        .unwrap();
    let bodies = bodies
        .query_map([], |row| row.get::<_, String>(0))
        .unwrap()
        .map(|body| body.unwrap().trim().to_owned())
        .collect::<Vec<_>>();
    assert_eq!(bodies, ["sample mean\nsecond"; 5]);
    course.close();
}

#[test]
fn an_index_from_an_older_build_is_made_again_and_one_from_a_newer_build_is_left_alone() {
    let mut course = Course::new(&[("notes.md", b"walrus\n")]);
    course.read_everything();
    let path = course.environment.control("index/source-search.sqlite");
    let version = |sql: &str| {
        let index = rusqlite::Connection::open(&path).unwrap();
        index.execute_batch(sql).unwrap();
    };
    version("DROP TABLE files; CREATE TABLE old(a); PRAGMA user_version = 14;");
    assert_eq!(course.found("walrus"), ["notes.md"]);
    version("PRAGMA user_version = 10000;");
    let query = json!({"query": "walrus"});
    let error = course.call("search_sources", query).unwrap_err();
    assert!(error.contains("restart this session"), "{error}");
    course.close();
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
        .prepare("SELECT trim(body, char(10)) FROM passages WHERE file = (SELECT id FROM files WHERE path LIKE '%.pdf') ORDER BY first")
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
                    found["still_reading"].is_null()
                });
                client.close_cleanly();
            });
        }
    });
    let mut client = McpClient::spawn(&environment, &[]);
    client.initialize();
    eventually("the index settles", || {
        let found = client.call_value(9, "search_sources", json!({"query": "sentinel"}));
        found["still_reading"].is_null()
    });
    client.close_cleanly();
    let index = open_index(&environment);
    let count = |sql: &str| -> usize {
        index
            .query_row(sql, [], |row| row.get::<_, u32>(0))
            .unwrap() as usize
    };
    search_words_match_the_passages(&environment);
    assert!(count("SELECT count(*) FROM passages") > PAGES);
}
