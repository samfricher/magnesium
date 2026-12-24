use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use mg_core::agent::{AgentEvent, Decision};
use mg_core::claude::ClaudeCode;
use mg_core::{Manager, Store, runtime};

struct Reply {
    text: String,
    pieces: usize,
    problems: Vec<String>,
    interrupted: bool,
}

fn reply(manager: &Manager, events: &Receiver<AgentEvent>, stop_at_piece: Option<usize>) -> Reply {
    let mut reply = Reply {
        text: String::new(),
        pieces: 0,
        problems: Vec::new(),
        interrupted: false,
    };
    loop {
        match events.recv_timeout(Duration::from_secs(600)).unwrap() {
            AgentEvent::Ready { problems, .. } => reply.problems = problems,
            AgentEvent::TextDelta { .. } => {
                reply.pieces += 1;
                if stop_at_piece == Some(reply.pieces) {
                    manager.interrupt().unwrap();
                }
            }
            AgentEvent::TextDone { text } => reply.text += &text,
            AgentEvent::Permission { id, .. } => {
                manager.decide(&id, Decision::AllowOnce).unwrap();
            }
            AgentEvent::TurnEnded {
                interrupted, error, ..
            } => {
                assert_eq!(error, None);
                reply.interrupted = interrupted;
                println!("tutor said:\n{}", reply.text);
                return reply;
            }
            AgentEvent::Exited { detail, .. } => panic!("the agent ended: {detail:?}"),
            _ => {}
        }
    }
}

#[test]
#[ignore = "starts Claude Code on your own subscription; run it yourself"]
fn the_real_agent_teaches_stops_and_resumes() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Live-Check");
    std::fs::create_dir_all(&folder).unwrap();
    runtime::init(&folder).unwrap();
    let window = || {
        let (sender, events) = channel();
        let sender = Mutex::new(sender);
        let manager = Manager::new(
            Arc::new(Store::at(dir.path().join("window"))),
            Arc::new(ClaudeCode::new()),
            Arc::new(move |event| {
                let _ = sender.lock().unwrap().send(event);
            }),
        );
        manager.open_folder(&folder).unwrap();
        (manager, events)
    };

    let (manager, events) = window();
    manager.open_session(false).unwrap();
    manager
        .send_new_lesson("Teach me what a prime number is. One short step, then one task.")
        .unwrap();
    let first = reply(&manager, &events, None);
    assert_eq!(first.problems, Vec::<String>::new());
    assert!(first.pieces > 1, "the reply did not arrive piece by piece");

    manager.send("2, 3, 5 and 7").unwrap();
    assert!(!reply(&manager, &events, None).text.is_empty());

    manager
        .send("In about 300 words: why are there infinitely many primes?")
        .unwrap();
    assert!(reply(&manager, &events, Some(3)).interrupted);
    manager.shut_down();

    let (manager, events) = window();
    assert!(manager.open_session(true).unwrap().resumed);
    manager
        .send("In one line: which four numbers did I give you earlier?")
        .unwrap();
    let resumed = reply(&manager, &events, None).text;
    assert!(resumed.contains('5') && resumed.contains('7'), "{resumed}");
    manager.shut_down();

    let digest = runtime::digest(&folder).unwrap();
    let sessions = digest["record"]["sessions"].as_array();
    assert!(
        sessions.is_some_and(|sessions| !sessions.is_empty()),
        "Magnesium's hooks and tool server recorded nothing"
    );
}
