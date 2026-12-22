use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use mg_core::agent::{AgentEvent, Signals, SourceSeen};
use mg_core::claude::ClaudeCode;
use mg_core::direct::DirectTutor;
use mg_core::host_client::HostClient;
use mg_core::store::Engine;
use mg_core::{Manager, Store};
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags};
use serde_json::{Value, json};

const GOAL: &str = "Quiz me on reading a, b and c from a quadratic";

fn lesson() -> Vec<(String, &'static str, Value)> {
    vec![
        (
            format!("/magnesium:learn {GOAL}"),
            "Let's start. What is b in x² − 5x + 6 = 0?",
            json!({"message": "talk", "reply": {"explained": [], "task": {"ref": "t-first", "items": ["sign-of-b"], "posed": "as_source"}}}),
        ),
        (
            "b = 5\n\nSource: closed".into(),
            "Not quite: b keeps its minus sign. Try this one: what is b in x² + 3x − 4 = 0?",
            json!({"message": "answer", "answers": [{"items": [{"item": "sign-of-b", "mark": "wrong", "note": "Dropped the sign of b."}], "help": "none"}],
                   "reply": {"explained": [], "task": {"ref": "t-second", "items": ["sign-of-b"], "posed": "new_setting"}}}),
        ),
        (
            "Can I have a hint?".into(),
            "Look at the sign in front of the 3.",
            json!({"message": "question", "reply": {"hinted": ["sign-of-b"]}}),
        ),
        (
            "b = 3\n\nSource: closed".into(),
            "Right. Now solve x² − 5x + 6 = 0 with the formula.",
            json!({"message": "answer", "answers": [{"items": [{"item": "sign-of-b", "mark": "right"}], "help": "hint"}],
                   "reply": {"explained": [], "task": {"ref": "t-formula", "items": ["quadratic-formula"], "posed": "as_source"}}}),
        ),
        (
            "why does the sign matter so much?".into(),
            "Because the formula uses −b: a dropped sign moves both roots.",
            json!({"message": "explain", "reply": {"explained": ["sign-of-b"]}}),
        ),
        (
            "/magnesium:papers Mark my practice paper. Q1: b = -7".into(),
            "Q1 is right: b keeps its sign, so b = −7.",
            json!({"message": "answer", "answers": [{"items": [{"item": "sign-of-b", "mark": "right"}], "help": "none", "kind": "test", "test": "Practice paper 1", "sat_on": chrono::Local::now().date_naive().to_string()}]}),
        ),
        (
            "That's me done for today".into(),
            "Good place to stop.",
            json!({"message": "talk", "end_sitting": true}),
        ),
    ]
}

const TYPED_CLOSED: &str = "\n\nSource: closed";

fn as_the_window_sends(typed: &str) -> (&str, Option<Signals>) {
    if typed.starts_with('/') {
        return (typed, None);
    }
    match typed.strip_suffix(TYPED_CLOSED) {
        Some(words) => (
            words,
            Some(Signals {
                source: Some(SourceSeen::Closed),
                ..Signals::default()
            }),
        ),
        None => (typed, Some(Signals::default())),
    }
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .canonicalize()
        .unwrap()
}

fn runtime_binary() -> PathBuf {
    if let Some(binary) = std::env::var_os("MAGNESIUM_TEST_BINARY").filter(|v| !v.is_empty()) {
        return PathBuf::from(binary);
    }
    let root = repo_root();
    let status = Command::new("cargo")
        .current_dir(&root)
        .env("CARGO_TARGET_DIR", root.join("target"))
        .args(["build", "--quiet", "--bin", "magnesium"])
        .status()
        .unwrap();
    assert!(status.success());
    root.join("target/debug/magnesium")
}

