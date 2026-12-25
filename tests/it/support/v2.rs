use super::TestEnvironment;
use rusqlite::Connection;
use serde_json::{Value, json};
use std::io::{ErrorKind, Write};
use std::process::{Child, Output};

pub fn init(environment: &TestEnvironment) {
    let output = environment.command().arg("init").output().unwrap();
    assert!(output.status.success(), "{output:?}");
}
pub fn tool_output(
    environment: &TestEnvironment,
    thread: &str,
    tool: &str,
    request: Value,
) -> Output {
    tool_output_with(environment, thread, tool, request, &[])
}
pub fn tool_output_with(
    environment: &TestEnvironment,
    thread: &str,
    tool: &str,
    request: Value,
    variables: &[(&str, &str)],
) -> Output {
    let mut command = environment.command();
    command
        .envs(variables.iter().copied())
        .env("CLAUDE_CODE_SESSION_ID", thread)
        .args(["adapter", "call", tool]);
    feed(super::piped(&mut command), &request)
}
pub fn feed(mut child: Child, request: &Value) -> Output {
    let written = child
        .stdin
        .take()
        .unwrap()
        .write_all(&serde_json::to_vec(request).unwrap());
    let output = child.wait_with_output().unwrap();
    if let Err(error) = written {
        assert!(
            error.kind() == ErrorKind::BrokenPipe && !output.status.success(),
            "writing the request failed: {error}; {output:?}"
        );
    }
    output
}
pub fn tool(environment: &TestEnvironment, thread: &str, name: &str, request: Value) -> Value {
    let output = tool_output(environment, thread, name, request);
    assert!(output.status.success(), "{output:?}");
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(value.get("error").is_none(), "{value}");
    if let Some(schema) = super::mcp::McpClient::output_schemas(environment).get(name)
        && let Err(why) = super::mcp::fits_output_schema(schema, &value)
    {
        panic!("{name}: {why}. Declare it in src/mcp/catalog.rs: {value}");
    }
    value
}
pub fn start(environment: &TestEnvironment, thread: &str) {
    let notice = context(&prompt(
        environment,
        thread,
        Some("start"),
        "/magnesium:learn coefficient roles",
    ));
    assert!(notice.contains("call turn once"), "{notice}");
}
pub fn prompt(
    environment: &TestEnvironment,
    thread: &str,
    turn: Option<&str>,
    text: &str,
) -> Output {
    let mut input = json!({"session_id": thread, "prompt": text});
    if let Some(turn) = turn {
        input["prompt_id"] = json!(turn);
    }
    super::run_hook(environment, "UserPromptSubmit", input)
}
pub fn record(environment: &TestEnvironment) -> Connection {
    Connection::open(environment.control("record.sqlite")).unwrap()
}
pub fn count(environment: &TestEnvironment, table: &str) -> i64 {
    record(environment)
        .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
        .unwrap()
}
pub fn rows(environment: &TestEnvironment, sql: &str) -> Vec<Vec<String>> {
    let conn = record(environment);
    let mut statement = conn.prepare(sql).unwrap();
    let width = statement.column_count();
    statement
        .query_map([], |r| (0..width).map(|at| r.get(at)).collect())
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}
pub fn ticket(notice: &str) -> String {
    notice
        .split_once("ticket \"")
        .and_then(|(_, rest)| rest.split_once('"'))
        .unwrap_or_else(|| panic!("no ticket in {notice}"))
        .0
        .to_owned()
}
pub fn context(output: &Output) -> String {
    assert!(output.status.success(), "{output:?}");
    serde_json::from_slice::<Value>(&output.stdout).unwrap()["hookSpecificOutput"]["additionalContext"].as_str().unwrap().to_owned()
}
