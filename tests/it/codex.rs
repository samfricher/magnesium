use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::process::Stdio;

use serde_json::{Value, json};

use super::support::TestEnvironment;

const CLIENT: &str = r#"#!/usr/bin/env python3
import json, signal, sys
signal.alarm(15)
def emit(**msg):
    print(json.dumps(msg), flush=True)
for line in sys.stdin:
    msg = json.loads(line)
    if 'id' not in msg:
        continue
    method = msg['method']
    if method == 'turn/start':
        params = msg['params']
        text = json.dumps([params['effort'], params['additionalContext']['magnesium']['value']])
        emit(method='item/completed', params={'item': {'type': 'agentMessage', 'text': text}})
        emit(method='turn/completed', params={'turn': {'status': 'completed'}})
    else:
        emit(id=msg['id'], result={
            'initialize': {},
            'account/read': {'account': {'type': 'chatgpt'}},
            'model/list': {'data': [{'model': 'one', 'defaultReasoningEffort': 'medium'}, {'model': 'two', 'defaultReasoningEffort': 'low'}]},
            'thread/start': {'thread': {'id': 'test'}, 'model': 'one', 'modelProvider': 'openai', 'isolatedDynamicTools': True}
        }[method])
"#;

#[test]
fn codex_keeps_answering_when_the_record_fails_and_resets_effort_per_model() {
    let e = TestEnvironment::study();
    let client = e.root.join("codex");
    fs::write(&client, CLIENT).unwrap();
    fs::set_permissions(&client, fs::Permissions::from_mode(0o755)).unwrap();
    let mut child = e
        .command()
        .args(["_internal", "codex"])
        .arg(client)
        .arg(r#"{"model":"one","effort":"high"}"#)
        .env("MAGNESIUM_SURFACE", "window")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut next = |kind: &str| loop {
        let line = output.next().unwrap().unwrap();
        let event: Value = serde_json::from_str(&line).unwrap();
        if event["type"] == kind {
            break event;
        }
    };
    next("system");
    let record = e.control("record.sqlite");
    if record.exists() {
        fs::rename(&record, e.root.join("saved")).unwrap();
    }
    fs::create_dir(record).unwrap();
    for (request, effort) in [
        (Value::Null, "high"),
        (
            json!({"subtype":"apply_flag_settings","settings":{"effortLevel":null}}),
            "medium",
        ),
        (json!({"subtype":"set_model","model":"two"}), "low"),
    ] {
        if !request.is_null() {
            writeln!(
                input,
                "{}",
                json!({"type":"control_request","request":request})
            )
            .unwrap();
        }
        writeln!(
            input,
            "{}",
            json!({"type":"user","message":{"content":"Teach me slope."}})
        )
        .unwrap();
        let answer = next("assistant");
        let sent: Value =
            serde_json::from_str(answer["message"]["content"].as_str().unwrap()).unwrap();
        assert_eq!(sent[0], effort);
        assert!(sent[1].as_str().unwrap().contains("could not be kept"));
        assert_eq!(next("result")["subtype"], "success");
        let log = fs::read(e.control("diagnostics/latest-hook-error.json")).unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&log).unwrap()["event"],
            "Stop"
        );
    }
    drop(input);
    assert!(child.wait().unwrap().success());
}
