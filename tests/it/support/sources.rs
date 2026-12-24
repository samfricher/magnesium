use std::time::{Duration, Instant};

use rusqlite::{Connection, OpenFlags, OptionalExtension};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::{TestEnvironment, mcp::McpClient};

const PREPARATION_DEADLINE: Duration = Duration::from_secs(30);

pub fn source_test_guard() -> std::sync::MutexGuard<'static, ()> {
    static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());
    ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub fn fixture_hash(bytes: impl AsRef<[u8]>) -> String {
    Sha256::digest(bytes.as_ref())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub fn prepare_text_fixture(
    environment: &TestEnvironment,
    client: &mut McpClient,
    first_id: u64,
    path: &str,
    bytes: impl AsRef<[u8]>,
) {
    prepare_source_fixture(environment, client, first_id, path, &fixture_hash(bytes));
}

pub fn prepare_pdf_fixture(
    environment: &TestEnvironment,
    client: &mut McpClient,
    first_id: u64,
    path: &str,
    hash: &str,
) {
    prepare_source_fixture(environment, client, first_id, path, hash);
}

pub fn prepare_text_fixture_separately(
    environment: &TestEnvironment,
    path: &str,
    bytes: impl AsRef<[u8]>,
) {
    let mut client = McpClient::spawn(environment, true);
    client.initialize();
    prepare_text_fixture(environment, &mut client, 1000, path, bytes);
    client.close_cleanly();
}

fn prepare_source_fixture(
    environment: &TestEnvironment,
    client: &mut McpClient,
    first_id: u64,
    path: &str,
    hash: &str,
) {
    let deadline = Instant::now() + PREPARATION_DEADLINE;
    for attempt in 0.. {
        let search = json!({"name": "search_sources", "arguments": {"query": path, "path_prefix": path, "limit": 50}});
        let answer = client.request(first_id + attempt, "tools/call", search);
        let text = answer["result"]["content"][0]["text"].as_str().unwrap();
        if answer["result"]["isError"] == true {
            assert!(text.contains("source_superseded"), "{path}: {answer}");
        } else {
            let found: Value = serde_json::from_str(text).unwrap();
            let hits = found["hits"].as_array().unwrap();
            for hit in hits {
                assert_eq!(hit["path"], path, "{found}");
                assert_eq!(hit["content_sha256"], hash, "{found}");
            }
            if !hits.is_empty() && index_status(environment, path).as_deref() == Some("indexed") {
                return;
            }
        }
        assert!(
            Instant::now() < deadline,
            "{path} was not indexed: {answer}"
        );
    }
}

fn index_status(environment: &TestEnvironment, path: &str) -> Option<String> {
    let index = environment.control("index/source-search.sqlite");
    Connection::open_with_flags(index, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .unwrap()
        .query_row(
            "SELECT index_status FROM source_manifest WHERE display_path = ?1 AND present = 1",
            [path],
            |row| row.get(0),
        )
        .optional()
        .unwrap()
}
