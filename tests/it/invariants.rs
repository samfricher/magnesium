use crate::support::{TestEnvironment, v2};
use serde_json::json;

const THREAD: &str = "invariants";

fn state(environment: &TestEnvironment) -> Vec<String> {
    let connection = v2::record(environment);
    let mut rows = connection.prepare("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE '%fts%' ORDER BY name").unwrap();
    let tables: Vec<String> = rows
        .query_map([], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    tables
        .into_iter()
        .map(|table| {
            let mut statement = connection
                .prepare(&format!("SELECT * FROM \"{table}\""))
                .unwrap();
            let width = statement.column_count();
            let values: Vec<String> = statement
                .query_map([], |row| {
                    Ok((0..width)
                        .map(|index| format!("{:?}", row.get_ref(index).unwrap()))
                        .collect::<Vec<_>>()
                        .join("|"))
                })
                .unwrap()
                .map(Result::unwrap)
                .collect();
            format!("{table}: {values:?}")
        })
        .collect()
}

#[test]
fn reading_commands_and_the_record_tool_change_nothing_in_the_record() {
    let environment = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&environment);
    v2::start(&environment, "claude", THREAD);
    v2::tool(
        &environment,
        "claude",
        THREAD,
        "turn",
        json!({"message": "answer", "answers": [{"items": [{"item": "coefficient", "mark": "right"}], "help": "none", "posed": "as_source"}]}),
    );
    for table in ["messages", "turns", "answers", "answer_items"] {
        assert!(v2::count(&environment, table) > 0, "{table} was not seeded");
    }
    let before = state(&environment);
    for arguments in [
        vec!["info", "--json"],
        vec!["progress", "--json"],
        vec!["digest"],
        vec!["lesson", "--json"],
    ] {
        let output = environment.command().args(&arguments).output().unwrap();
        assert!(output.status.success(), "{arguments:?}: {output:?}");
        assert_eq!(state(&environment), before, "{arguments:?}");
    }
    v2::tool(
        &environment,
        "claude",
        THREAD,
        "record",
        json!({"action": "query", "sql": "SELECT text FROM messages"}),
    );
    for sql in [
        "DELETE FROM messages",
        "UPDATE messages SET text = 'x'",
        "INSERT INTO threads(thread, opened_ms) VALUES('claude:y', 1)",
    ] {
        let refused = v2::tool_output(
            &environment,
            "claude",
            THREAD,
            "record",
            json!({"action": "query", "sql": sql}),
        );
        let said: String = [&refused.stdout, &refused.stderr]
            .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
            .concat();
        assert!(
            !refused.status.success() || said.contains("error"),
            "{sql}: {said}"
        );
    }
    assert_eq!(state(&environment), before);
}