fn script(path: &Path, text: &str) {
    fs::write(path, text).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

struct Way {
    _dir: tempfile::TempDir,
    base: PathBuf,
    folder: PathBuf,
    runtime: PathBuf,
}

impl Way {
    fn new(binary: &Path) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().canonicalize().unwrap();
        let folder = base.join("Course");
        let home = base.join("home");
        for path in [&folder, &home] {
            fs::create_dir_all(path).unwrap();
        }
        let runtime = base.join("magnesium");
        script(
            &runtime,
            &format!(
                "#!/bin/sh\nexport HOME='{home}'\nexport XDG_CONFIG_HOME='{home}/.config'\nexport XDG_DATA_HOME='{home}/.local/share'\nexport XDG_CACHE_HOME='{home}/.cache'\nexec '{bin}' \"$@\"\n",
                home = home.display(),
                bin = binary.display(),
            ),
        );
        let init = Command::new(&runtime)
            .current_dir(&folder)
            .args(["init", "--json"])
            .output()
            .unwrap();
        assert!(
            init.status.success(),
            "{}",
            String::from_utf8_lossy(&init.stderr)
        );
        Self {
            _dir: dir,
            base,
            folder,
            runtime,
        }
    }

    fn version(&self) -> String {
        let out = Command::new(&self.runtime)
            .arg("--version")
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout)
            .split_whitespace()
            .last()
            .unwrap()
            .to_owned()
    }

    fn through_hooks(&self, client: HostClient, from_the_window: bool) {
        for (n, (learner, tutor, turn)) in lesson().into_iter().enumerate() {
            let prompt_id = format!("p{n}");
            let learner = match as_the_window_sends(&learner) {
                (words, Some(chosen)) if from_the_window => chosen.after(words),
                _ => learner,
            };
            client
                .hook(
                    "user-prompt-submit",
                    "UserPromptSubmit",
                    json!({"prompt_id": prompt_id, "prompt": learner}),
                )
                .unwrap();
            let result = client.call("turn", turn).unwrap();
            assert!(result["turn"].is_string(), "{result}");
            client
                .hook(
                    "stop",
                    "Stop",
                    json!({"prompt_id": prompt_id, "stop_hook_active": false, "last_assistant_message": tutor}),
                )
                .unwrap();
        }
        client.close();
    }

    fn through_the_magnesium_engine(&self) {
        let steps: Vec<Value> = lesson()
            .into_iter()
            .map(|(learner, tutor, turn)| json!({"learner": learner, "tutor": tutor, "turn": turn}))
            .collect();
        let script_file = self.base.join("script.json");
        fs::write(&script_file, serde_json::to_string(&steps).unwrap()).unwrap();
        let model = self.base.join("claude");
        script(
            &model,
            &format!(
                "#!/bin/sh\nexport STAND_IN_LOG='{}'\nexport STAND_IN_SCRIPT='{}'\nexec python3 '{}' \"$@\"\n",
                self.base.join("model.log").display(),
                script_file.display(),
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("tests/stand_in_model.py")
                    .display()
            ),
        );
        let window = self.base.join("window");
        fs::create_dir_all(&window).unwrap();
        let (sender, receiver) = channel();
        let sender = Mutex::new(sender);
        let manager = Manager::new(
            Arc::new(Store::at(window)),
            Arc::new(ClaudeCode::with_program(self.base.join("no-claude-code"))),
            Arc::new(move |event| {
                let _ = sender.lock().unwrap().send(event);
            }),
        )
        .with_direct(Arc::new(DirectTutor::with_programs(
            model,
            self.runtime.clone(),
        )));
        manager.set_engine(Engine::Direct);
        manager.open_folder(&self.folder).unwrap();
        manager.open_session(false).unwrap();
        manager.send_new_lesson(GOAL).unwrap();
        ended(&manager, &receiver);
        for (learner, _, _) in lesson().into_iter().skip(1) {
            let (words, chosen) = as_the_window_sends(&learner);
            manager.send_beside(words, chosen).unwrap();
            ended(&manager, &receiver);
        }
        manager.shut_down();
    }

    fn record(&self) -> BTreeMap<String, Vec<Value>> {
        let mut ids = BTreeMap::new();
        let mut out = BTreeMap::new();
        let record = open(&self.folder.join(".magnesium/record.sqlite"));
        let tables: Vec<String> = {
            let mut statement = record
                .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name")
                .unwrap();
            statement
                .query_map([], |r| r.get(0))
                .unwrap()
                .map(Result::unwrap)
                .collect()
        };
        for table in tables.into_iter().filter(|table| table != "messages") {
            let keyed: bool = record
                .query_row(
                    "SELECT wr FROM pragma_table_list WHERE name = ?1",
                    [&table],
                    |r| r.get(0),
                )
                .unwrap();
            let order = if keyed { "1, 2" } else { "rowid" };
            out.insert(
                table.clone(),
                rows(
                    &record,
                    &format!("SELECT * FROM \"{table}\" ORDER BY {order}"),
                    &mut ids,
                ),
            );
        }
        out.insert(
            "messages".into(),
            rows(
                &record,
                "SELECT event_id, speaker, kind, origin, text FROM messages ORDER BY message_no",
                &mut ids,
            ),
        );
        out
    }
}

