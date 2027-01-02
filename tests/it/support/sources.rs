use std::fs;
use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use pdf_extract::{Document, Object, Stream, content::Content, content::Operation, dictionary};
use rusqlite::{Connection, OpenFlags};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::{TestEnvironment, mcp::McpClient};

pub(crate) const PATIENCE: Duration = Duration::from_secs(30);

pub(crate) fn source_test_guard() -> MutexGuard<'static, ()> {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) fn fixture_hash(bytes: impl AsRef<[u8]>) -> String {
    Sha256::digest(bytes.as_ref())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub(crate) fn eventually(what: &str, mut happened: impl FnMut() -> bool) {
    let deadline = Instant::now() + PATIENCE;
    while !happened() {
        assert!(Instant::now() < deadline, "never happened: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

pub(crate) fn prepare_text_fixture(
    environment: &TestEnvironment,
    path: &str,
    bytes: impl AsRef<[u8]>,
) {
    let hash = fixture_hash(bytes);
    environment.json(&["_internal", "index"]);
    let read: String = open_index(environment)
        .query_row("SELECT state FROM files WHERE path = ?1", [path], |row| {
            row.get(0)
        })
        .unwrap();
    assert!(read.contains(&hash), "{path}: {read}");
}

pub(crate) fn write_source(root: &Path, path: &str, bytes: impl AsRef<[u8]>) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}

pub(crate) struct Course {
    pub(crate) environment: TestEnvironment,
    pub(crate) client: McpClient,
    asked: u64,
    _one: MutexGuard<'static, ()>,
}

impl Course {
    pub(crate) fn new(files: &[(&str, &[u8])]) -> Self {
        Self::with_env(files, &[])
    }

    pub(crate) fn with_env(files: &[(&str, &[u8])], variables: &[(&str, &str)]) -> Self {
        let one = source_test_guard();
        let environment = TestEnvironment::study();
        for (path, bytes) in files {
            write_source(&environment.workspace, path, bytes);
        }
        let mut client = McpClient::spawn(&environment, variables);
        client.initialize();
        Self {
            environment,
            client,
            asked: 1,
            _one: one,
        }
    }

    pub(crate) fn folder(&self) -> &Path {
        &self.environment.workspace
    }

    pub(crate) fn write(&self, path: &str, bytes: impl AsRef<[u8]>) {
        write_source(self.folder(), path, bytes);
    }

    pub(crate) fn call(&mut self, tool: &str, arguments: Value) -> Result<Value, String> {
        self.asked += 1;
        self.client.try_call(self.asked, tool, arguments)
    }

    pub(crate) fn search(&mut self, arguments: Value) -> Value {
        self.call("search_sources", arguments).unwrap()
    }

    pub(crate) fn search_when_read(&mut self, arguments: Value) -> Value {
        let mut found = Value::Null;
        eventually("every file is read", || {
            found = self.search(arguments.clone());
            found["still_reading"].is_null()
        });
        found
    }

    pub(crate) fn found(&mut self, query: &str) -> Vec<String> {
        paths(&self.search_when_read(json!({"query": query, "limit": 64})))
    }

    pub(crate) fn sources(&mut self, arguments: Value) -> Value {
        self.call("sources", arguments).unwrap()
    }

    pub(crate) fn inspect(&mut self, path: &str) -> Value {
        self.sources(json!({"action": "inspect", "path": path}))
    }

    pub(crate) fn read_everything(&mut self) {
        self.search_when_read(json!({"query": "anything"}));
    }

    pub(crate) fn index(&self) -> Connection {
        open_index(&self.environment)
    }

    pub(crate) fn close(self) {
        self.client.close_cleanly();
    }
}

pub(crate) fn open_index(environment: &TestEnvironment) -> Connection {
    let path = environment.control("index/source-search.sqlite");
    Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap()
}

pub(crate) fn search_words_match_the_passages(environment: &TestEnvironment) {
    let sql = "SELECT count(*) FROM (SELECT id FROM passages WHERE file IN (SELECT id FROM files)
        INTERSECT SELECT id FROM words_docsize)
        UNION SELECT count(*) FROM passages UNION SELECT count(*) FROM words_docsize";
    let index = open_index(environment);
    let mut counts = index.prepare(sql).unwrap();
    let counts = counts.query_map([], |row| row.get::<_, i64>(0)).unwrap();
    assert_eq!(counts.count(), 1, "words were left behind or lost");
}

pub(crate) fn paths(found: &Value) -> Vec<String> {
    let mut paths: Vec<String> = Vec::new();
    for hit in found["hits"].as_array().unwrap() {
        let path = hit["path"].as_str().unwrap().to_owned();
        if !paths.contains(&path) {
            paths.push(path);
        }
    }
    paths
}

pub(crate) struct PdfLine<'a> {
    pub(crate) size: i64,
    pub(crate) y: i64,
    pub(crate) text: &'a str,
}

