use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::TestEnvironment;

pub struct McpClient {
    pub child: Child,
    pub stdin: ChildStdin,
    pub stdout: BufReader<ChildStdout>,
}

impl McpClient {
    pub fn spawn(environment: &TestEnvironment, initialized: bool) -> Self {
        Self::spawn_with_env(environment, initialized, &[])
    }

    pub fn spawn_claude(environment: &TestEnvironment, variables: &[(&str, &str)]) -> Self {
        Self::spawn_with_env(environment, true, variables)
    }

    pub fn spawn_with_env(
        environment: &TestEnvironment,
        initialized: bool,
        variables: &[(&str, &str)],
    ) -> Self {
        if initialized {
            assert!(environment.workspace.join(super::CONTROL_DIR).is_dir());
        }
        let mut child = environment
            .command()
            .envs(variables.iter().copied())
            .args(super::plugin_command(".mcp.json", "/mcpServers/magnesium"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn MCP process");
        let stdin = child.stdin.take().expect("MCP stdin");
        let stdout = BufReader::new(child.stdout.take().expect("MCP stdout"));
        Self {
            child,
            stdin,
            stdout,
        }
    }

    pub fn initialize(&mut self) -> Value {
        let response = self.request(
            1,
            "initialize",
            json!({
                "protocolVersion": "2025-11-25",
                "capabilities": {},
                "clientInfo": { "name": "magnesium-test-client", "version": "0.2.0" }
            }),
        );
        write_message(
            &mut self.stdin,
            &json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
        );
        response
    }

    pub fn call_value(&mut self, id: u64, name: &str, arguments: Value) -> Value {
        let response = self.request(
            id,
            "tools/call",
            json!({ "name": name, "arguments": arguments }),
        );
        assert_ne!(
            response["result"]["isError"], true,
            "tool error: {response}"
        );
        let value: Value = serde_json::from_str(
            response["result"]["content"][0]["text"]
                .as_str()
                .expect("tool text"),
        )
        .expect("tool result JSON");
        if let Some(structured) = response["result"].get("structuredContent") {
            assert_eq!(
                structured, &value,
                "{name}: the structured result is the result itself, every field declared"
            );
        }
        value
    }

    pub fn output_schemas(environment: &TestEnvironment) -> &'static Value {
        static LISTED: std::sync::OnceLock<Value> = std::sync::OnceLock::new();
        LISTED.get_or_init(|| {
            let mut client = Self::spawn(environment, false);
            client.initialize();
            let listed = client.request(2, "tools/list", json!({}));
            client.close_cleanly();
            let tools = listed["result"]["tools"].as_array().unwrap();
            tools
                .iter()
                .filter(|tool| tool.get("outputSchema").is_some())
                .map(|tool| (tool["name"].as_str().unwrap(), tool["outputSchema"].clone()))
                .collect()
        })
    }

    pub fn request(&mut self, id: u64, method: &str, params: Value) -> Value {
        write_message(
            &mut self.stdin,
            &json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }),
        );
        let response = read_message(&mut self.stdout);
        assert_eq!(response["id"], id);
        assert!(response.get("error").is_none(), "MCP error: {response}");
        response
    }

    pub fn close_cleanly(mut self) {
        drop(self.stdin);
        drop(self.stdout);
        let deadline = Instant::now() + Duration::from_secs(3);
        while self.child.try_wait().expect("poll MCP process").is_none() {
            if Instant::now() >= deadline {
                self.child.kill().expect("kill stalled MCP process");
                panic!("MCP process did not stop after stdin closed");
            }
            thread::sleep(Duration::from_millis(10));
        }
        let output = self.child.wait_with_output().expect("MCP process output");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{}: {stderr}", output.status);
        assert!(stderr.is_empty(), "unexpected MCP stderr: {stderr}");
    }
}

pub fn fits_output_schema(schema: &Value, value: &Value) -> Result<(), String> {
    for (field, value) in value.as_object().ok_or("the result is not an object")? {
        let kind = match value {
            Value::Null => "null",
            Value::Bool(_) => "boolean",
            Value::Number(number) if number.is_f64() => "number",
            Value::Number(_) => "integer",
            Value::String(_) => "string",
            Value::Array(_) => "array",
            Value::Object(_) => "object",
        };
        let declared = &schema["properties"][field]["type"];
        let several = declared
            .as_array()
            .is_some_and(|all| all.contains(&json!(kind)));
        if declared != kind && !several {
            return Err(format!("{field} is a {kind}, declared {declared}"));
        }
    }
    Ok(())
}

pub fn write_message(writer: &mut impl Write, message: &Value) {
    serde_json::to_writer(&mut *writer, message).expect("serialize MCP message");
    writer.write_all(b"\n").expect("terminate MCP message");
    writer.flush().expect("flush MCP message");
}

pub fn read_message(reader: &mut impl BufRead) -> Value {
    let mut line = String::new();
    reader.read_line(&mut line).expect("read MCP response");
    assert!(!line.is_empty(), "MCP process closed before responding");
    serde_json::from_str(&line).expect("parse MCP response")
}