fn ended(manager: &Manager, events: &Receiver<AgentEvent>) {
    loop {
        match events
            .recv_timeout(Duration::from_secs(30))
            .expect("the turn ended")
        {
            AgentEvent::TurnEnded { ok, error, .. } => {
                assert!(ok, "{error:?}");
                break;
            }
            AgentEvent::Notice { text, .. } => panic!("a notice: {text}"),
            _ => {}
        }
    }
    assert!(manager.wait_saved(Duration::from_secs(30)));
}

fn open(path: &Path) -> Connection {
    Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap()
}

fn rows(conn: &Connection, sql: &str, ids: &mut BTreeMap<String, String>) -> Vec<Value> {
    let mut statement = conn.prepare(sql).unwrap();
    let names: Vec<String> = statement
        .column_names()
        .into_iter()
        .map(str::to_owned)
        .collect();
    let mut rows = statement.query([]).unwrap();
    let mut out = Vec::new();
    while let Some(row) = rows.next().unwrap() {
        let mut fields = serde_json::Map::new();
        for (i, name) in names.iter().enumerate() {
            let value = match row.get_ref(i).unwrap() {
                ValueRef::Null => Value::Null,
                ValueRef::Integer(n) => json!(n),
                ValueRef::Real(n) => json!(n),
                ValueRef::Text(t) => json!(String::from_utf8_lossy(t)),
                ValueRef::Blob(b) => json!(format!("{} bytes", b.len())),
            };
            fields.insert(name.clone(), normal(name, value, ids));
        }
        if matches!(
            fields.get("key").and_then(Value::as_str),
            Some("lot_seed" | "lots_from")
        ) {
            fields.insert("value".into(), json!("its own"));
        }
        out.push(Value::Object(fields));
    }
    out
}

fn normal(name: &str, value: Value, ids: &mut BTreeMap<String, String>) -> Value {
    if value.is_null() {
        return value;
    }
    if name.ends_with("_ms") || name == "at" {
        return json!(0);
    }
    match name {
        "day" => return json!("D"),
        "thread" | "host_thread_id" | "session" => return json!("T"),
        "value" if value.as_str().is_some_and(|text| text.starts_with("ws_")) => return json!("W"),
        _ => {}
    }
    if name == "state"
        && let Some(inner) = value
            .as_str()
            .and_then(|text| serde_json::from_str::<Value>(text).ok())
    {
        return timeless(inner);
    }
    if name.ends_with("_json")
        && let Some(text) = value.as_str()
        && let Ok(mut inner) = serde_json::from_str::<Value>(text)
    {
        if let Some(fields) = inner.as_object_mut() {
            fields.remove("ticket");
        }
        return ids_in(inner, ids);
    }
    ids_in(value, ids)
}