pub(crate) fn pdf(pages: &[&str]) -> Vec<u8> {
    let line = |text| PdfLine {
        size: 18,
        y: 720,
        text,
    };
    let pages = pages
        .iter()
        .map(|text| {
            (!text.is_empty())
                .then(|| line(*text))
                .into_iter()
                .collect()
        })
        .collect::<Vec<Vec<_>>>();
    pdf_with(&pages, &[])
}

pub(crate) fn with_operations(bytes: &[u8], pages: &[&[Operation]]) -> Vec<u8> {
    let mut document = Document::load_mem(bytes).unwrap();
    for (operations, page) in pages.iter().zip(document.get_pages().into_values()) {
        let operations = operations.to_vec();
        let content = Content { operations }.encode().unwrap();
        document.change_page_content(page, content).unwrap();
    }
    let mut bytes = Vec::new();
    document.save_to(&mut bytes).unwrap();
    bytes
}

pub(crate) fn pdf_that_takes_minutes() -> Vec<u8> {
    let text = "recursion base case induction proof lemma";
    let line = |at: i64| PdfLine {
        size: 10,
        y: 760 - at % 720,
        text,
    };
    let page = (0..5_000).map(line).collect::<Vec<_>>();
    let mut document = Document::load_mem(&pdf_with(&[page], &[])).unwrap();
    let page = document.get_dictionary(document.get_pages()[&1]).unwrap();
    let (page, tree) = (page.clone(), page.get(b"Parent").unwrap().as_reference());
    let kids = (0..2_000)
        .map(|_| Object::Reference(document.add_object(page.clone())))
        .collect::<Vec<_>>();
    let tree = document.get_dictionary_mut(tree.unwrap()).unwrap();
    tree.set("Count", kids.len() as i64);
    tree.set("Kids", kids);
    let mut bytes = Vec::new();
    document.save_to(&mut bytes).unwrap();
    bytes
}

pub(crate) fn pdf_with(pages: &[Vec<PdfLine<'_>>], bookmarks: &[(&str, usize)]) -> Vec<u8> {
    let mut document = Document::with_version("1.5");
    let tree = document.new_object_id();
    let font = document
        .add_object(dictionary! {"Type"=>"Font", "Subtype"=>"Type1", "BaseFont"=>"Helvetica"});
    let resources = document.add_object(dictionary! {"Font"=>dictionary! {"F1"=>font}});
    let mut kids = Vec::new();
    for lines in pages {
        let operations: Vec<_> = lines
            .iter()
            .flat_map(|line| {
                [
                    Operation::new("BT", vec![]),
                    Operation::new("Tf", vec!["F1".into(), line.size.into()]),
                    Operation::new("Td", vec![72.into(), line.y.into()]),
                    Operation::new("Tj", vec![Object::string_literal(line.text)]),
                    Operation::new("ET", vec![]),
                ]
            })
            .collect();
        let content = Content { operations }.encode().unwrap();
        let content = document.add_object(Stream::new(dictionary! {}, content));
        kids.push(Object::Reference(document.add_object(dictionary! {
            "Type"=>"Page", "Parent"=>tree, "Contents"=>content, "Resources"=>resources,
            "MediaBox"=>vec![0.into(), 0.into(), 612.into(), 792.into()],
        })));
    }
    let mut catalog = dictionary! {"Type"=>"Catalog", "Pages"=>tree};
    if !bookmarks.is_empty() {
        let outline = document.new_object_id();
        let ids = bookmarks
            .iter()
            .map(|_| document.new_object_id())
            .collect::<Vec<_>>();
        for (at, (title, page)) in bookmarks.iter().enumerate() {
            let mut entry = dictionary! {
                "Title"=>Object::string_literal(*title), "Parent"=>outline,
                "Dest"=>vec![kids[*page].clone(), "Fit".into()],
            };
            if let Some(next) = ids.get(at + 1) {
                entry.set("Next", *next);
            }
            document.objects.insert(ids[at], entry.into());
        }
        let entry = dictionary! {
            "Type"=>"Outlines", "First"=>ids[0], "Last"=>ids[ids.len() - 1],
            "Count"=>ids.len() as i64,
        };
        document.objects.insert(outline, entry.into());
        catalog.set("Outlines", outline);
    }
    let count = kids.len() as i64;
    let entry = dictionary! {"Type"=>"Pages", "Kids"=>kids, "Count"=>count};
    document.objects.insert(tree, entry.into());
    let catalog = document.add_object(catalog);
    document.trailer.set("Root", catalog);
    let mut bytes = Vec::new();
    document.save_to(&mut bytes).unwrap();
    bytes
}
