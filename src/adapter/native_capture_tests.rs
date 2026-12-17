use super::native_capture;
use crate::{message::HostContext, workspace::Workspace};
use serde_json::json;
use std::{fs, path::PathBuf};
struct Fixture {
    root: PathBuf,
    workspace: Workspace,
    host: HostContext,
}
impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(crate::ids::new_id("native-proof-review").unwrap());
        fs::create_dir_all(root.join(crate::workspace::CONTROL_DIR)).unwrap();
        fs::write(
            root.join(crate::workspace::CONTROL_DIR).join("config.toml"),
            "schema_version = 1\nworkspace_id = \"native-review-workspace\"\n",
        )
        .unwrap();
        let workspace = Workspace::discover(&root).unwrap().unwrap();
        native_capture::initialize(&workspace).unwrap();
        Self {
            root,
            workspace,
            host: HostContext {
                host_kind: "claude".into(),
                host_thread_id: "native-thread".into(),
            },
        }
    }
    fn directory(&self) -> PathBuf {
        self.root
            .join(crate::workspace::CONTROL_DIR)
            .join("cache/native-capture")
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}
#[test]
fn later_native_turn_revokes_old_ticket_and_identical_text_is_not_same_event() {
    let f = Fixture::new();
    let old = native_capture::issue(&f.workspace, &f.host, "turn-1", "same text", 1000).unwrap();
    let retry = native_capture::issue(&f.workspace, &f.host, "turn-1", "same text", 1001).unwrap();
    assert_eq!(old, retry);
    let next = native_capture::issue(&f.workspace, &f.host, "turn-2", "same text", 1002).unwrap();
    assert!(native_capture::verify(&f.workspace, &f.host, &old, "same text", 1003).is_err());
    let event = native_capture::verify(&f.workspace, &f.host, &next, "same text", 1003).unwrap();
    assert_ne!(event.key, native_capture::event_key("turn-1"));
    native_capture::invalidate(&f.workspace, &f.host).unwrap();
    assert!(native_capture::verify(&f.workspace, &f.host, &next, "same text", 1004).is_err());
}
#[test]
fn copied_signer_cannot_move_capture_to_another_workspace_root() {
    let first = Fixture::new();
    let second = Fixture::new();
    let ticket =
        native_capture::issue(&first.workspace, &first.host, "turn", "private text", 1000).unwrap();
    for entry in fs::read_dir(first.directory()).unwrap() {
        let entry = entry.unwrap();
        if entry.file_name() != "metadata.lock" {
            fs::copy(entry.path(), second.directory().join(entry.file_name())).unwrap();
        }
    }
    assert!(
        native_capture::verify(
            &second.workspace,
            &second.host,
            &ticket,
            "private text",
            1001
        )
        .is_err()
    );
}
#[test]
fn pending_proof_metadata_stores_neither_learner_text_nor_its_digest() {
    use sha2::{Digest, Sha256};
    let f = Fixture::new();
    let text = "PRIVATE learner message with enough unique bytes to inspect persistence";
    native_capture::issue(&f.workspace, &f.host, "turn", text, 1000).unwrap();
    let text_digest = Sha256::digest(text.as_bytes());
    for entry in fs::read_dir(f.directory()).unwrap() {
        let bytes = fs::read(entry.unwrap().path()).unwrap();
        assert!(
            !bytes
                .windows(text.len())
                .any(|part| part == text.as_bytes())
        );
        assert!(!bytes.windows(32).any(|part| part == text_digest.as_slice()));
    }
    assert_eq!(super::tests::messages(&f.workspace), 0);
}
#[test]
fn a_ticket_outlasts_a_slow_first_reply_and_then_expires() {
    let f = Fixture::new();
    let text = "Teach me coefficient roles";
    let ticket = native_capture::issue(&f.workspace, &f.host, "turn", text, 1000).unwrap();
    let twenty_minutes = 20 * 60 * 1000;
    assert!(
        native_capture::verify(&f.workspace, &f.host, &ticket, text, 1000 + twenty_minutes).is_ok()
    );
    assert!(
        native_capture::verify(
            &f.workspace,
            &f.host,
            &ticket,
            text,
            1001 + native_capture::TTL_MS
        )
        .is_err()
    );
}
#[test]
fn a_started_lesson_sent_again_after_the_signer_changed_is_not_captured_twice() {
    let f = Fixture::new();
    let text = "Teach me coefficient roles";
    let now = crate::study_day::now_ms();
    let ticket = native_capture::issue(&f.workspace, &f.host, "turn", text, now).unwrap();
    let request = json!({"message": "talk", "ticket": ticket, "learner_text": text});
    let turn = |request: &serde_json::Value| {
        super::dispatch_with_host(&f.root, "turn", request.clone(), Some(f.host.clone()))
    };
    let first = turn(&request).unwrap();
    fs::remove_file(f.directory().join("signing-key")).unwrap();
    native_capture::initialize(&f.workspace).unwrap();
    assert!(native_capture::verify(&f.workspace, &f.host, &ticket, text, now + 1).is_err());
    let again = turn(&request).unwrap();
    assert_eq!(again["turn"], first["turn"]);
    assert!(again["replayed"].is_string(), "{again}");
    assert_eq!(super::tests::messages(&f.workspace), 1);
    let (origin, key, reported): (String, String, bool) = super::tests::record(&f.workspace)
        .query_row(
            "SELECT m.origin, m.external_event_key, t.learner_reported
               FROM turns t JOIN messages m ON m.event_id = t.learner_event",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(origin, "host_observed");
    assert_eq!(key, native_capture::event_key("turn"));
    assert!(!reported);
}
#[test]
fn a_forged_ticket_opens_no_lesson_and_keeps_no_message() {
    let f = Fixture::new();
    let text = "Teach me coefficient roles";
    let now = crate::study_day::now_ms();
    let ticket = native_capture::issue(&f.workspace, &f.host, "turn", text, now).unwrap();
    for (ticket, said) in [
        ("0".repeat(32), text),
        (ticket.clone(), "Teach me something else"),
    ] {
        let refused = super::dispatch_with_host(
            &f.root,
            "turn",
            json!({"message": "talk", "ticket": ticket, "learner_text": said}),
            Some(f.host.clone()),
        );
        assert!(
            refused
                .as_ref()
                .is_err_and(|error| error.contains("invalid_native_capture")),
            "{refused:?}"
        );
    }
    assert_eq!(super::tests::messages(&f.workspace), 0);
    assert!(!crate::record::lesson_open(&f.workspace, &f.host).unwrap());
}
#[cfg(unix)]
#[test]
fn init_is_idempotent_private_and_rejects_symlink_signer() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let f = Fixture::new();
    let key = f.directory().join("signing-key");
    let original = fs::read(&key).unwrap();
    native_capture::initialize(&f.workspace).unwrap();
    assert_eq!(fs::read(&key).unwrap(), original);
    assert_eq!(
        fs::metadata(&key).unwrap().permissions().mode() & 0o777,
        0o600
    );
    fs::set_permissions(&key, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(native_capture::initialize(&f.workspace).is_err());
    fs::set_permissions(&key, fs::Permissions::from_mode(0o600)).unwrap();
    fs::remove_file(&key).unwrap();
    let outside = f.root.join("outside-key");
    fs::write(&outside, &original).unwrap();
    symlink(&outside, &key).unwrap();
    assert!(native_capture::initialize(&f.workspace).is_err());
    assert!(native_capture::issue(&f.workspace, &f.host, "turn", "text", 1000).is_err());
}
#[test]
fn the_ticket_in_a_prompts_notice_opens_the_lesson_and_keeps_the_message_as_sent() {
    let f = Fixture::new();
    let native_host = super::HostIdentity::claude("plain-first-message").unwrap();
    let host = super::host_context(&native_host);
    let text = "Start a new lesson on coefficient roles";
    let notice =
        super::host_user_prompt_submit(&f.root, &native_host, Some("new-native-turn"), None, text)
            .unwrap()
            .unwrap();
    let ticket = notice
        .split_once("ticket \"")
        .and_then(|(_, rest)| rest.split_once('"'))
        .unwrap()
        .0;
    super::dispatch_with_host(
        &f.root,
        "turn",
        json!({"message": "talk", "ticket": ticket, "learner_text": text}),
        Some(host.clone()),
    )
    .unwrap();
    assert!(crate::record::lesson_open(&f.workspace, &host).unwrap());
    let (said, origin): (String, String) = super::tests::record(&f.workspace)
        .query_row("SELECT text, origin FROM messages", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();
    assert_eq!((said.as_str(), origin.as_str()), (text, "host_observed"));
}

#[test]
fn a_prompt_that_is_one_claude_code_envelope_is_not_the_learners() {
    let hand_back = "<agent-message from=\"af22bd5ce768077a6\">\n[Subagent hand-back] The report follows:\n  Second marking sent.\n</agent-message>";
    let finished = "<task-notification>\n<task-id>b1</task-id>\n<status>completed</status>\n</task-notification>\n";
    let peer = "<cross-session-message from=\"local_1\" from-name=\"plan\">\nThe plan is ready.\n</cross-session-message>";
    for sent in [hand_back, finished, peer] {
        assert!(native_capture::from_claude_code(sent), "{sent}");
    }
    let typed = [
        "x equals two, I'm sure",
        "<table>\n<tr><td>1</td></tr>\n</table>",
        "<pasted_content id=\"a1\">\nmy notes\n</pasted_content id=\"a1\">",
        "<my-card>",
        "<-a></-a>",
        "what does <agent-message from=\"x\">hi</agent-message> mean?",
        "<agent-message from=\"x\">\nhi\n</agent-message>\nwhy did it say that?",
        "/magnesium:learn <task-notification>",
    ];
    for typed in typed {
        assert!(!native_capture::from_claude_code(typed), "{typed}");
    }
}