fn timeless(value: Value) -> Value {
    match value {
        Value::Object(fields) => Value::Object(
            fields
                .into_iter()
                .map(|(key, value)| {
                    let timed = (key == "at" || key.ends_with("_at")) && value.is_number();
                    let value = if timed { json!(0) } else { timeless(value) };
                    (key, value)
                })
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.into_iter().map(timeless).collect()),
        Value::String(text) => {
            let bytes = text.as_bytes();
            let a_day = bytes.len() == 10
                && bytes[4] == b'-'
                && bytes[7] == b'-'
                && bytes
                    .iter()
                    .enumerate()
                    .all(|(i, b)| i == 4 || i == 7 || b.is_ascii_digit());
            Value::String(if a_day { "D".to_owned() } else { text })
        }
        other => other,
    }
}

fn ids_in(value: Value, ids: &mut BTreeMap<String, String>) -> Value {
    match value {
        Value::String(text) => {
            let looks_made = text.split_once('-').is_some_and(|(head, tail)| {
                head.len() <= 3
                    && head.chars().all(|c| c.is_ascii_lowercase())
                    && tail.len() >= 16
                    && tail.chars().all(|c| c.is_ascii_hexdigit())
            });
            if looks_made {
                let n = ids.len();
                let placed = ids
                    .entry(text.clone())
                    .or_insert_with(|| format!("{}-#{n}", text.split('-').next().unwrap()))
                    .clone();
                Value::String(placed)
            } else {
                Value::String(text)
            }
        }
        Value::Array(items) => Value::Array(items.into_iter().map(|v| ids_in(v, ids)).collect()),
        Value::Object(fields) => Value::Object(
            fields
                .into_iter()
                .map(|(k, v)| {
                    let v = normal(&k, v, ids);
                    (k, v)
                })
                .collect(),
        ),
        other => other,
    }
}

#[test]
fn one_scripted_lesson_gives_the_same_record_through_each_way_in() {
    let binary = runtime_binary();
    unsafe { std::env::set_var(mg_core::runtime::PROGRAM_ENV, &binary) };

    let terminal = Way::new(&binary);
    terminal.through_hooks(
        HostClient::new(
            terminal.runtime.clone(),
            terminal.folder.clone(),
            "0b8f7c1e-5d0a-4b8e-9f43-2a6c1d7e9b10".into(),
            terminal.version(),
        )
        .in_a_terminal(),
        false,
    );

    let window_claude_code = Way::new(&binary);
    window_claude_code.through_hooks(
        HostClient::new(
            window_claude_code.runtime.clone(),
            window_claude_code.folder.clone(),
            "6f1d2c3b-4a5e-4f60-8b71-9c8d7e6f5a40".into(),
            window_claude_code.version(),
        ),
        true,
    );

    let window_magnesium = Way::new(&binary);
    window_magnesium.through_the_magnesium_engine();

    let expected = terminal.record();
    assert_eq!(expected["turns"].len(), 7, "{:#?}", expected["turns"]);
    assert_eq!(expected["answers"].len(), 3);
    assert_eq!(expected["sitting_ends"].len(), 1);
    assert!(
        expected["messages"]
            .iter()
            .any(|e| e["text"] == "why does the sign matter so much?"),
        "{:#?}",
        expected["messages"]
    );
    let typed: Vec<&Value> = expected["messages"]
        .iter()
        .filter(|event| {
            event["text"]
                .as_str()
                .is_some_and(|text| text.ends_with(TYPED_CLOSED))
        })
        .collect();
    assert_eq!(typed.len(), 2, "{:#?}", expected["messages"]);
    let mut in_the_window = expected.clone();
    for event in in_the_window.get_mut("messages").unwrap() {
        if let Some(words) = event["text"]
            .as_str()
            .and_then(|text| text.strip_suffix(TYPED_CLOSED))
        {
            event["text"] = json!(words);
        }
    }
    for (name, way) in [
        ("the window's Claude Code engine", &window_claude_code),
        ("the window's Magnesium engine", &window_magnesium),
    ] {
        let got = way.record();
        for table in in_the_window.keys().chain(got.keys()) {
            assert_eq!(
                got.get(table),
                in_the_window.get(table),
                "{name}: table {table} differs from the terminal's, the line a terminal learner types for a closed source aside"
            );
        }
    }
}
