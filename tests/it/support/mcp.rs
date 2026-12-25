use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout};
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
        let mut command = environment.command();
        command
            .envs(variables.iter().copied())
            .args(super::plugin_command(".mcp.json", "/mcpServers/magnesium"));
        let mut child = super::piped(&mut command);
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
        value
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
